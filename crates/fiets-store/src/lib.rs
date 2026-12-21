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
    /**
     * Version 2, released with v0.2.0: the version 1 one migrated, plus a workout made in the
     * editor (endurance, tagged "short") planned with the note "Easy day"
     */
    const V2_DATABASE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fiets.v2.db");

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
    async fn a_version_1_database_from_before_the_release_is_migrated_too() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fiets.db");
        std::fs::copy(V1_DATABASE, &path).unwrap();
        // What builds before 2026-12-06 made: version 1 without the perceived effort
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(
                "ALTER TABLE completed_workouts DROP COLUMN perceived_effort;
                 ALTER TABLE intervals_uploads DROP COLUMN effort_sent;",
            )
            .unwrap();

        let store = Store::open(path, Arc::new(|_| {}));

        assert_eq!(
            store.schema_version().await.unwrap(),
            schema::SCHEMA_VERSION
        );
        assert_eq!(store.history.list().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_migration_that_fails_again_and_again_keeps_one_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fiets.db");
        std::fs::copy(V1_DATABASE, &path).unwrap();
        let mut connection = rusqlite::Connection::open(&path).unwrap();
        // A table the migration creates, so it fails each time
        connection
            .execute_batch("CREATE TABLE sync_state (x INTEGER);")
            .unwrap();

        for _ in 0..3 {
            assert!(schema::migrate_if_older(&mut connection, &path).is_err());
        }

        let backups = std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                name.to_string_lossy().starts_with("fiets.db.v1-backup-")
            })
            .count();
        assert_eq!(backups, 1);
    }

    #[tokio::test]
    async fn a_broken_or_older_copy_is_no_reason_to_skip_the_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fiets.db");
        // Half a copy from an attempt that ran out of disk
        let truncated = std::fs::read(V1_DATABASE).unwrap();
        std::fs::write(
            dir.path().join("fiets.db.v1-backup-1"),
            &truncated[..truncated.len() / 3],
        )
        .unwrap();
        // A whole copy, but taken before the database was restored
        std::fs::copy(V1_DATABASE, dir.path().join("fiets.db.v1-backup-2")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::copy(V1_DATABASE, &path).unwrap();

        let store = Store::open(path, Arc::new(|_| {}));

        assert_eq!(
            store.schema_version().await.unwrap(),
            schema::SCHEMA_VERSION
        );
        let backups: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with("fiets.db.v1-backup-"))
            .collect();
        assert_eq!(backups.len(), 3, "{backups:?}");
        assert!(!backups.iter().any(|name| name.ends_with(".partial")));
    }

    #[tokio::test]
    async fn a_version_1_database_is_migrated_with_a_copy_and_keeps_its_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fiets.db");
        std::fs::copy(V1_DATABASE, &path).unwrap();

        let store = Store::open(path, Arc::new(|_| {}));

        assert_eq!(
            store.schema_version().await.unwrap(),
            schema::SCHEMA_VERSION
        );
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
            ["profile", "ride", "workout", "workout_tag"]
                .into_iter()
                .collect()
        );
        let profile_version = synced
            .iter()
            .find(|c| c.entity == "profile" && c.field == "name")
            .unwrap()
            .version;
        let updated_at: i64 = synced
            .iter()
            .find(|c| c.entity == "profile" && c.field == "updated_at")
            .and_then(|c| c.value.as_deref())
            .map(|value| serde_json::from_str::<[i64; 1]>(value).unwrap()[0])
            .unwrap();
        assert_eq!(
            profile_version,
            updated_at * sync::tables::HLC_PER_MS,
            "versioned by when it was last changed, so the latest profile wins a first sync"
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
    async fn a_version_2_database_is_migrated_with_a_copy_and_takes_the_links_and_cues_its_peers_sent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fiets.db");
        std::fs::copy(V2_DATABASE, &path).unwrap();
        // Peers at versions 3 and 4 sent a link and cues while this device was at version 2: in
        // the clock only
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(
                r#"INSERT INTO sync_clock (entity, row_key, field, value, version, site_id, db_version)
                   SELECT 'workout', sync_id, 'recipe', '["vo2max",60]', 1, 'peer', 0
                   FROM workouts WHERE name = 'Made in the editor';
                   INSERT INTO sync_clock (entity, row_key, field, value, version, site_id, db_version)
                   SELECT 'workout', sync_id, 'cues',
                          json_array(1, '[{"block":0,"offset_ms":0,"message":"Go"}]'), 1, 'peer', 0
                   FROM workouts WHERE name = 'Made in the editor';"#,
            )
            .unwrap();

        let store = Store::open(path, Arc::new(|_| {}));

        assert_eq!(
            store.schema_version().await.unwrap(),
            schema::SCHEMA_VERSION
        );
        let backups = std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                name.to_string_lossy().starts_with("fiets.db.v2-backup-")
            })
            .count();
        assert_eq!(backups, 1);
        let workouts = store.library.list().await.unwrap();
        assert_eq!(workouts.len(), 2);
        let made = workouts
            .iter()
            .find(|w| w.name == "Made in the editor")
            .unwrap();
        let link = workout_library::RecipeLink {
            recipe_id: "vo2max".into(),
            minutes: 60,
        };
        assert_eq!(made.recipe, Some(link));
        assert!(workouts
            .iter()
            .any(|w| w.name == "Sweet spot" && w.recipe.is_none()));
        let made_with_cues = store.library.get(made.id).await.unwrap();
        let go = fiets_workout::workout_parser::Cue {
            block: 0,
            offset_ms: 0,
            message: "Go".into(),
            duration_ms: None,
        };
        assert_eq!(made_with_cues.cues, vec![go.clone()]);
        let sweet_spot = workouts.iter().find(|w| w.name == "Sweet spot").unwrap();
        assert!(store
            .library
            .get(sweet_spot.id)
            .await
            .unwrap()
            .cues
            .is_empty());
        let plans = store.plans.list(0, i64::MAX).await.unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].note.as_deref(), Some("Easy day"));
        assert_eq!(store.history.list().await.unwrap().len(), 1);

        // The new triggers record a link change, the old ones still the rest
        let before = store.sync.changes_since(0).await.unwrap().up_to;
        store
            .library
            .remake(
                made.id,
                &fiets_workout::workout_parser::Workout {
                    name: made.name.clone(),
                    blocks: vec![fiets_workout::workout_parser::Block::SteadyState {
                        duration_ms: 90 * 60_000,
                        power: 1.1,
                        cadence: None,
                    }],
                    cues: vec![],
                },
                &workout_library::RecipeLink {
                    recipe_id: "vo2max".into(),
                    minutes: 90,
                },
            )
            .await
            .unwrap();
        let fields: std::collections::BTreeSet<_> = store
            .sync
            .changes_since(before)
            .await
            .unwrap()
            .changes
            .into_iter()
            .map(|c| c.field)
            .collect();
        assert_eq!(fields, ["blocks", "recipe"].map(String::from).into());

        // ...and a change of the cues, and nothing else of the workout
        let before = store.sync.changes_since(0).await.unwrap().up_to;
        let mut workout = store.library.get(made.id).await.unwrap().workout();
        workout.cues = vec![fiets_workout::workout_parser::Cue {
            message: "Go now".into(),
            ..go
        }];
        store
            .library
            .update(made.id, &workout, &made.labels)
            .await
            .unwrap();
        let fields: std::collections::BTreeSet<_> = store
            .sync
            .changes_since(before)
            .await
            .unwrap()
            .changes
            .into_iter()
            .map(|c| c.field)
            .collect();
        // (The tags are written again by any update.)
        assert!(fields.contains("cues"), "{fields:?}");
        assert!(
            !fields.contains("blocks") && !fields.contains("name"),
            "{fields:?}"
        );
    }

    #[tokio::test]
    async fn an_unavailable_store_says_why() {
        let store = Store::unavailable("no app data folder");

        let error = store.schema_version().await.unwrap_err();

        assert!(error.to_string().contains("no app data folder"), "{error}");
    }
}
