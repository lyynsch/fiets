use std::sync::Arc;

use rusqlite::{params, OptionalExtension, Row, Transaction};
use uuid::Uuid;
use velo_workout::record::{RecordBuilder, RecordEnd, StampedEvent, WorkoutRecord};
use velo_workout::recorder::{
    JournalError, JournalHeader, RecordFallback, RecordingId, RecordingJournal, UnsavedRecord,
};

use crate::codec::completed_workout::CompletedWorkoutCodec;
use crate::codec::journal::JournalCodec;
use crate::codec::Codec;
use crate::database::Database;
use crate::error::StoreError;
use crate::retry::RetryPolicy;
use crate::unsaved_records::UnsavedRecords;

const LOGGER_TARGET: &str = "WorkoutHistory";

/**
 * The completed workouts, and the journal of the one being recorded. As the recorder's
 * `RecordingJournal`, every call may be repeated safely, and retries in the background. A
 * recording an earlier app run left behind (it ended during the workout) is `recover`ed into
 * a completed workout. As the `RecordFallback`, it keeps a record the database can't take at
 * exit in a file beside it, which `recover` imports.
 */
#[derive(Clone)]
pub struct WorkoutHistory {
    database: Database,
    /** This app run's: recovery takes only the recordings of other runs */
    run_id: Arc<str>,
    /** None without a database file */
    unsaved: Option<UnsavedRecords>,
}

/** A completed workout's id, the `completed_workouts` row's */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CompletedWorkoutId(pub i64);

#[derive(Debug, Clone, PartialEq)]
pub struct CompletedWorkout {
    pub id: CompletedWorkoutId,
    pub record: WorkoutRecord,
}

/**
 * A completed workout without its series: what the history list shows. Read from the columns
 * alone, so one stored in a format this Velo can't read still shows up.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    pub id: CompletedWorkoutId,
    /** The name it was ridden under, kept when the library workout is renamed or deleted */
    pub workout_name: String,
    /** Unix ms */
    pub started_at: i64,
    /** Unix ms */
    pub ended_at: i64,
    pub end: RecordEnd,
    pub elapsed_ms: u64,
    pub paused_ms: u64,
}

const ENTRY_COLUMNS: &str = "id, workout_name, started_at, ended_at, status, elapsed_ms, paused_ms";

/**
 * What `recover` did. A recording or fallback file it couldn't recover (say, stored by a newer
 * Velo) stays as it is.
 */
#[derive(Debug, Default)]
pub struct Recovery {
    pub recovered: Vec<CompletedWorkoutId>,
    pub failed: Vec<StoreError>,
}

impl WorkoutHistory {
    pub(crate) fn new(database: Database) -> WorkoutHistory {
        WorkoutHistory {
            unsaved: database.path().map(UnsavedRecords::beside),
            database,
            run_id: Uuid::new_v4().to_string().into(),
        }
    }

    /**
     * Imports the records earlier app runs kept in fallback files, then turns the recordings
     * they left in the journal into completed workouts (`RecordEnd::Recovered`), with the same
     * `RecordBuilder` the recorder uses. A file comes first: its record is whole, and it takes
     * the place of its recording's journal, or of what an earlier start recovered from that
     * journal while the file couldn't be read. A recording without a single event has nothing
     * to keep and is removed.
     */
    pub async fn recover(&self) -> Result<Recovery, StoreError> {
        let mut recovery = Recovery::default();
        self.import_unsaved(&mut recovery).await;

        let run_id = self.run_id.clone();
        let left_behind = self
            .database
            .read(RetryPolicy::Background, move |tx| {
                let mut statement = tx.prepare(
                    "SELECT id FROM completed_workouts WHERE status = 'recording' AND run_id != ?1",
                )?;
                let ids = statement.query_map([&*run_id], |row| row.get(0))?;
                Ok(ids.collect::<Result<Vec<i64>, _>>()?)
            })
            .await?;

        for id in left_behind {
            match self.recover_one(id).await {
                Ok(Some(id)) => recovery.recovered.push(id),
                Ok(None) => log::info!(target: LOGGER_TARGET, "Removed empty recording {id}"),
                Err(e) => {
                    log::error!(target: LOGGER_TARGET, "Could not recover recording {id}: {e}");
                    recovery.failed.push(e);
                }
            }
        }
        Ok(recovery)
    }

