use std::sync::Arc;

use fliets_workout::record::{RecordBuilder, RecordEnd};
use fliets_workout::recorder::{RecordFallback, UnsavedRecord};

use crate::codec::completed_workout::CompletedWorkoutCodec;
use crate::codec::Codec;
use crate::completed_workouts::{insert_recording, read_journal, recording_row, write_record};
use crate::database::Database;
use crate::error::StoreError;
use crate::retry::RetryPolicy;
use crate::unsaved_records::UnsavedRecords;
use crate::workout_history::CompletedWorkoutId;

const LOGGER_TARGET: &str = "Recovery";

/**
 * Brings back the workouts an earlier app run was recording when it ended. As the
 * `RecordFallback`, it keeps a record the database can't take at exit in a file beside it,
 * and `recover` imports those files first; then it turns the recordings left in the journal
 * into completed workouts.
 */
#[derive(Clone)]
pub struct Recovery {
    database: Database,
    /** This app run's: recovery takes only the recordings of other runs */
    run_id: Arc<str>,
    /** None without a database file */
    unsaved: Option<UnsavedRecords>,
}

/**
 * What `recover` did. A recording or fallback file it couldn't recover (say, stored by a newer
 * Fliets) stays as it is.
 */
#[derive(Debug, Default)]
pub struct RecoveryReport {
    pub recovered: Vec<CompletedWorkoutId>,
    pub failed: Vec<StoreError>,
}

impl Recovery {
    pub(crate) fn new(database: Database, run_id: Arc<str>) -> Recovery {
        Recovery {
            unsaved: database.path().map(UnsavedRecords::beside),
            database,
            run_id,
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
    pub async fn recover(&self) -> Result<RecoveryReport, StoreError> {
        let mut report = RecoveryReport::default();
        self.import_unsaved(&mut report).await;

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
                Ok(Some(id)) => report.recovered.push(id),
                Ok(None) => log::info!(target: LOGGER_TARGET, "Removed empty recording {id}"),
                Err(e) => {
                    log::error!(target: LOGGER_TARGET, "Could not recover recording {id}: {e}");
                    report.failed.push(e);
                }
            }
        }
        Ok(report)
    }

    /**
     * Imports each fallback file and removes it once the database has its record. A file
     * that can't be read stays. One that can't be removed is imported again next time, which
     * changes nothing. The files are read and removed on a blocking thread, not the runtime's.
     */
    async fn import_unsaved(&self, report: &mut RecoveryReport) {
        let Some(unsaved) = &self.unsaved else {
            return;
        };
        let files = match blocking({
            let unsaved = unsaved.clone();
            move || unsaved.read_all()
        })
        .await
        {
            Ok(files) => files,
            Err(e) => {
                log::error!(target: LOGGER_TARGET, "Could not read the fallback files: {e}");
                report.failed.push(e);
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
                    report.recovered.push(id);
                    let removed = blocking({
                        let (unsaved, path) = (unsaved.clone(), path.clone());
                        move || unsaved.remove(&path)
                    })
                    .await;
                    if let Err(e) = removed {
                        log::warn!(target: LOGGER_TARGET, "Could not remove {}: {e}", path.display());
                    }
                }
                Err(e) => {
                    log::error!(target: LOGGER_TARGET, "Could not import {}: {e}", path.display());
                    report.failed.push(e);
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

impl RecordFallback for Recovery {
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
 * Runs file work on tokio's blocking threads, so it never stalls a runtime thread.
 */
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, StoreError> + Send + 'static,
) -> Result<T, StoreError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| StoreError::Panicked(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use fliets_workout::recorder::RecordingJournal as _;

    use super::*;
    use crate::test_support::*;
    use crate::Store;

    // Real SQLite in a temp dir, in real time (see database.rs).

    #[tokio::test]
    async fn recovery_rebuilds_an_earlier_run_s_recording() {
        let dir = tempfile::tempdir().unwrap();
        let header = header(None);
        {
            let earlier = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
            earlier.journal.begin(&header).await.unwrap();
            earlier
                .journal
                .append(&header.recording_id, &events())
                .await
                .unwrap();
        }

        let later = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
        let recovery = later.recovery.recover().await.unwrap();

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
            later.recovery.recover().await.unwrap().recovered.is_empty(),
            "once"
        );
    }

    #[tokio::test]
    async fn recovery_leaves_the_current_run_s_recording_alone() {
        let (_dir, store) = store();
        let header = header(None);
        store.journal.begin(&header).await.unwrap();
        store
            .journal
            .append(&header.recording_id, &events())
            .await
            .unwrap();

        let recovery = store.recovery.recover().await.unwrap();

        assert!(recovery.recovered.is_empty());
        assert_eq!(
            store.journal.journal(&header.recording_id).await.unwrap(),
            events()
        );
    }

    #[tokio::test]
    async fn recovery_removes_a_recording_without_events() {
        let dir = tempfile::tempdir().unwrap();
        let header = header(None);
        {
            let earlier = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
            earlier.journal.begin(&header).await.unwrap();
        }

        let later = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
        let recovery = later.recovery.recover().await.unwrap();

        assert!(recovery.recovered.is_empty());
        assert_eq!(row_count(&dir), 0);
    }

    #[tokio::test]
    async fn a_journal_from_a_newer_fliets_is_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let header = header(None);
        {
            let earlier = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
            earlier.journal.begin(&header).await.unwrap();
            earlier
                .journal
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

        let later = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
        let recovery = later.recovery.recover().await.unwrap();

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
    async fn a_kept_record_is_imported_on_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let unsaved = unsaved(header(None), RecordEnd::Stopped);
        Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}))
            .recovery
            .keep(&unsaved)
            .unwrap();
        assert_eq!(fallback_files(&dir).len(), 1);

        let later = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
        let recovery = later.recovery.recover().await.unwrap();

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
            let earlier = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
            earlier.journal.begin(&header).await.unwrap();
            earlier
                .journal
                .append(&header.recording_id, &events()[..2])
                .await
                .unwrap();
            earlier.recovery.keep(&unsaved).unwrap();
        }

