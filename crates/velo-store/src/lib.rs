//! The local SQLite database: the only code that knows SQL or the stored formats. Why it is
//! built this way: the Database section of `docs/ARCHITECTURE.md`.

mod codec;
mod completed_workouts;
mod database;
pub mod error;
mod migrations;
pub mod recording_journal;
pub mod recovery;
pub mod retry;
#[cfg(test)]
mod test_support;
mod unsaved_records;
pub mod user_profiles;
pub mod workout_history;
pub mod workout_library;

use std::path::PathBuf;
use std::sync::Arc;

use uuid::Uuid;

use database::Database;
use error::{ErrorSink, StoreError};
use recording_journal::WorkoutJournal;
use recovery::Recovery;
use retry::RetryPolicy;
use user_profiles::UserProfiles;
use workout_history::WorkoutHistory;
use workout_library::WorkoutLibrary;

/**
 * The app's database, through one repository per kind of data. Cheap to clone: every clone
 * talks to the same worker thread, which owns the only connection.
 */
#[derive(Clone)]
pub struct Store {
    database: Database,
    pub library: WorkoutLibrary,
    pub profiles: UserProfiles,
    /** The completed workouts, for the history */
    pub history: WorkoutHistory,
    /** Where the recorder records each workout */
    pub journal: WorkoutJournal,
    /** Brings back what an earlier run was recording when it ended, and keeps a record at exit */
    pub recovery: Recovery,
}

impl Store {
    /**
     * Returns at once. The worker thread opens (and if needed creates and migrates) the file on
     * the first call, so a database problem never holds up or fails the app's setup. Calls
     * fail with `StoreError::Unavailable` until opening succeeds, and each one tries again. A
     * damaged file is renamed (never deleted), a new database takes its place, and `errors`
     * hears about it.
     */
    pub fn open(path: PathBuf, errors: ErrorSink) -> Store {
        Store::new(Database::open(path, errors))
    }

    /**
     * A store with no file, for when the app has no folder to keep it in. Every call fails
     * with `StoreError::Unavailable`, giving `reason`.
     */
    pub fn unavailable(reason: impl Into<String>) -> Store {
        Store::new(Database::missing(reason.into()))
    }

    /**
     * The schema version of the open database, opening it if it isn't yet. The app calls it
     * once at startup, so a database problem shows up right away.
     */
    pub async fn schema_version(&self) -> Result<u32, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, |tx| migrations::user_version(tx))
            .await
    }

    fn new(database: Database) -> Store {
        // On every recording this run begins, so recovery leaves them alone.
        let run_id: Arc<str> = Uuid::new_v4().to_string().into();
        Store {
            library: WorkoutLibrary::new(database.clone()),
            profiles: UserProfiles::new(database.clone()),
            history: WorkoutHistory::new(database.clone()),
            journal: WorkoutJournal::new(database.clone(), run_id.clone()),
            recovery: Recovery::new(database.clone(), run_id),
            database,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn opens_a_new_database_at_the_latest_schema() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));

        assert_eq!(store.schema_version().await.unwrap(), 1);
    }

    #[tokio::test]
    async fn an_unavailable_store_says_why() {
        let store = Store::unavailable("no app data folder");

        let error = store.schema_version().await.unwrap_err();

        assert!(error.to_string().contains("no app data folder"), "{error}");
    }
}
