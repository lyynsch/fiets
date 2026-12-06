//! The local SQLite database: the only code that knows SQL or the stored formats. Why it is
//! built this way: the Database section of `docs/ARCHITECTURE.md`.

mod codec;
mod completed_workouts;
mod database;
pub mod error;
pub mod intervals;
pub mod last_devices;
pub mod planned_workouts;
pub mod recording_journal;
pub mod recovery;
pub mod retry;
mod schema;
pub mod sync;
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
use intervals::IntervalsLinks;
use last_devices::LastDevices;
use planned_workouts::PlannedWorkouts;
use recording_journal::WorkoutJournal;
use recovery::Recovery;
use retry::RetryPolicy;
use sync::SyncLog;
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
    /** When the rider means to ride which workout */
    pub plans: PlannedWorkouts,
    /** The completed workouts, for the history */
    pub history: WorkoutHistory,
    /** Where the recorder records each workout */
    pub journal: WorkoutJournal,
    /** Brings back what an earlier run was recording when it ended, and keeps a record at exit */
    pub recovery: Recovery,
    /** The devices to connect again at startup */
    pub last_devices: LastDevices,
    /** The intervals.icu account, the plans' links to it and the rides to upload */
    pub intervals: IntervalsLinks,
    /** What changed here for the rider's other devices, and merging theirs */
    pub sync: SyncLog,
}

impl Store {
    /**
     * Returns at once. The worker thread opens (and if needed creates) the file on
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
            .read(RetryPolicy::Interactive, |tx| schema::user_version(tx))
            .await
    }

    fn new(database: Database) -> Store {
        // On every recording this run begins, so recovery leaves them alone.
        let run_id: Arc<str> = Uuid::new_v4().to_string().into();
        Store {
            library: WorkoutLibrary::new(database.clone()),
            profiles: UserProfiles::new(database.clone()),
            plans: PlannedWorkouts::new(database.clone()),
            history: WorkoutHistory::new(database.clone()),
            journal: WorkoutJournal::new(database.clone(), run_id.clone()),
            recovery: Recovery::new(database.clone(), run_id),
            last_devices: LastDevices::new(database.clone()),
            intervals: IntervalsLinks::new(database.clone()),
            sync: SyncLog::new(database.clone()),
            database,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /** A database at schema version 1 with a profile, a workout and a completed workout */
    const V1_DATABASE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fiets.v1.db");

    #[tokio::test]
    async fn opens_a_new_database_at_the_schema_version() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));

        assert_eq!(
            store.schema_version().await.unwrap(),
            schema::SCHEMA_VERSION
        );
    }

    #[tokio::test]
    async fn a_version_1_database_is_migrated_with_a_copy_and_keeps_its_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fiets.db");
        std::fs::copy(V1_DATABASE, &path).unwrap();

        let store = Store::open(path, Arc::new(|_| {}));

        assert_eq!(store.schema_version().await.unwrap(), 2);
        let backups: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with("fiets.db.v1-backup-"))
            .collect();
        assert_eq!(backups.len(), 1, "{backups:?}");
        // What was there is this device's, ready to sync
        let synced = store.sync.changes_since(0).await.unwrap().changes;
        let entities: std::collections::BTreeSet<_> =
            synced.iter().map(|c| c.entity.as_str()).collect();
        assert_eq!(
            entities,
            ["profile", "workout", "workout_tag"].into_iter().collect()
        );
        assert_eq!(store.profiles.get().await.unwrap().unwrap().name, "Lyn");
        let workouts = store.library.list().await.unwrap();
        assert_eq!(workouts.len(), 1);
        assert_eq!(
            workouts[0].labels,
            workout_library::WorkoutLabels {
                category: Some(workout_library::WorkoutCategory::SweetSpot),
                tags: vec!["indoor".into()],
            }
        );
        assert_eq!(
            workouts[0].duration_ms,
            i64::MAX as u64,
            "its last block never ends"
        );
        assert_eq!(
            store
                .library
                .get(workouts[0].id)
                .await
                .unwrap()
                .blocks
                .len(),
            6
        );
        let history = store.history.list().await.unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(
            history[0].workout_name.as_deref(),
            Some(workouts[0].name.as_str())
        );
        store.history.get(history[0].id).await.unwrap();
        assert_eq!(
            store.last_devices.get().await.unwrap(),
            last_devices::RememberedDevices::default()
        );
    }

    #[tokio::test]
    async fn an_unavailable_store_says_why() {
        let store = Store::unavailable("no app data folder");

        let error = store.schema_version().await.unwrap_err();

        assert!(error.to_string().contains("no app data folder"), "{error}");
    }
}