    /**
     * Every completed workout, the latest first. A workout still recording isn't one yet.
     */
    pub async fn list(&self) -> Result<Vec<HistoryEntry>, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, |tx| {
                let mut statement = tx.prepare(&format!(
                    "SELECT {ENTRY_COLUMNS} FROM completed_workouts
                     WHERE status != 'recording' ORDER BY started_at DESC, id DESC"
                ))?;
                let entries = statement.query_map([], entry_from_row)?;
                Ok(entries.collect::<Result<Vec<_>, _>>()?)
            })
            .await
    }

    /**
     * The completed workout with its series. One stored by a newer Velo fails with
     * `StoreError::Codec` and stays as it is.
     */
    pub async fn get(&self, id: CompletedWorkoutId) -> Result<CompletedWorkout, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, move |tx| {
                let row = tx
                    .query_row(
                        "SELECT id, format_version, data FROM completed_workouts
                         WHERE id = ?1 AND data IS NOT NULL",
                        [id.0],
                        stored_from_row,
                    )
                    .optional()?;
                decode(row.ok_or(StoreError::CompletedWorkoutNotFound(id.0))?)
            })
            .await
    }

    /**
     * Removes a completed workout. Deleting one that is already gone does nothing, and a
     * workout still recording can't be deleted.
     */
    pub async fn delete(&self, id: CompletedWorkoutId) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "DELETE FROM completed_workouts WHERE id = ?1 AND status != 'recording'",
                    [id.0],
                )?;
                Ok(())
            })
            .await
    }

    /**
     * The completed workout recorded under `recording_id`. None while it is still recording,
     * or if there is none.
     */
    pub async fn find(
        &self,
        recording_id: &RecordingId,
    ) -> Result<Option<CompletedWorkout>, StoreError> {
        let recording_id = recording_id.as_str().to_owned();
        self.database
            .read(RetryPolicy::Interactive, move |tx| {
                let row = tx
                    .query_row(
                        "SELECT id, format_version, data FROM completed_workouts
                         WHERE recording_id = ?1 AND data IS NOT NULL",
                        [&recording_id],
                        stored_from_row,
                    )
                    .optional()?;
                row.map(decode).transpose()
            })
            .await
    }

    /**
     * The journal of a recording that is still recording, in `seq` order.
     */
    #[cfg(test)]
    pub(crate) async fn journal(
        &self,
        recording_id: &RecordingId,
    ) -> Result<Vec<StampedEvent>, StoreError> {
        let recording_id = recording_id.as_str().to_owned();
        self.database
            .read(RetryPolicy::Interactive, move |tx| {
                match recording_row(tx, &recording_id)? {
                    Some((id, _)) => read_journal(tx, id),
                    None => Ok(vec![]),
                }
            })
            .await
    }

    /**
     * Imports each fallback file and removes it once the database has its record. A file
     * that can't be read stays. One that can't be removed is imported again next time, which
     * changes nothing.
     */
    async fn import_unsaved(&self, recovery: &mut Recovery) {
        let Some(unsaved) = &self.unsaved else {
            return;
        };
        let files = match unsaved.read_all() {
            Ok(files) => files,
            Err(e) => {
                log::error!(target: LOGGER_TARGET, "Could not read the fallback files: {e}");
                recovery.failed.push(e);
                return;
            }
        };
        for (path, record) in files {
            let imported = match record {
                Ok(record) => self.import_one(record).await,
                Err(e) => Err(e),
            };
            match imported {
                Ok(id) => {
                    log::info!(target: LOGGER_TARGET, "Imported {}", path.display());
                    recovery.recovered.push(id);
                    if let Err(e) = unsaved.remove(&path) {
                        log::warn!(target: LOGGER_TARGET, "Could not remove {}: {e}", path.display());
                    }
                }
                Err(e) => {
                    log::error!(target: LOGGER_TARGET, "Could not import {}: {e}", path.display());
                    recovery.failed.push(e);
                }
            }
        }
    }

    /**
     * Files the record, in place of its recording's journal if `begin` got through, or of the
     * record recovered from that journal: the file has every event the journal had, and the
     * end. One the recorder finished in the database stays as it is.
     */
    async fn import_one(&self, unsaved: UnsavedRecord) -> Result<CompletedWorkoutId, StoreError> {
        let data = CompletedWorkoutCodec::encode(&unsaved.record)?;
        let run_id = self.run_id.clone();
        self.database
            .write(RetryPolicy::Background, move |tx| {
                insert_recording(tx, &unsaved.header, &run_id)?;
                let recording_id = unsaved.header.recording_id.as_str();
                let (id, status) = recording_row(tx, recording_id)?
                    .ok_or_else(|| StoreError::RecordingNotFound(recording_id.to_owned()))?;
                if status == "recording" || status == "recovered" {
                    write_record(tx, id, &unsaved.record, &data)?;
                }
                Ok(CompletedWorkoutId(id))
            })
            .await
    }

    async fn recover_one(&self, id: i64) -> Result<Option<CompletedWorkoutId>, StoreError> {
        self.database
            .write(RetryPolicy::Background, move |tx| {
                let events = read_journal(tx, id)?;
                if events.is_empty() {
                    tx.execute("DELETE FROM completed_workouts WHERE id = ?1", [id])?;
                    return Ok(None);
                }
                let builder = RecordBuilder::from_events(&events)
                    .ok_or(StoreError::JournalWithoutStart(id))?;
                let elapsed_ms = builder.last_t_ms();
                let record = builder.finish(RecordEnd::Recovered, elapsed_ms);
                write_record(tx, id, &record, &CompletedWorkoutCodec::encode(&record)?)?;
                log::info!(
                    target: LOGGER_TARGET,
                    "Recovered {:?} ({} events)",
                    record.recording.workout.name,
                    events.len()
                );
                Ok(Some(CompletedWorkoutId(id)))
            })
            .await
    }
}

