use rusqlite::{OptionalExtension, Row};
use velo_workout::record::{RecordEnd, WorkoutRecord};
use velo_workout::recorder::RecordingId;

use crate::codec::completed_workout::CompletedWorkoutCodec;
use crate::codec::Codec;
use crate::database::Database;
use crate::error::StoreError;
use crate::retry::RetryPolicy;

/**
 * The completed workouts, for the history: the list, one with its series, and deleting one.
 * A workout still recording isn't one yet; `WorkoutJournal` records it, and `Recovery` brings
 * back what an earlier app run left behind.
 */
#[derive(Clone)]
pub struct WorkoutHistory {
    database: Database,
}

/** A completed workout's id, the `completed_workouts` row's */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CompletedWorkoutId(pub i64);

#[derive(Debug, Clone, PartialEq)]
pub struct CompletedWorkout {
    pub id: CompletedWorkoutId,
    /** The library workout's name, None once it is deleted */
    pub workout_name: Option<String>,
    pub record: WorkoutRecord,
}

/**
 * A completed workout without its series: what the history list shows. Read from the columns
 * alone, so one stored in a format this Velo can't read still shows up.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    pub id: CompletedWorkoutId,
    /** The library workout's name, None once it is deleted */
    pub workout_name: Option<String>,
    /** Unix ms */
    pub started_at: i64,
    /** Unix ms */
    pub ended_at: i64,
    pub end: RecordEnd,
    pub elapsed_ms: u64,
    pub paused_ms: u64,
}

pub(crate) const ENTRY_COLUMNS: &str =
    "c.id, w.name, c.started_at, c.ended_at, c.status, c.elapsed_ms, c.paused_ms";
/** A completed workout `c` with its library workout `w`, if it is still there */
pub(crate) const WITH_WORKOUT: &str = "completed_workouts c LEFT JOIN workouts w ON w.id = c.workout_id";
const STORED_COLUMNS: &str = "c.id, w.name, c.format_version, c.data";

impl WorkoutHistory {
    pub(crate) fn new(database: Database) -> WorkoutHistory {
        WorkoutHistory { database }
    }

    /**
     * Every completed workout, the latest first. A workout still recording isn't one yet.
     */
    pub async fn list(&self) -> Result<Vec<HistoryEntry>, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, |tx| {
                let mut statement = tx.prepare(&format!(
                    "SELECT {ENTRY_COLUMNS} FROM {WITH_WORKOUT}
                     WHERE c.status != 'recording' ORDER BY c.started_at DESC, c.id DESC"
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
                        &format!(
                            "SELECT {STORED_COLUMNS} FROM {WITH_WORKOUT}
                             WHERE c.id = ?1 AND c.data IS NOT NULL"
                        ),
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
                        &format!(
                            "SELECT {STORED_COLUMNS} FROM {WITH_WORKOUT}
                             WHERE c.recording_id = ?1 AND c.data IS NOT NULL"
                        ),
                        [&recording_id],
                        stored_from_row,
                    )
                    .optional()?;
                row.map(decode).transpose()
            })
            .await
    }
}

/** `STORED_COLUMNS`: a completed workout's id, its workout's name, format version and data */
type StoredRecord = (i64, Option<String>, u32, String);

fn stored_from_row(row: &Row<'_>) -> rusqlite::Result<StoredRecord> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
}

fn decode(
    (id, workout_name, format_version, data): StoredRecord,
) -> Result<CompletedWorkout, StoreError> {
    Ok(CompletedWorkout {
        id: CompletedWorkoutId(id),
        workout_name,
        record: CompletedWorkoutCodec::decode(format_version, &data)?,
    })
}

/** `ENTRY_COLUMNS` of a completed workout: they are all set once it isn't recording. */
pub(crate) fn entry_from_row(row: &Row<'_>) -> rusqlite::Result<HistoryEntry> {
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

#[cfg(test)]
mod tests {
    use velo_workout::recorder::RecordingJournal as _;
    use velo_workout::workout_parser::Workout;

    use super::*;
    use crate::test_support::*;

    // Real SQLite in a temp dir, in real time (see database.rs).

    #[tokio::test]
    async fn the_list_has_the_completed_workouts_latest_first_and_not_the_recording_one() {
        let (_dir, store) = store();
        let earlier = completed(&store, header_at(1_000), RecordEnd::Finished).await;
        let later = completed(&store, header_at(2_000), RecordEnd::Stopped).await;
        store.journal.begin(&header_at(3_000)).await.unwrap();

        let list = store.history.list().await.unwrap();

        assert_eq!(
            list.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            [later, earlier]
        );
        assert_eq!(
            list[0],
            HistoryEntry {
                id: later,
                workout_name: None,
                started_at: 2_000,
                ended_at: 1_761_475_203_000,
                end: RecordEnd::Stopped,
                elapsed_ms: 3_000,
                paused_ms: 1_000,
            }
        );
    }

    #[tokio::test]
    async fn the_name_is_the_library_workout_s_and_none_once_it_is_deleted() {
        let (_dir, store) = store();
        let workout = Workout {
            name: "Sweet spot".into(),
            blocks: vec![],
        };
        let entry = store.library.import(b"file", &workout).await.unwrap();
        let id = completed(&store, header(Some(entry.id.0)), RecordEnd::Finished).await;
        let names = || async {
            let listed = store.history.list().await.unwrap().remove(0).workout_name;
            let got = store.history.get(id).await.unwrap().workout_name;
            (listed, got)
        };

        store.library.rename(entry.id, "Over-unders").await.unwrap();
        let renamed = names().await;
        store.library.delete(entry.id).await.unwrap();
        let deleted = names().await;

        let over_unders = Some("Over-unders".to_string());
        assert_eq!(renamed, (over_unders.clone(), over_unders));
        assert_eq!(deleted, (None, None));
    }

    #[tokio::test]
    async fn the_list_reads_the_columns_alone() {
        let (dir, store) = store();
        let id = completed(&store, header(None), RecordEnd::Finished).await;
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
        let id = completed(&store, header(None), RecordEnd::Finished).await;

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
        store.journal.begin(&header).await.unwrap();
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
        let id = completed(&store, header(None), RecordEnd::Finished).await;
        let recording = header(None);
        store.journal.begin(&recording).await.unwrap();
        store
            .journal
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
                .journal
                .journal(&recording.recording_id)
                .await
                .unwrap(),
            events()
        );
    }
}