        let later = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
        let recovery = later.recovery.recover().await.unwrap();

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
            let earlier = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
            let id = completed(&earlier, header.clone(), RecordEnd::Finished).await;
            earlier
                .recovery
                .keep(&unsaved(header, RecordEnd::Stopped))
                .unwrap();
            id
        };

        let later = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
        later.recovery.recover().await.unwrap();

        assert_eq!(
            later.history.get(id).await.unwrap().record.end,
            RecordEnd::Finished
        );
        assert!(fallback_files(&dir).is_empty());
    }

    #[tokio::test]
    async fn a_file_from_a_newer_fliets_stays_and_the_journals_are_still_recovered() {
        let dir = tempfile::tempdir().unwrap();
        let journal = header(None);
        {
            let earlier = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
            earlier.journal.begin(&journal).await.unwrap();
            earlier
                .journal
                .append(&journal.recording_id, &events())
                .await
                .unwrap();
            earlier
                .recovery
                .keep(&unsaved(header(None), RecordEnd::Stopped))
                .unwrap();
        }
        let file = fallback_files(&dir).remove(0);
        let mut newer: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        newer["format_version"] = serde_json::json!(2);
        std::fs::write(&file, newer.to_string()).unwrap();

        let later = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
        let recovery = later.recovery.recover().await.unwrap();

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
            let earlier = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
            earlier.journal.begin(&header).await.unwrap();
            earlier
                .journal
                .append(&header.recording_id, &events()[..2])
                .await
                .unwrap();
            earlier.recovery.keep(&unsaved).unwrap();
        }
        // The next start can't read the file (from a newer Fliets, say), so it recovers the
        // journal, which has only the first two events.
        let file = fallback_files(&dir).remove(0);
        let readable = std::fs::read_to_string(&file).unwrap();
        let mut newer: serde_json::Value = serde_json::from_str(&readable).unwrap();
        newer["format_version"] = serde_json::json!(2);
        std::fs::write(&file, newer.to_string()).unwrap();
        let id = {
            let next = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
            let recovery = next.recovery.recover().await.unwrap();
            assert_eq!(recovery.failed.len(), 1, "the file");
            let id = recovery.recovered[0];
            let recovered = next.history.get(id).await.unwrap().record;
            assert_eq!(recovered.end, RecordEnd::Recovered);
            id
        };

        std::fs::write(&file, readable).unwrap();
        let later = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
        let recovery = later.recovery.recover().await.unwrap();

        assert_eq!(recovery.recovered, [id]);
        assert_eq!(later.history.get(id).await.unwrap().record, unsaved.record);
        assert!(fallback_files(&dir).is_empty());
    }

    #[tokio::test]
    async fn an_unavailable_store_has_nowhere_to_keep_a_record() {
        let store = Store::unavailable("no app data folder");

        let error = store
            .recovery
            .keep(&unsaved(header(None), RecordEnd::Stopped))
            .unwrap_err();

        assert!(matches!(error, StoreError::NoLocation(_)), "{error}");
    }
}