impl RecordingJournal for WorkoutHistory {
    type Error = StoreError;

    /**
     * Adds the recording's row. A library workout deleted meanwhile is linked as none.
     */
    async fn begin(&self, header: &JournalHeader) -> Result<(), StoreError> {
        let header = header.clone();
        let run_id = self.run_id.clone();
        self.database
            .write(RetryPolicy::Background, move |tx| {
                insert_recording(tx, &header, &run_id)
            })
            .await
    }

    /**
     * Adds the events it doesn't have yet. Nothing changes once the recording is finished.
     */
    async fn append(
        &self,
        recording_id: &RecordingId,
        events: &[StampedEvent],
    ) -> Result<(), StoreError> {
        let recording_id = recording_id.as_str().to_owned();
        let encoded = events
            .iter()
            .map(|event| {
                let seq = i64::try_from(event.seq).unwrap_or(i64::MAX);
                let json = JournalCodec::encode(&(event.t_ms, event.event.clone()))?;
                Ok((seq, json))
            })
            .collect::<Result<Vec<_>, StoreError>>()?;

        self.database
            .write(RetryPolicy::Background, move |tx| {
                let (id, status) = recording_row(tx, &recording_id)?
                    .ok_or_else(|| StoreError::RecordingNotFound(recording_id.clone()))?;
                if status != "recording" {
                    return Ok(());
                }
                let mut insert = tx.prepare_cached(
                    "INSERT INTO recording_journal (completed_workout_id, seq, format_version, event)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (completed_workout_id, seq) DO NOTHING",
                )?;
                for (seq, json) in &encoded {
                    insert.execute(params![id, seq, JournalCodec::CURRENT, json])?;
                }
                Ok(())
            })
            .await
    }

    /**
     * Stores the record and deletes the journal, in one transaction.
     */
    async fn finish(
        &self,
        recording_id: &RecordingId,
        record: &WorkoutRecord,
    ) -> Result<(), StoreError> {
        let recording_id = recording_id.as_str().to_owned();
        let data = CompletedWorkoutCodec::encode(record)?;
        let record = record.clone();
        self.database
            .write(RetryPolicy::Background, move |tx| {
                let (id, _) = recording_row(tx, &recording_id)?
                    .ok_or_else(|| StoreError::RecordingNotFound(recording_id.clone()))?;
                write_record(tx, id, &record, &data)
            })
            .await
    }
}

impl JournalError for StoreError {
    /** What `Database::run` repeats, the recorder repeats soon too. */
    fn is_transient(&self) -> bool {
        StoreError::is_transient(self)
    }
}

impl RecordFallback for WorkoutHistory {
    type Error = StoreError;

    /**
     * Writes the record to a file beside the database, for the next `recover`.
     */
    fn keep(&self, unsaved: &UnsavedRecord) -> Result<(), StoreError> {
        let folder = self.unsaved.as_ref().ok_or_else(|| {
            StoreError::NoLocation("there is no database file to keep the record beside".into())
        })?;
        let path = folder.write(unsaved)?;
        log::warn!(
            target: LOGGER_TARGET,
            "Kept the record of {:?} in {} for the next start",
            unsaved.header.workout_name,
            path.display()
        );
        Ok(())
    }
}

/**
 * Adds the recording's row unless it has one. A library workout deleted meanwhile is linked
 * as none.
 */
