use std::sync::Arc;

use fiets_workout::record::{StampedEvent, WorkoutRecord};
use fiets_workout::recorder::{JournalError, JournalHeader, RecordingId, RecordingJournal};
use rusqlite::params;

use crate::codec::completed_workout::CompletedWorkoutCodec;
use crate::codec::journal::JournalCodec;
use crate::codec::Codec;
use crate::completed_workouts::{insert_recording, recording_row, write_record};
use crate::database::Database;
use crate::error::StoreError;
use crate::retry::RetryPolicy;

/**
 * The recorder's `RecordingJournal`: the journal of each workout being recorded, and its
 * record once it ends, which makes it a completed workout in `WorkoutHistory`. Every call may
 * be repeated safely, and retries in the background.
 */
#[derive(Clone)]
pub struct WorkoutJournal {
    database: Database,
    /** This app run's, on every recording it begins: `Recovery` leaves those alone */
    run_id: Arc<str>,
}

impl WorkoutJournal {
    pub(crate) fn new(database: Database, run_id: Arc<str>) -> WorkoutJournal {
        WorkoutJournal { database, run_id }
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
                    Some((id, _)) => crate::completed_workouts::read_journal(tx, id),
                    None => Ok(vec![]),
                }
            })
            .await
    }
}

impl RecordingJournal for WorkoutJournal {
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

    /** The row is gone with a database file set aside as damaged. */
    fn is_recording_missing(&self) -> bool {
        matches!(self, StoreError::RecordingNotFound(_))
    }
}

#[cfg(test)]
mod tests {
    use fiets_workout::record::RecordEnd;
    use fiets_workout::testing::{check_recording_journal, InspectJournal, MemoryJournal};
    use fiets_workout::workout_parser::Workout;

    use crate::workout_history::WorkoutHistory;
    use crate::Store;

    use super::*;
    use crate::test_support::*;

    // Real SQLite in a temp dir, in real time (see database.rs).

    #[tokio::test]
    async fn passes_the_recording_journal_suite() {
        let (_dir, store) = store();

        check_recording_journal(&store.journal).await;
    }

    #[tokio::test]
    async fn the_memory_journal_passes_the_same_suite() {
        check_recording_journal(&*MemoryJournal::new()).await;
    }

    #[tokio::test]
    async fn the_record_and_its_summary_columns_are_stored_and_the_journal_deleted() {
        let (dir, store) = store();
        let header = header(None);
        store.journal.begin(&header).await.unwrap();
        store
            .journal
            .append(&header.recording_id, &events())
            .await
            .unwrap();

        let record = finished(&events(), RecordEnd::Finished, 3_000);
        store
            .journal
            .finish(&header.recording_id, &record)
            .await
            .unwrap();

        let found = store
            .history
            .find(&header.recording_id)
            .await
            .unwrap()
            .unwrap();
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
            cues: vec![],
        };
        let entry = store.library.import(b"file", &workout).await.unwrap();
        let linked = header(Some(entry.id.0));
        let gone = header(Some(999));

        store.journal.begin(&linked).await.unwrap();
        store.journal.begin(&gone).await.unwrap();

        assert_eq!(workout_id(&dir, &linked.recording_id), Some(entry.id.0));
        assert_eq!(workout_id(&dir, &gone.recording_id), None);
    }

    #[tokio::test]
    async fn a_recording_links_its_plan_unless_that_is_gone() {
        let (dir, store) = store();
        store.schema_version().await.unwrap();
        connection(&dir)
            .execute(
                "INSERT INTO planned_workouts (id, plan_key, planned_for, created_at)
                 VALUES (5, 'p5', 0, 0)",
                [],
            )
            .unwrap();
        let linked = JournalHeader {
            planned_id: Some(5),
            ..header(None)
        };
        let gone = JournalHeader {
            planned_id: Some(999),
            ..header(None)
        };

        store.journal.begin(&linked).await.unwrap();
        store.journal.begin(&gone).await.unwrap();

        assert_eq!(planned_workout_id(&dir, &linked.recording_id), Some(5));
        assert_eq!(planned_workout_id(&dir, &gone.recording_id), None);
    }

    #[tokio::test]
    async fn appending_to_a_recording_that_was_never_begun_fails() {
        let (_dir, store) = store();

        let error = store
            .journal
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
        store.journal.begin(&header).await.unwrap();
        let record = finished(&events(), RecordEnd::Stopped, 3_000);
        store
            .journal
            .finish(&header.recording_id, &record)
            .await
            .unwrap();

        store
            .journal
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
    async fn a_store_without_a_folder_fails_the_journal_for_good() {
        let store = Store::unavailable("no app data folder");

        let error = store.journal.begin(&header(None)).await.unwrap_err();

        assert!(!JournalError::is_transient(&error), "{error}");
    }

    impl InspectJournal for WorkoutJournal {
        async fn kept_events(&self, recording_id: &RecordingId) -> Vec<StampedEvent> {
            self.journal(recording_id).await.unwrap_or_default()
        }

        async fn kept_record(&self, recording_id: &RecordingId) -> Option<WorkoutRecord> {
            let history = WorkoutHistory::new(self.database.clone());
            let found = history.find(recording_id).await.ok()??;
            Some(found.record)
        }
    }
}
