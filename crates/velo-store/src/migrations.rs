use std::path::{Path, PathBuf};

use rusqlite::{Connection, TransactionBehavior};

use crate::database::sibling;
use crate::error::StoreError;

const LOGGER_TARGET: &str = "Migrations";

/** "VELO", in the file header: a file without it is never migrated */
pub(crate) const APPLICATION_ID: i32 = 0x5645_4C4F;

/**
 * The schema, one migration per version, applied in order. A released migration is never
 * edited: a change is a new migration appended to the list. `user_version` in the file header
 * holds the version a database is at.
 */
pub(crate) const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: SCHEMA_V1,
    },
    Migration {
        version: 2,
        sql: SCHEMA_V2,
    },
];

/**
 * Brings a database from the previous version to `version`. Runs in a transaction with the
 * new `user_version`, so it is applied completely or not at all.
 */
#[derive(Debug, Clone, Copy)]
pub(crate) struct Migration {
    pub version: u32,
    pub sql: &'static str,
}

/**
 * Fails unless the file is a Velo database or a new, empty one. Changes nothing.
 */
pub(crate) fn check_ownership(connection: &Connection, path: &Path) -> Result<(), StoreError> {
    let application_id: i32 =
        connection.pragma_query_value(None, "application_id", |row| row.get(0))?;
    if application_id == APPLICATION_ID {
        return Ok(());
    }
    let objects: i64 =
        connection.query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get(0))?;
    if application_id == 0 && objects == 0 && user_version(connection)? == 0 {
        return Ok(());
    }
    Err(StoreError::ForeignFile {
        path: path.to_path_buf(),
        application_id,
    })
}

/**
 * Fails if a newer Velo migrated the database past what `migrations` know. Changes nothing.
 */
pub(crate) fn check_version(
    connection: &Connection,
    migrations: &[Migration],
) -> Result<(), StoreError> {
    let found = user_version(connection)?;
    let supported = latest_version(migrations);
    if found > supported {
        return Err(StoreError::NewerSchema { found, supported });
    }
    Ok(())
}

/**
 * Applies the migrations the database is missing, each in its own transaction. A database that
 * already had a schema is copied to `<file>.bak-v<version>` first, so a migration that goes
 * wrong can't take the data with it.
 */
pub(crate) fn migrate(
    connection: &mut Connection,
    path: &Path,
    migrations: &[Migration],
) -> Result<(), StoreError> {
    check_version(connection, migrations)?;
    let current = user_version(connection)?;
    let mut pending = migrations
        .iter()
        .filter(|migration| migration.version > current)
        .peekable();
    if pending.peek().is_none() {
        return Ok(());
    }
    if current > 0 {
        let backup = back_up(connection, path, current)?;
        log::info!(target: LOGGER_TARGET, "Backed the database up to {}", backup.display());
    }

    for migration in pending {
        apply(connection, migration).map_err(|source| StoreError::Migration {
            version: migration.version,
            source,
        })?;
        log::info!(target: LOGGER_TARGET, "Migrated the database to version {}", migration.version);
    }
    Ok(())
}

