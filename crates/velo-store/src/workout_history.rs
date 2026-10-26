use std::sync::Arc;

use rusqlite::{params, OptionalExtension, Transaction};
use uuid::Uuid;
use velo_workout::record::{RecordBuilder, RecordEnd, StampedEvent, WorkoutRecord};
use velo_workout::recorder::{JournalHeader, RecordingId, RecordingJournal};

use crate::codec::completed_workout::CompletedWorkoutCodec;
use crate::codec::journal::JournalCodec;
use crate::codec::Codec;
use crate::database::Database;
use crate::error::StoreError;
use crate::retry::RetryPolicy;

const LOGGER_TARGET: &str = "WorkoutHistory";

/**
 * The completed workouts, and the journal of the one being recorded. As the recorder's
 * `RecordingJournal`, every call may be repeated safely, and retries in the background. A
 * recording an earlier app run left behind (it ended during the workout) is `recover`ed into
 * a completed workout.
 */
#[derive(Clone)]
pub struct WorkoutHistory {
    database: Database,
    /** This app run's: recovery takes only the recordings of other runs */
    run_id: Arc<str>,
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
 * What `recover` did. A recording it couldn't recover (say, events stored by a newer Velo)
 * stays as it is.
 */
#[derive(Debug, Default)]
pub struct Recovery {
    pub recovered: Vec<CompletedWorkoutId>,
    pub failed: Vec<StoreError>,
}

impl WorkoutHistory {
    pub(crate) fn new(database: Database) -> WorkoutHistory {
        WorkoutHistory {
            database,
            run_id: Uuid::new_v4().to_string().into(),
        }
    }

    /**
     * Turns the recordings that earlier app runs left in the journal into completed workouts
     * (`RecordEnd::Recovered`), with the same `RecordBuilder` the recorder uses. A recording
     * without a single event has nothing to keep and is removed.
     */
    pub async fn recover(&self) -> Result<Recovery, StoreError> {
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

        let mut recovery = Recovery::default();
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
                        |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?)),
                    )
                    .optional()?;
                let Some((id, format_version, data)) = row else {
                    return Ok(None);
                };
                let record = CompletedWorkoutCodec::decode(format_version, &data)?;
                Ok(Some(CompletedWorkout {
                    id: CompletedWorkoutId(id),
                    record,
                }))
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
                tx.execute(
                    "INSERT INTO completed_workouts
                       (recording_id, run_id, workout_id, workout_name, started_at, status)
                     VALUES (?1, ?2, (SELECT id FROM workouts WHERE id = ?3), ?4, ?5, 'recording')
                     ON CONFLICT (recording_id) DO NOTHING",
                    params![
                        header.recording_id.as_str(),
                        &*run_id,
                        header.library_id,
                        header.workout_name,
                        header.started_at
                    ],
                )?;
                Ok(())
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