fn insert_recording(
    tx: &Transaction<'_>,
    header: &JournalHeader,
    run_id: &str,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO completed_workouts
           (recording_id, run_id, workout_id, workout_name, started_at, status)
         VALUES (?1, ?2, (SELECT id FROM workouts WHERE id = ?3), ?4, ?5, 'recording')
         ON CONFLICT (recording_id) DO NOTHING",
        params![
            header.recording_id.as_str(),
            run_id,
            header.library_id,
            header.workout_name,
            header.started_at
        ],
    )?;
    Ok(())
}

/** A completed workout's id, format version and data */
type StoredRecord = (i64, u32, String);

fn stored_from_row(row: &Row<'_>) -> rusqlite::Result<StoredRecord> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
}

fn decode((id, format_version, data): StoredRecord) -> Result<CompletedWorkout, StoreError> {
    Ok(CompletedWorkout {
        id: CompletedWorkoutId(id),
        record: CompletedWorkoutCodec::decode(format_version, &data)?,
    })
}

/** `ENTRY_COLUMNS` of a completed workout: they are all set once it isn't recording. */
fn entry_from_row(row: &Row<'_>) -> rusqlite::Result<HistoryEntry> {
    let status: String = row.get(4)?;
    let end = match status.as_str() {
        "finished" => RecordEnd::Finished,
        "stopped" => RecordEnd::Stopped,
        "recovered" => RecordEnd::Recovered,
        _ => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                4,
                rusqlite::types::Type::Text,
                format!("not a completed workout's status: {status}").into(),
            ))
        }
    };
    Ok(HistoryEntry {
        id: CompletedWorkoutId(row.get(0)?),
        workout_name: row.get(1)?,
        started_at: row.get(2)?,
        ended_at: row.get(3)?,
        end,
        elapsed_ms: u64::try_from(row.get::<_, i64>(5)?).unwrap_or_default(),
        paused_ms: u64::try_from(row.get::<_, i64>(6)?).unwrap_or_default(),
    })
}