pub(crate) fn user_version(connection: &Connection) -> Result<u32, StoreError> {
    Ok(connection.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

fn latest_version(migrations: &[Migration]) -> u32 {
    migrations.last().map_or(0, |migration| migration.version)
}

/**
 * Copies the database to `<file>.bak-v<version>`, or keeps the copy an earlier, failed
 * migration made from the same version. Writes a temporary file and renames it, so a copy that
 * exists is complete.
 */
fn back_up(connection: &Connection, path: &Path, version: u32) -> Result<PathBuf, StoreError> {
    let backup = sibling(path, &format!(".bak-v{version}"));
    if backup.exists() {
        return Ok(backup);
    }
    let partial = sibling(&backup, ".partial");
    if partial.exists() {
        std::fs::remove_file(&partial)?;
    }
    let target = partial.to_str().ok_or_else(|| {
        std::io::Error::other(format!("{} is not valid UTF-8", partial.display()))
    })?;
    connection.execute("VACUUM INTO ?1", [target])?;
    std::fs::rename(&partial, &backup)?;
    Ok(backup)
}

fn apply(connection: &mut Connection, migration: &Migration) -> rusqlite::Result<()> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    transaction.execute_batch(migration.sql)?;
    transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
    transaction.pragma_update(None, "user_version", migration.version)?;
    transaction.commit()
}

/** Released: never edit, append a migration instead. */
const SCHEMA_V1: &str = "
CREATE TABLE user_profile (
  id INTEGER PRIMARY KEY CHECK (id = 1),               -- one rider for now
  name TEXT NOT NULL,
  weight_g INTEGER CHECK (weight_g IS NULL OR weight_g > 0),
  ftp_w INTEGER CHECK (ftp_w IS NULL OR ftp_w > 0),
  updated_at INTEGER NOT NULL                          -- unix ms
);

CREATE TABLE workouts (                                -- available workouts
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,                                  -- can be renamed
  source_hash TEXT NOT NULL UNIQUE,                    -- SHA-256 of the imported file: importing it again does nothing
  format_version INTEGER NOT NULL,
  blocks TEXT NOT NULL,                                -- versioned JSON: Vec<Block>
  imported_at INTEGER NOT NULL
);

CREATE TABLE completed_workouts (
  id INTEGER PRIMARY KEY,
  recording_id TEXT NOT NULL UNIQUE,                   -- UUID from the recorder: a retried begin can't duplicate
  run_id TEXT NOT NULL,                                -- which app run recorded it, for recovery
  workout_id INTEGER REFERENCES workouts(id) ON DELETE SET NULL,
  workout_name TEXT NOT NULL,                          -- the name as ridden: kept on rename and delete
  started_at INTEGER NOT NULL,
  ended_at INTEGER,
  status TEXT NOT NULL CHECK (status IN ('recording','finished','stopped','recovered')),
  elapsed_ms INTEGER, paused_ms INTEGER,               -- summary columns: the list never decodes JSON
  format_version INTEGER,
  data TEXT,                                           -- versioned JSON: WorkoutRecord, NULL while recording
  CHECK ((status = 'recording') = (data IS NULL))
);

CREATE TABLE recording_journal (                       -- append-only while a workout records
  completed_workout_id INTEGER NOT NULL REFERENCES completed_workouts(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  format_version INTEGER NOT NULL,
  event TEXT NOT NULL,                                 -- versioned JSON: RecordingEvent
  PRIMARY KEY (completed_workout_id, seq)
) WITHOUT ROWID;
";

/** Released: never edit, append a migration instead. */
const SCHEMA_V2: &str = "
CREATE TABLE last_devices (                            -- reconnected when the app starts
  role TEXT PRIMARY KEY CHECK (role IN ('trainer','heart_rate_monitor')),
  device_id TEXT NOT NULL,                             -- the platform's peripheral id
  connected_at INTEGER NOT NULL                        -- unix ms
);
";

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    const WITH_V3: &[Migration] = &[
        MIGRATIONS[0],
        MIGRATIONS[1],
        Migration {
            version: 3,
            sql: "ALTER TABLE user_profile ADD COLUMN max_hr_bpm INTEGER;",
        },
    ];
    const WITH_BROKEN_V3: &[Migration] = &[
        MIGRATIONS[0],
        MIGRATIONS[1],
        Migration {
            version: 3,
            sql: "CREATE TABLE gears (id INTEGER PRIMARY KEY); ALTER TABLE no_such_table ADD x;",
        },
    ];

    #[test]
    fn versions_count_up_from_one() {
        let versions: Vec<u32> = MIGRATIONS
            .iter()
            .map(|migration| migration.version)
            .collect();
        let expected: Vec<u32> = (1..=versions.len() as u32).collect();

        assert_eq!(versions, expected);
    }

    #[test]
    fn migrates_a_new_database_to_the_latest_version() {
        let (_dir, path, mut connection) = new_database();

        migrate(&mut connection, &path, MIGRATIONS).unwrap();

        assert_eq!(user_version(&connection).unwrap(), 2);
        let application_id: i32 = connection
            .pragma_query_value(None, "application_id", |row| row.get(0))
            .unwrap();
        assert_eq!(application_id, APPLICATION_ID);
        assert_eq!(
            tables(&connection),
            [
                "completed_workouts",
                "last_devices",
                "recording_journal",
                "user_profile",
                "workouts"
            ]
        );
        assert!(!sibling(&path, ".bak-v0").exists(), "nothing to back up");
    }

    #[test]
    fn migrating_again_changes_nothing() {
        let (_dir, path, mut connection) = new_database();
        migrate(&mut connection, &path, MIGRATIONS).unwrap();

        migrate(&mut connection, &path, MIGRATIONS).unwrap();

        assert_eq!(user_version(&connection).unwrap(), 2);
        assert!(!sibling(&path, ".bak-v2").exists());
    }

    #[test]
    fn backs_up_before_migrating_an_existing_database() {
        let (_dir, path, mut connection) = new_database();
        migrate(&mut connection, &path, MIGRATIONS).unwrap();
        insert_profile(&connection);

        migrate(&mut connection, &path, WITH_V3).unwrap();

        assert_eq!(user_version(&connection).unwrap(), 3);
        let backup = Connection::open(sibling(&path, ".bak-v2")).unwrap();
        assert_eq!(user_version(&backup).unwrap(), 2);
        assert_eq!(profile_name(&backup), "Lyn");
        assert!(!sibling(&path, ".bak-v2.partial").exists());
    }

    #[test]
    fn a_failed_migration_leaves_the_database_at_its_version() {
        let (_dir, path, mut connection) = new_database();
        migrate(&mut connection, &path, MIGRATIONS).unwrap();
        insert_profile(&connection);

        let error = migrate(&mut connection, &path, WITH_BROKEN_V3).unwrap_err();

        assert!(
            matches!(error, StoreError::Migration { version: 3, .. }),
            "{error}"
        );
        assert_eq!(user_version(&connection).unwrap(), 2);
        assert!(!tables(&connection).contains(&"gears".to_string()));
        assert_eq!(profile_name(&connection), "Lyn");
        assert!(sibling(&path, ".bak-v2").exists());
    }

    #[test]
    fn a_newer_schema_is_refused() {
        let (_dir, path, mut connection) = new_database();
        migrate(&mut connection, &path, WITH_V3).unwrap();

        let error = migrate(&mut connection, &path, MIGRATIONS).unwrap_err();

        assert!(
            matches!(
                error,
                StoreError::NewerSchema {
                    found: 3,
                    supported: 2
                }
            ),
            "{error}"
        );
        assert_eq!(user_version(&connection).unwrap(), 3);
    }

    #[test]
    fn a_new_database_and_a_velo_database_are_ours() {
        let (_dir, path, mut connection) = new_database();
        check_ownership(&connection, &path).unwrap();

        migrate(&mut connection, &path, MIGRATIONS).unwrap();

        check_ownership(&connection, &path).unwrap();
    }

    #[test]
    fn another_application_id_is_foreign() {
        let (_dir, path, connection) = new_database();
        connection
            .pragma_update(None, "application_id", 0x1234)
            .unwrap();

        let error = check_ownership(&connection, &path).unwrap_err();

        assert!(
            matches!(
                error,
                StoreError::ForeignFile {
                    application_id: 0x1234,
                    ..
                }
            ),
            "{error}"
        );
    }

    #[test]
    fn a_database_with_tables_but_no_application_id_is_foreign() {
        let (_dir, path, connection) = new_database();
        connection
            .execute_batch("CREATE TABLE notes (text TEXT);")
            .unwrap();

        let error = check_ownership(&connection, &path).unwrap_err();

        assert!(matches!(
            error,
            StoreError::ForeignFile {
                application_id: 0,
                ..
            }
        ));
    }

    #[test]
    fn the_schema_allows_one_rider() {
        let connection = migrated();
        insert_profile(&connection);

        let second = connection.execute(
            "INSERT INTO user_profile (id, name, updated_at) VALUES (2, 'Other', 0)",
            [],
        );

        assert_eq!(
            constraint_code(second),
            Some(rusqlite::ErrorCode::ConstraintViolation)
        );
    }

    #[test]
    fn a_last_device_is_a_trainer_or_a_heart_rate_monitor_once_each() {
        let connection = migrated();
        let insert = |role: &str| {
            connection.execute(
                "INSERT INTO last_devices (role, device_id, connected_at) VALUES (?1, 'id', 0)",
                [role],
            )
        };

        insert("trainer").unwrap();
        insert("heart_rate_monitor").unwrap();
        assert!(constraint_code(insert("trainer")).is_some());
        assert!(constraint_code(insert("power_meter")).is_some());
    }

    #[test]
    fn a_completed_workout_has_data_exactly_when_it_is_no_longer_recording() {
        let connection = migrated();
        let insert = |status: &str, data: Option<&str>| {
            connection.execute(
                "INSERT INTO completed_workouts
                   (recording_id, run_id, workout_name, started_at, status, data)
                 VALUES (?1, 'run', 'Sweet spot', 0, ?2, ?3)",
                rusqlite::params![format!("{status}-{data:?}"), status, data],
            )
        };

        insert("recording", None).unwrap();
        insert("finished", Some("{}")).unwrap();
        assert!(constraint_code(insert("recording", Some("{}"))).is_some());
        assert!(constraint_code(insert("finished", None)).is_some());
        assert!(constraint_code(insert("paused", Some("{}"))).is_some());
    }

    #[test]
    fn deleting_a_completed_workout_deletes_its_journal() {
        let connection = migrated();
        connection
            .pragma_update(None, "foreign_keys", true)
            .unwrap();
        connection
            .execute_batch(
                "INSERT INTO completed_workouts
                   (id, recording_id, run_id, workout_name, started_at, status)
                 VALUES (1, 'r1', 'run', 'Sweet spot', 0, 'recording');
                 INSERT INTO recording_journal VALUES (1, 0, 1, '{}'), (1, 1, 1, '{}');
                 DELETE FROM completed_workouts WHERE id = 1;",
            )
            .unwrap();

        let rows: i64 = connection
            .query_row("SELECT count(*) FROM recording_journal", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(rows, 0);
    }

    fn new_database() -> (TempDir, PathBuf, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("velo.db");
        let connection = Connection::open(&path).unwrap();
        (dir, path, connection)
    }

    fn migrated() -> Connection {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection, Path::new(":memory:"), MIGRATIONS).unwrap();
        connection
    }

    fn insert_profile(connection: &Connection) {
        connection
            .execute(
                "INSERT INTO user_profile (id, name, updated_at) VALUES (1, 'Lyn', 0)",
                [],
            )
            .unwrap();
    }

    fn profile_name(connection: &Connection) -> String {
        connection
            .query_row("SELECT name FROM user_profile WHERE id = 1", [], |row| {
                row.get(0)
            })
            .unwrap()
    }

    fn tables(connection: &Connection) -> Vec<String> {
        let mut statement = connection
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
            .unwrap();
        let names = statement.query_map([], |row| row.get(0)).unwrap();
        names.collect::<Result<_, _>>().unwrap()
    }

    fn constraint_code(result: rusqlite::Result<usize>) -> Option<rusqlite::ErrorCode> {
        result.err().and_then(|error| error.sqlite_error_code())
    }
}