/** The row's id and status */
fn recording_row(
    tx: &Transaction<'_>,
    recording_id: &str,
) -> Result<Option<(i64, String)>, StoreError> {
    Ok(tx
        .query_row(
            "SELECT id, status FROM completed_workouts WHERE recording_id = ?1",
            [recording_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

fn read_journal(tx: &Transaction<'_>, id: i64) -> Result<Vec<StampedEvent>, StoreError> {
    let mut statement = tx.prepare(
        "SELECT seq, format_version, event FROM recording_journal
         WHERE completed_workout_id = ?1 ORDER BY seq",
    )?;
    let rows = statement
        .query_map([id], |row| {
            Ok((row.get::<_, i64>(0)?, row.get(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(seq, format_version, json)| {
            let (t_ms, event) = JournalCodec::decode(format_version, &json)?;
            Ok(StampedEvent {
                seq: u64::try_from(seq).unwrap_or_default(),
                t_ms,
                event,
            })
        })
        .collect()
}

/**
 * The record in place of the journal, with the summary columns the list reads.
 */
fn write_record(
    tx: &Transaction<'_>,
    id: i64,
    record: &WorkoutRecord,
    data: &str,
) -> Result<(), StoreError> {
    let status = match record.end {
        RecordEnd::Finished => "finished",
        RecordEnd::Stopped => "stopped",
        RecordEnd::Recovered => "recovered",
    };
    tx.execute(
        "UPDATE completed_workouts SET status = ?1, ended_at = ?2, elapsed_ms = ?3,
           paused_ms = ?4, format_version = ?5, data = ?6
         WHERE id = ?7",
        params![
            status,
            record.ended_at,
            i64::try_from(record.elapsed_ms).unwrap_or(i64::MAX),
            i64::try_from(record.paused_ms).unwrap_or(i64::MAX),
            CompletedWorkoutCodec::CURRENT,
            data,
            id
        ],
    )?;
    tx.execute(
        "DELETE FROM recording_journal WHERE completed_workout_id = ?1",
        [id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use velo_workout::record::{Measurement, RecordingEvent, RecordingStart, TrainerMeasurement};
    use velo_workout::runner::{Phase, WorkoutEvent};
    use velo_workout::testing::{check_recording_journal, InspectJournal, MemoryJournal};
    use velo_workout::workout_parser::{Block, Workout};

    use super::*;
    use crate::Store;

    // Real SQLite in a temp dir, in real time (see database.rs).

    #[tokio::test]
    async fn passes_the_recording_journal_suite() {
        let (_dir, store) = store();

        check_recording_journal(&store.history).await;
    }

    #[tokio::test]
    async fn the_memory_journal_passes_the_same_suite() {
        check_recording_journal(&*MemoryJournal::new()).await;
    }

    #[tokio::test]
    async fn the_record_and_its_summary_columns_are_stored_and_the_journal_deleted() {
        let (dir, store) = store();
        let history = &store.history;
        let header = header(None);
        history.begin(&header).await.unwrap();
        history
            .append(&header.recording_id, &events())
            .await
            .unwrap();

        let record = finished(&events(), RecordEnd::Finished, 3_000);
        history.finish(&header.recording_id, &record).await.unwrap();

        let found = history.find(&header.recording_id).await.unwrap().unwrap();
        assert_eq!(found.record, record);
        let (status, elapsed, paused, journal_rows) = summary(&dir, found.id);
        assert_eq!(status, "finished");
        assert_eq!((elapsed, paused), (3_000, 1_000));
        assert_eq!(journal_rows, 0);
    }

    #[tokio::test]
    async fn a_recording_links_its_library_workout_unless_that_is_gone() {
        let (dir, store) = store();
        let workout = Workout {
            name: "Sweet spot".into(),
            blocks: vec![],
        };
        let entry = store.library.import(b"file", &workout).await.unwrap();
        let linked = header(Some(entry.id.0));
        let gone = header(Some(999));

        store.history.begin(&linked).await.unwrap();
        store.history.begin(&gone).await.unwrap();

        assert_eq!(workout_id(&dir, &linked.recording_id), Some(entry.id.0));
        assert_eq!(workout_id(&dir, &gone.recording_id), None);
    }

    #[tokio::test]
    async fn recovery_rebuilds_an_earlier_run_s_recording() {
        let dir = tempfile::tempdir().unwrap();
        let header = header(None);
        {
            let earlier = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
            earlier.history.begin(&header).await.unwrap();
            earlier
                .history
                .append(&header.recording_id, &events())
                .await
                .unwrap();
        }

        let later = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
        let recovery = later.history.recover().await.unwrap();

        assert_eq!(recovery.recovered.len(), 1);
        assert!(recovery.failed.is_empty());
        let found = later
            .history
            .find(&header.recording_id)
            .await
            .unwrap()
            .unwrap();
        let last_t_ms = events().last().unwrap().t_ms;
        assert_eq!(
            found.record,
            finished(&events(), RecordEnd::Recovered, last_t_ms)
        );
        assert_eq!(summary(&dir, found.id).0, "recovered");
        assert!(
            later.history.recover().await.unwrap().recovered.is_empty(),
            "once"
        );
    }

    #[tokio::test]
    async fn recovery_leaves_the_current_run_s_recording_alone() {
        let (_dir, store) = store();
        let header = header(None);
        store.history.begin(&header).await.unwrap();
        store
            .history
            .append(&header.recording_id, &events())
            .await
            .unwrap();

        let recovery = store.history.recover().await.unwrap();

        assert!(recovery.recovered.is_empty());
        assert_eq!(
            store.history.journal(&header.recording_id).await.unwrap(),
            events()
        );
    }

    #[tokio::test]
    async fn recovery_removes_a_recording_without_events() {
        let dir = tempfile::tempdir().unwrap();
        let header = header(None);
        {
            let earlier = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
            earlier.history.begin(&header).await.unwrap();
        }

        let later = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
        let recovery = later.history.recover().await.unwrap();

        assert!(recovery.recovered.is_empty());
        assert_eq!(row_count(&dir), 0);
    }

    #[tokio::test]
    async fn a_journal_from_a_newer_velo_is_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let header = header(None);
        {
            let earlier = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
            earlier.history.begin(&header).await.unwrap();
            earlier
                .history
                .append(&header.recording_id, &events())
                .await
                .unwrap();
        }
        connection(&dir)
            .execute(
                "UPDATE recording_journal SET format_version = 2 WHERE seq = 1",
                [],
            )
            .unwrap();

        let later = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
        let recovery = later.history.recover().await.unwrap();

        assert!(recovery.recovered.is_empty());
        assert_eq!(recovery.failed.len(), 1);
        let rows: i64 = connection(&dir)
            .query_row("SELECT count(*) FROM recording_journal", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(rows, events().len() as i64);
    }

    #[tokio::test]
    async fn appending_to_a_recording_that_was_never_begun_fails() {
        let (_dir, store) = store();

        let error = store
            .history
            .append(&RecordingId::random(), &events())
            .await
            .unwrap_err();

        assert!(matches!(error, StoreError::RecordingNotFound(_)), "{error}");
        assert!(!error.is_transient());
    }

    #[tokio::test]
    async fn appending_after_the_finish_changes_nothing() {
        let (dir, store) = store();
        let header = header(None);
        store.history.begin(&header).await.unwrap();
        let record = finished(&events(), RecordEnd::Stopped, 3_000);
        store
            .history
            .finish(&header.recording_id, &record)
            .await
            .unwrap();

        store
            .history
            .append(&header.recording_id, &events())
            .await
            .unwrap();

        let found = store
            .history
            .find(&header.recording_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(summary(&dir, found.id).3, 0);
    }

    #[tokio::test]
    async fn the_list_has_the_completed_workouts_latest_first_and_not_the_recording_one() {
        let (_dir, store) = store();
        let history = &store.history;
        let earlier = completed(history, header_at(1_000), RecordEnd::Finished).await;
        let later = completed(history, header_at(2_000), RecordEnd::Stopped).await;
        history.begin(&header_at(3_000)).await.unwrap();

        let list = history.list().await.unwrap();

        assert_eq!(
            list.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            [later, earlier]
        );
        assert_eq!(
            list[0],
            HistoryEntry {
                id: later,
                workout_name: "Sweet spot".into(),
                started_at: 2_000,
                ended_at: 1_761_475_203_000,
                end: RecordEnd::Stopped,
                elapsed_ms: 3_000,
                paused_ms: 1_000,
            }
        );
    }

    #[tokio::test]
    async fn the_list_reads_the_columns_alone() {
        let (dir, store) = store();
        let id = completed(&store.history, header(None), RecordEnd::Finished).await;
        connection(&dir)
            .execute("UPDATE completed_workouts SET format_version = 2", [])
            .unwrap();

        let list = store.history.list().await.unwrap();
        let error = store.history.get(id).await.unwrap_err();

        assert_eq!(list.len(), 1, "a newer format still shows up");
        assert!(matches!(error, StoreError::Codec(_)), "{error}");
    }

    #[tokio::test]
    async fn gets_a_completed_workout_with_its_series() {
        let (_dir, store) = store();
        let id = completed(&store.history, header(None), RecordEnd::Finished).await;

        let found = store.history.get(id).await.unwrap();

        assert_eq!(found.id, id);
        assert_eq!(
            found.record,
            finished(&events(), RecordEnd::Finished, 3_000)
        );
    }

    #[tokio::test]
    async fn a_workout_still_recording_or_gone_is_not_found() {
        let (_dir, store) = store();
        let header = header(None);
        store.history.begin(&header).await.unwrap();
        let recording = CompletedWorkoutId(row_id(&store, &header).await);

        for id in [recording, CompletedWorkoutId(999)] {
            let error = store.history.get(id).await.unwrap_err();
            assert!(
                matches!(error, StoreError::CompletedWorkoutNotFound(_)),
                "{error}"
            );
            assert!(!error.is_transient());
        }
    }

    #[tokio::test]
    async fn deleting_can_be_repeated_and_leaves_a_recording_alone() {
        let (dir, store) = store();
        let id = completed(&store.history, header(None), RecordEnd::Finished).await;
        let recording = header(None);
        store.history.begin(&recording).await.unwrap();
        store
            .history
            .append(&recording.recording_id, &events())
            .await
            .unwrap();
        let recording_id = CompletedWorkoutId(row_id(&store, &recording).await);

        store.history.delete(id).await.unwrap();
        store.history.delete(id).await.unwrap();
        store.history.delete(recording_id).await.unwrap();

        assert!(store.history.list().await.unwrap().is_empty());
        assert_eq!(row_count(&dir), 1);
        assert_eq!(
            store
                .history
                .journal(&recording.recording_id)
                .await
                .unwrap(),
            events()
        );
    }

    #[tokio::test]
    async fn a_kept_record_is_imported_on_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let unsaved = unsaved(header(None), RecordEnd::Stopped);
        Store::open(dir.path().join("velo.db"), Arc::new(|_| {}))
            .history
            .keep(&unsaved)
            .unwrap();
        assert_eq!(fallback_files(&dir).len(), 1);

        let later = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
        let recovery = later.history.recover().await.unwrap();

        assert_eq!(recovery.recovered.len(), 1);
        assert!(recovery.failed.is_empty());
        let found = later.history.get(recovery.recovered[0]).await.unwrap();
        assert_eq!(found.record, unsaved.record);
        assert_eq!(
            later.history.list().await.unwrap()[0].end,
            RecordEnd::Stopped
        );
        assert!(fallback_files(&dir).is_empty());
    }

    #[tokio::test]
    async fn a_kept_record_takes_the_place_of_its_journal() {
        let dir = tempfile::tempdir().unwrap();
        let header = header(None);
        let unsaved = unsaved(header.clone(), RecordEnd::Finished);
        {
            let earlier = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
            earlier.history.begin(&header).await.unwrap();
            earlier
                .history
                .append(&header.recording_id, &events()[..2])
                .await
                .unwrap();
            earlier.history.keep(&unsaved).unwrap();
        }

        let later = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
        let recovery = later.history.recover().await.unwrap();

        assert_eq!(recovery.recovered.len(), 1, "once, from the file");
        let found = later.history.get(recovery.recovered[0]).await.unwrap();
        assert_eq!(found.record, unsaved.record);
        assert_eq!(
            summary(&dir, found.id),
            ("finished".into(), 3_000, 1_000, 0)
        );
    }

    #[tokio::test]
    async fn a_record_the_database_has_stays_and_its_file_goes() {
        let dir = tempfile::tempdir().unwrap();
        let header = header(None);
        let id = {
            let earlier = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
            let id = completed(&earlier.history, header.clone(), RecordEnd::Finished).await;
            earlier
                .history
                .keep(&unsaved(header, RecordEnd::Stopped))
                .unwrap();
            id
        };

        let later = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
        later.history.recover().await.unwrap();

        assert_eq!(
            later.history.get(id).await.unwrap().record.end,
            RecordEnd::Finished
        );
        assert!(fallback_files(&dir).is_empty());
    }

    #[tokio::test]
    async fn a_file_from_a_newer_velo_stays_and_the_journals_are_still_recovered() {
        let dir = tempfile::tempdir().unwrap();
        let journal = header(None);
        {
            let earlier = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
            earlier.history.begin(&journal).await.unwrap();
            earlier
                .history
                .append(&journal.recording_id, &events())
                .await
                .unwrap();
            earlier
                .history
                .keep(&unsaved(header(None), RecordEnd::Stopped))
                .unwrap();
        }
        let file = fallback_files(&dir).remove(0);
        let mut newer: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        newer["format_version"] = serde_json::json!(2);
        std::fs::write(&file, newer.to_string()).unwrap();

        let later = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
        let recovery = later.history.recover().await.unwrap();

        assert_eq!(recovery.failed.len(), 1);
        assert_eq!(recovery.recovered.len(), 1, "the journal");
        assert_eq!(fallback_files(&dir), [file]);
    }

    #[tokio::test]
    async fn a_kept_record_replaces_the_one_recovered_while_its_file_could_not_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let header = header(None);
        let unsaved = unsaved(header.clone(), RecordEnd::Finished);
        {
            let earlier = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
            earlier.history.begin(&header).await.unwrap();
            earlier
                .history
                .append(&header.recording_id, &events()[..2])
                .await
                .unwrap();
            earlier.history.keep(&unsaved).unwrap();
        }
        // The next start can't read the file (from a newer Velo, say), so it recovers the
        // journal, which has only the first two events.
        let file = fallback_files(&dir).remove(0);
        let readable = std::fs::read_to_string(&file).unwrap();
        let mut newer: serde_json::Value = serde_json::from_str(&readable).unwrap();
        newer["format_version"] = serde_json::json!(2);
        std::fs::write(&file, newer.to_string()).unwrap();
        let id = {
            let next = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
            let recovery = next.history.recover().await.unwrap();
            assert_eq!(recovery.failed.len(), 1, "the file");
            let id = recovery.recovered[0];
            let recovered = next.history.get(id).await.unwrap().record;
            assert_eq!(recovered.end, RecordEnd::Recovered);
            id
        };

        std::fs::write(&file, readable).unwrap();
        let later = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
        let recovery = later.history.recover().await.unwrap();

        assert_eq!(recovery.recovered, [id]);
        assert_eq!(later.history.get(id).await.unwrap().record, unsaved.record);
        assert!(fallback_files(&dir).is_empty());
    }

    #[tokio::test]
    async fn an_unavailable_store_has_nowhere_to_keep_a_record() {
        let store = Store::unavailable("no app data folder");

        let error = store
            .history
            .keep(&unsaved(header(None), RecordEnd::Stopped))
            .unwrap_err();

        assert!(matches!(error, StoreError::NoLocation(_)), "{error}");
    }

    #[tokio::test]
    async fn a_store_without_a_folder_fails_the_journal_for_good() {
        let store = Store::unavailable("no app data folder");

        let error = store.history.begin(&header(None)).await.unwrap_err();

        assert!(!JournalError::is_transient(&error), "{error}");
    }

    impl InspectJournal for WorkoutHistory {
        async fn kept_events(&self, recording_id: &RecordingId) -> Vec<StampedEvent> {
            self.journal(recording_id).await.unwrap_or_default()
        }

        async fn kept_record(&self, recording_id: &RecordingId) -> Option<WorkoutRecord> {
            let found = self.find(recording_id).await.ok()??;
            Some(found.record)
        }
    }

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
        (dir, store)
    }

    fn header(library_id: Option<i64>) -> JournalHeader {
        JournalHeader {
            recording_id: RecordingId::random(),
            library_id,
            workout_name: "Sweet spot".into(),
            started_at: 1_761_475_200_000,
        }
    }

    fn header_at(started_at: i64) -> JournalHeader {
        JournalHeader {
            started_at,
            ..header(None)
        }
    }

    /** Begins, appends `events()` and finishes, 3 s long */
    async fn completed(
        history: &WorkoutHistory,
        header: JournalHeader,
        end: RecordEnd,
    ) -> CompletedWorkoutId {
        history.begin(&header).await.unwrap();
        history
            .finish(&header.recording_id, &finished(&events(), end, 3_000))
            .await
            .unwrap();
        history
            .find(&header.recording_id)
            .await
            .unwrap()
            .unwrap()
            .id
    }

    /** The row of a recording that `find` doesn't see yet */
    async fn row_id(store: &Store, header: &JournalHeader) -> i64 {
        let recording_id = header.recording_id.as_str().to_owned();
        store
            .database
            .read(RetryPolicy::Interactive, move |tx| {
                Ok(recording_row(tx, &recording_id)?.map(|(id, _)| id))
            })
            .await
            .unwrap()
            .unwrap()
    }

    fn events() -> Vec<StampedEvent> {
        let start = RecordingStart {
            workout: Workout {
                name: "Sweet spot".into(),
                blocks: vec![Block::FreeRide {
                    duration_ms: 60_000,
                }],
            },
            ftp_w: 250,
            started_at: 1_761_475_200_000,
        };
        let power = |watts| {
            RecordingEvent::Measurement(Measurement::Trainer(TrainerMeasurement {
                power_w: Some(watts),
                ..TrainerMeasurement::default()
            }))
        };
        [
            (0, RecordingEvent::Started(start)),
            (500, power(150)),
            (1_000, RecordingEvent::Workout(WorkoutEvent::Paused)),
            (2_000, RecordingEvent::Workout(WorkoutEvent::Resumed)),
            (2_500, power(160)),
            (
                3_000,
                RecordingEvent::Workout(WorkoutEvent::Ended(Phase::Finished)),
            ),
        ]
        .into_iter()
        .zip(0..)
        .map(|((t_ms, event), seq)| StampedEvent { seq, t_ms, event })
        .collect()
    }

    fn finished(events: &[StampedEvent], end: RecordEnd, elapsed_ms: u64) -> WorkoutRecord {
        RecordBuilder::from_events(events)
            .unwrap()
            .finish(end, elapsed_ms)
    }

    fn unsaved(header: JournalHeader, end: RecordEnd) -> UnsavedRecord {
        UnsavedRecord {
            header,
            record: finished(&events(), end, 3_000),
        }
    }

    fn fallback_files(dir: &tempfile::TempDir) -> Vec<std::path::PathBuf> {
        match std::fs::read_dir(dir.path().join("velo.db.unsaved")) {
            Ok(entries) => entries.map(|entry| entry.unwrap().path()).collect(),
            Err(_) => vec![],
        }
    }

    fn connection(dir: &tempfile::TempDir) -> rusqlite::Connection {
        rusqlite::Connection::open(dir.path().join("velo.db")).unwrap()
    }

    /// status, elapsed_ms, paused_ms and how many journal rows the completed workout has.
    fn summary(dir: &tempfile::TempDir, id: CompletedWorkoutId) -> (String, i64, i64, i64) {
        connection(dir)
            .query_row(
                "SELECT status, elapsed_ms, paused_ms,
                   (SELECT count(*) FROM recording_journal WHERE completed_workout_id = id)
                 FROM completed_workouts WHERE id = ?1",
                [id.0],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap()
    }

    fn workout_id(dir: &tempfile::TempDir, recording_id: &RecordingId) -> Option<i64> {
        connection(dir)
            .query_row(
                "SELECT workout_id FROM completed_workouts WHERE recording_id = ?1",
                [recording_id.as_str()],
                |row| row.get(0),
            )
            .unwrap()
    }

    fn row_count(dir: &tempfile::TempDir) -> i64 {
        connection(dir)
            .query_row("SELECT count(*) FROM completed_workouts", [], |row| {
                row.get(0)
            })
            .unwrap()
    }
}
