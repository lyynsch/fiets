use std::path::Path;

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

use crate::database::{sibling, unix_ms_now};
use crate::error::StoreError;
use crate::sync::tables;

const LOGGER_TARGET: &str = "Schema";
/** What a copy of the database is named while it is written */
const PARTIAL: &str = ".partial";

/** "FETS", in the file header: a file without it is never changed */
pub(crate) const APPLICATION_ID: i32 = 0x4645_5453;

/**
 * The schema version the app works with, in `user_version` in the file header. `SCHEMA` (version
 * 1, released with v0.1.0) is frozen; `MIGRATIONS` take it from there, one version each (2,
 * syncing, released with v0.2.0; 3, built-in workouts; 4, cues).
 */
pub(crate) const SCHEMA_VERSION: u32 = 4;

/** A migration from the version before it, run in the transaction that sets the version */
type Migration = fn(&Transaction<'_>) -> Result<(), StoreError>;

/** `MIGRATIONS[n]` takes a database from version n + 1 to n + 2 */
const MIGRATIONS: [Migration; 3] = [to_version_2, to_version_3, to_version_4];

/**
 * Fails unless the file is a Fiets database or a new, empty one. Changes nothing.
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
 * Fails if the database has a schema version this Fiets doesn't know. Changes nothing.
 */
pub(crate) fn check_version(connection: &Connection) -> Result<(), StoreError> {
    let found = user_version(connection)?;
    if found > SCHEMA_VERSION {
        return Err(StoreError::NewerSchema {
            found,
            supported: SCHEMA_VERSION,
        });
    }
    Ok(())
}

/**
 * Creates the tables in a new database, in one transaction with the application id and the
 * schema version, so a database has all of them or none. A database that has them is left as
 * it is.
 */
pub(crate) fn create_if_new(connection: &mut Connection) -> Result<(), StoreError> {
    if user_version(connection)? != 0 {
        return Ok(());
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    transaction.execute_batch(SCHEMA)?;
    for migration in MIGRATIONS {
        migration(&transaction)?;
    }
    check_foreign_keys(&transaction)?;
    transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
    transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    transaction.commit()?;
    log::info!(target: LOGGER_TARGET, "Created the database at schema version {SCHEMA_VERSION}");
    Ok(())
}

/**
 * Brings a database of an older schema version up to `SCHEMA_VERSION`: first a copy of the file
 * beside it (`<file>.v<N>-backup-<unix ms>`, never removed by Fiets; written as `.partial`
 * and renamed once whole), then every migration in one transaction, so a database is either
 * all migrated or as it was.
 */
pub(crate) fn migrate_if_older(connection: &mut Connection, path: &Path) -> Result<(), StoreError> {
    let found = user_version(connection)?;
    if found == 0 || found >= SCHEMA_VERSION {
        return Ok(());
    }
    let prefix = format!(".v{found}-backup-");
    if !has_usable_backup(path, &prefix, found) {
        let backup = sibling(path, &format!("{prefix}{}", unix_ms_now()));
        let partial = sibling(&backup, PARTIAL);
        let copied = connection
            .execute("VACUUM INTO ?1", [partial.to_string_lossy()])
            .map_err(StoreError::from)
            .and_then(|_| Ok(std::fs::rename(&partial, &backup)?));
        if let Err(e) = copied {
            // Half a copy is no copy: gone, so it is never mistaken for one
            let _ = std::fs::remove_file(&partial);
            return Err(e);
        }
        log::info!(target: LOGGER_TARGET, "Kept a copy of the version {found} database as {}", backup.display());
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let first = usize::try_from(found)
        .unwrap_or(usize::MAX)
        .saturating_sub(1);
    for migration in MIGRATIONS.iter().skip(first) {
        migration(&transaction)?;
    }
    check_foreign_keys(&transaction)?;
    transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    transaction.commit()?;
    log::info!(target: LOGGER_TARGET, "Migrated the database from schema version {found} to {SCHEMA_VERSION}");
    Ok(())
}

/**
 * Whether a copy beside `path` (named `path`'s name and then `prefix`) is the database as it
 * is now: kept before an attempt to migrate that failed and rolled back. Opening is retried,
 * and a copy per attempt would fill the disk. A copy only counts if it is whole (not
 * `.partial`), opens at version `found`, passes quick_check and is no older than the database
 * file, so a copy from before the file was replaced or restored doesn't.
 */
fn has_usable_backup(path: &Path, prefix: &str, found: u32) -> bool {
    let start = sibling(path, prefix);
    let (Some(dir), Some(start)) = (path.parent(), start.file_name()) else {
        return false;
    };
    let start = start.to_string_lossy().into_owned();
    let Some(changed) = last_changed(path) else {
        return false;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        name.starts_with(&start)
            && !name.ends_with(PARTIAL)
            && entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|taken| taken >= changed)
            && is_whole_copy(&entry.path(), found)
    })
}

/** When the database file or its write-ahead log was last written */
fn last_changed(path: &Path) -> Option<std::time::SystemTime> {
    let main = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    let wal = std::fs::metadata(sibling(path, "-wal")).and_then(|m| m.modified());
    Some(wal.map_or(main, |wal| wal.max(main)))
}

/** Whether `copy` opens as a database of version `found` that passes quick_check */
fn is_whole_copy(copy: &Path, found: u32) -> bool {
    let check = || -> Result<bool, rusqlite::Error> {
        let connection = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let version: u32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let result: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        Ok(version == found && result == "ok")
    };
    check().unwrap_or(false)
}

/**
 * Migrations run with foreign keys off (a table rebuilt must not cascade into its children),
 * so they are checked before the transaction commits: a violation leaves the database as it
 * was.
 */
fn check_foreign_keys(tx: &Transaction<'_>) -> Result<(), StoreError> {
    let violations: i64 =
        tx.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })?;
    if violations > 0 {
        return Err(StoreError::Sqlite(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY),
            Some(format!(
                "{violations} foreign key violations after migrating"
            )),
        )));
    }
    Ok(())
}

/**
 * Version 2: syncing between devices (`crate::sync`). Each workout gets a sync id every device
 * knows it by, and the synced tables' triggers record each change in `sync_clock`. What is
 * there already is recorded as this device's. A completed workout may now be another
 * device's, synced without its record (`recorded_here` 0), so its table is rebuilt.
 */
fn to_version_2(tx: &Transaction<'_>) -> Result<(), StoreError> {
    // Version 1 got these the day before it was released: a database made by an earlier build
    // says version 1 without them.
    add_missing_column(
        tx,
        "completed_workouts",
        "perceived_effort",
        "TEXT CHECK (perceived_effort IN ('easy','moderate','hard','very_hard'))",
    )?;
    add_missing_column(tx, "intervals_uploads", "effort_sent", "TEXT")?;
    tx.execute_batch(REBUILD_COMPLETED_WORKOUTS)?;
    tx.execute_batch(SYNC_SCHEMA)?;
    tx.execute_batch(
        "UPDATE workouts SET sync_id = CASE
           WHEN source_hash IS NOT NULL THEN 'file:' || source_hash
           ELSE coalesce(created_key, lower(hex(randomblob(16)))) END;",
    )?;
    tx.execute_batch(&tables::backfill_sql(2))?;
    tx.execute_batch(&tables::triggers_sql(2))?;
    Ok(())
}

/**
 * A workout made from a built-in one keeps which (`recipe_id`) and how long (`recipe_minutes`),
 * so its duration can be changed again; synced as the group `recipe`. A link a peer sent while
 * this device was at version 2 is in the clock already, and comes into the columns here.
 */
fn to_version_3(tx: &Transaction<'_>) -> Result<(), StoreError> {
    tx.execute_batch(BUILT_IN_WORKOUTS_SCHEMA)?;
    tx.execute_batch(&tables::drop_triggers_sql(tx)?)?;
    tx.execute_batch(&tables::triggers_sql(3))?;
    Ok(())
}

/**
 * A workout keeps its cues, the messages shown to the rider during it (`cues`, versioned JSON
 * like the blocks); synced as the group `cues`. Cues a peer sent while this device was at
 * version 2 or 3 are in the clock already, and come into the columns here.
 */
fn to_version_4(tx: &Transaction<'_>) -> Result<(), StoreError> {
    tx.execute_batch(CUES_SCHEMA)?;
    tx.execute_batch(&tables::drop_triggers_sql(tx)?)?;
    tx.execute_batch(&tables::triggers_sql(4))?;
    Ok(())
}

/** Adds `column` to `table` unless it has it. The names are this file's, never a rider's. */
fn add_missing_column(
    tx: &Transaction<'_>,
    table: &str,
    column: &str,
    definition: &str,
) -> Result<(), StoreError> {
    let has: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        [table, column],
        |row| row.get(0),
    )?;
    if !has {
        tx.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {definition};"
        ))?;
        log::info!(target: LOGGER_TARGET, "Added {table}.{column}, which an early version 1 lacked");
    }
    Ok(())
}

/**
 * Released with version 2: never edited. SQLite can't change a CHECK, so the table is made
 * anew, with the same columns plus `recorded_here`, and takes the old one's place (the
 * procedure in SQLite's ALTER TABLE documentation, foreign keys off).
 */
const REBUILD_COMPLETED_WORKOUTS: &str = "
CREATE TABLE completed_workouts_v2 (
  id INTEGER PRIMARY KEY,
  recording_id TEXT NOT NULL UNIQUE,                   -- UUID from the recorder: a retried begin can't duplicate; what every device knows it by
  run_id TEXT NOT NULL,                                -- which app run recorded it, for recovery; '' for another device's
  workout_id INTEGER REFERENCES workouts(id) ON DELETE SET NULL, -- its name is the workout's
  planned_workout_id INTEGER REFERENCES planned_workouts(id) ON DELETE SET NULL,
  started_at INTEGER NOT NULL,
  ended_at INTEGER,
  status TEXT NOT NULL CHECK (status IN ('recording','finished','stopped','recovered')),
  elapsed_ms INTEGER, paused_ms INTEGER,               -- summary columns: the list never decodes JSON
  format_version INTEGER,
  data TEXT,                                           -- versioned JSON: WorkoutRecord, NULL while recording or recorded elsewhere
  perceived_effort TEXT CHECK (perceived_effort IN ('easy','moderate','hard','very_hard')), -- the rider's, after the ride
  recorded_here INTEGER NOT NULL DEFAULT 1 CHECK (recorded_here IN (0, 1)), -- 0: another device's ride, synced without its record
  CHECK (CASE WHEN recorded_here = 1 THEN (status = 'recording') = (data IS NULL)
              ELSE status != 'recording' AND data IS NULL END)
);
INSERT INTO completed_workouts_v2 (id, recording_id, run_id, workout_id, planned_workout_id,
    started_at, ended_at, status, elapsed_ms, paused_ms, format_version, data, perceived_effort)
  SELECT id, recording_id, run_id, workout_id, planned_workout_id, started_at, ended_at, status,
    elapsed_ms, paused_ms, format_version, data, perceived_effort FROM completed_workouts;
DROP TABLE completed_workouts;
ALTER TABLE completed_workouts_v2 RENAME TO completed_workouts;
CREATE INDEX completed_workouts_by_plan ON completed_workouts(planned_workout_id);
";

/** Version 3: never edited once released. */
const BUILT_IN_WORKOUTS_SCHEMA: &str = "
ALTER TABLE workouts ADD COLUMN recipe_id TEXT;         -- the built-in workout it was made from, NULL: none (or edited since)
ALTER TABLE workouts ADD COLUMN recipe_minutes INTEGER CHECK (recipe_minutes > 0); -- the length it was made at, set with recipe_id
UPDATE workouts SET recipe_id = json_extract(c.value, '$[0]'), recipe_minutes = json_extract(c.value, '$[1]')
  FROM sync_clock c
  WHERE c.entity = 'workout' AND c.field = 'recipe' AND c.row_key = workouts.sync_id
    AND json_type(c.value, '$[0]') = 'text' AND json_type(c.value, '$[1]') = 'integer'
    AND json_extract(c.value, '$[1]') > 0;
";

/** Version 4: never edited once released. */
const CUES_SCHEMA: &str = "
ALTER TABLE workouts ADD COLUMN cues_format_version INTEGER; -- set with cues
ALTER TABLE workouts ADD COLUMN cues TEXT CHECK ((cues IS NULL) = (cues_format_version IS NULL)); -- versioned JSON: Vec<Cue>, NULL: none
UPDATE workouts SET cues_format_version = json_extract(c.value, '$[0]'), cues = json_extract(c.value, '$[1]')
  FROM sync_clock c
  WHERE c.entity = 'workout' AND c.field = 'cues' AND c.row_key = workouts.sync_id
    AND json_type(c.value, '$[0]') = 'integer' AND json_type(c.value, '$[1]') = 'text';
";

/** Released with version 2: never edited. */
const SYNC_SCHEMA: &str = "
ALTER TABLE workouts ADD COLUMN sync_id TEXT;          -- what every device knows it by: 'file:<source_hash>' or a UUID
CREATE UNIQUE INDEX workouts_by_sync_id ON workouts(sync_id);

ALTER TABLE planned_workouts ADD COLUMN intervals_athlete_id TEXT; -- whose event intervals_event_id is
ALTER TABLE intervals_deleted_events ADD COLUMN athlete_id TEXT;   -- whose event it is
UPDATE planned_workouts SET intervals_athlete_id = (SELECT athlete_id FROM intervals_account)
  WHERE intervals_event_id IS NOT NULL;
UPDATE intervals_deleted_events SET athlete_id = (SELECT athlete_id FROM intervals_account);

CREATE TABLE sync_state (                             -- this device, for syncing
  id INTEGER PRIMARY KEY CHECK (id = 1),
  site_id TEXT NOT NULL,                               -- random, made once: whose changes are whose
  db_version INTEGER NOT NULL,                         -- counts the local changes
  hlc INTEGER NOT NULL DEFAULT 0,                      -- hybrid logical clock: unix ms * 65536 + a counter, never behind a version seen
  applying INTEGER NOT NULL DEFAULT 0 CHECK (applying IN (0, 1)) -- 1 while a merge writes a peer's: the triggers record nothing
);
INSERT INTO sync_state (id, site_id, db_version) VALUES (1, lower(hex(randomblob(16))), 0);

CREATE TABLE sync_clock (                             -- the synced data, field by field, as every device merges it
  entity TEXT NOT NULL,                                -- which table: profile, workout, workout_tag, plan, ride, intervals_athlete, device, deleted_event
  row_key TEXT NOT NULL,                               -- the row, as every device knows it (never a local id)
  field TEXT NOT NULL,                                 -- a group of columns, '' for whether the row exists
  value TEXT,                                          -- the group's values as a JSON array; NULL for ''
  version INTEGER NOT NULL,                            -- the field's: the clock (hlc) when written, the latest wins; '': causal length, odd while the row exists
  site_id TEXT NOT NULL,                               -- the device that wrote this version; the greater wins a tie
  db_version INTEGER NOT NULL,                         -- the local change it came with, 0 if from a peer
  PRIMARY KEY (entity, row_key, field)
) WITHOUT ROWID;
CREATE INDEX sync_clock_by_db_version ON sync_clock(db_version) WHERE db_version > 0;

CREATE TABLE sync_account (                           -- where the devices meet: the rider's own cloud storage
  id INTEGER PRIMARY KEY CHECK (id = 1),
  provider TEXT NOT NULL CHECK (provider IN ('google_drive','folder')),
  account_name TEXT,                                   -- whose, as the provider says
  folder TEXT,                                         -- the folder, for 'folder'
  connected_at INTEGER NOT NULL,                       -- unix ms
  last_sync_at INTEGER,                                -- unix ms
  exported_version INTEGER NOT NULL DEFAULT 0,         -- the local changes up to this db_version are uploaded
  next_seq INTEGER NOT NULL DEFAULT 1,                 -- this device's next file
  snapshot_seq INTEGER,                                -- its last snapshot: everything up to this file
  snapshot_at INTEGER                                  -- unix ms
);

CREATE TABLE sync_profile_before (                    -- this device's profile when it connected, until the rider chose which to keep
  id INTEGER PRIMARY KEY CHECK (id = 1),
  name TEXT NOT NULL,
  weight_g INTEGER,
  ftp_w INTEGER,
  date_format TEXT NOT NULL,
  weight_unit TEXT NOT NULL
);

CREATE TABLE sync_devices (                           -- the devices that sync, named; synced, and a removed one's files are ignored
  site_id TEXT PRIMARY KEY,
  name TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE sync_peers (                             -- the other devices, and how far their files are merged
  site_id TEXT PRIMARY KEY,
  applied_seq INTEGER NOT NULL,
  seen_at INTEGER NOT NULL                             -- unix ms, when a new file of theirs was merged
) WITHOUT ROWID;
";

pub(crate) fn user_version(connection: &Connection) -> Result<u32, StoreError> {
    Ok(connection.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

/** Released (v0.1.0): never edited. A change is a migration to the next version. */
const SCHEMA: &str = "
CREATE TABLE user_profile (
  id INTEGER PRIMARY KEY CHECK (id = 1),               -- one rider for now
  name TEXT NOT NULL,
  weight_g INTEGER CHECK (weight_g IS NULL OR weight_g > 0),
  ftp_w INTEGER CHECK (ftp_w IS NULL OR ftp_w > 0),
  date_format TEXT NOT NULL CHECK (date_format IN ('system','day_month_year_dots','day_month_year_slashes','month_day_year','year_month_day')),
  weight_unit TEXT NOT NULL CHECK (weight_unit IN ('kg','lb')),  -- how it is shown: weight_g is always grams
  updated_at INTEGER NOT NULL                          -- unix ms
);

CREATE TABLE workouts (                                -- available workouts
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,                                  -- can be renamed
  source_hash TEXT UNIQUE,                             -- SHA-256 of the imported file: importing it again does nothing
  created_key TEXT UNIQUE,                             -- or, made or changed in the editor, a UUID made before the write: a retry can't duplicate
  format_version INTEGER NOT NULL,
  blocks TEXT NOT NULL,                                -- versioned JSON: Vec<Block>, changed by the editor
  duration_ms INTEGER NOT NULL CHECK (duration_ms >= 0), -- the blocks' total: the list never decodes JSON
  imported_at INTEGER NOT NULL,                        -- unix ms, when it came into the library
  category TEXT CHECK (category IN ('recovery','endurance','tempo','sweet_spot','threshold','vo2_max','anaerobic','sprint')), -- NULL: none set
  plan_only INTEGER NOT NULL DEFAULT 0 CHECK (plan_only IN (0, 1)), -- 1: came with a plan from intervals.icu, not in the library
  CHECK ((source_hash IS NULL) <> (created_key IS NULL))
);

CREATE TABLE workout_tags (                            -- the rider's own labels on a workout
  workout_id INTEGER NOT NULL REFERENCES workouts(id) ON DELETE CASCADE,
  tag TEXT NOT NULL COLLATE NOCASE,
  PRIMARY KEY (workout_id, tag)
) WITHOUT ROWID;

CREATE TABLE planned_workouts (                        -- when the rider means to ride which workout
  id INTEGER PRIMARY KEY,
  plan_key TEXT NOT NULL UNIQUE,                       -- UUID made before the insert: a retried insert can't duplicate
  planned_for INTEGER NOT NULL,                        -- unix ms
  workout_id INTEGER REFERENCES workouts(id) ON DELETE SET NULL,
  note TEXT,
  created_at INTEGER NOT NULL,                         -- unix ms
  intervals_event_id INTEGER UNIQUE,                   -- the planned workout on intervals.icu it is kept in step with
  synced_planned_for INTEGER,                          -- when they last agreed: planned_for,
  synced_content TEXT,                                 -- the fingerprint of the workout's name and .zwo
  synced_updated TEXT                                  -- and the event's `updated`, as intervals.icu wrote it
);
CREATE INDEX planned_workouts_by_time ON planned_workouts(planned_for);

CREATE TABLE completed_workouts (
  id INTEGER PRIMARY KEY,
  recording_id TEXT NOT NULL UNIQUE,                   -- UUID from the recorder: a retried begin can't duplicate
  run_id TEXT NOT NULL,                                -- which app run recorded it, for recovery
  workout_id INTEGER REFERENCES workouts(id) ON DELETE SET NULL, -- its name is the workout's
  planned_workout_id INTEGER REFERENCES planned_workouts(id) ON DELETE SET NULL,
  started_at INTEGER NOT NULL,
  ended_at INTEGER,
  status TEXT NOT NULL CHECK (status IN ('recording','finished','stopped','recovered')),
  elapsed_ms INTEGER, paused_ms INTEGER,               -- summary columns: the list never decodes JSON
  format_version INTEGER,
  data TEXT,                                           -- versioned JSON: WorkoutRecord, NULL while recording
  perceived_effort TEXT CHECK (perceived_effort IN ('easy','moderate','hard','very_hard')), -- the rider's, after the ride
  CHECK ((status = 'recording') = (data IS NULL))
);
CREATE INDEX completed_workouts_by_plan ON completed_workouts(planned_workout_id);

CREATE TABLE recording_journal (                       -- append-only while a workout records
  completed_workout_id INTEGER NOT NULL REFERENCES completed_workouts(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  format_version INTEGER NOT NULL,
  event TEXT NOT NULL,                                 -- versioned JSON: RecordingEvent
  PRIMARY KEY (completed_workout_id, seq)
) WITHOUT ROWID;

CREATE TABLE intervals_account (                      -- the intervals.icu account; its token is in the OS keychain
  id INTEGER PRIMARY KEY CHECK (id = 1),
  athlete_id TEXT NOT NULL,                            -- whose the plans' links are, kept while disconnected
  athlete_name TEXT,
  connected INTEGER NOT NULL CHECK (connected IN (0, 1)),
  connected_at INTEGER NOT NULL,                       -- unix ms: rides started since are uploaded
  last_sync_at INTEGER                                 -- unix ms
);

CREATE TABLE intervals_deleted_events (                -- plans deleted in Fiets whose events are still on intervals.icu
  event_id INTEGER PRIMARY KEY
);

CREATE TABLE intervals_uploads (                       -- completed workouts for intervals.icu's activities
  completed_workout_id INTEGER PRIMARY KEY REFERENCES completed_workouts(id) ON DELETE CASCADE,
  status TEXT NOT NULL CHECK (status IN ('pending','uploaded','failed')),
  activity_id TEXT,                                    -- once uploaded, if intervals.icu said
  attempts INTEGER NOT NULL DEFAULT 0,
  next_attempt_at INTEGER NOT NULL,                    -- unix ms, while pending
  error TEXT,                                          -- the last attempt's
  updated_at INTEGER NOT NULL,                         -- unix ms
  effort_sent TEXT                                     -- the perceived_effort last sent as the activity's RPE
);

CREATE TABLE last_devices (                            -- reconnected when the app starts
  role TEXT PRIMARY KEY CHECK (role IN ('trainer','heart_rate_monitor')),
  device_id TEXT NOT NULL,                             -- the platform's peripheral id
  connected_at INTEGER NOT NULL                        -- unix ms
);
";

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn creates_a_new_database_at_the_schema_version() {
        let (_dir, _path, mut connection) = new_database();

        create_if_new(&mut connection).unwrap();

        assert_eq!(user_version(&connection).unwrap(), SCHEMA_VERSION);
        let application_id: i32 = connection
            .pragma_query_value(None, "application_id", |row| row.get(0))
            .unwrap();
        assert_eq!(application_id, APPLICATION_ID);
        assert_eq!(
            tables(&connection),
            [
                "completed_workouts",
                "intervals_account",
                "intervals_deleted_events",
                "intervals_uploads",
                "last_devices",
                "planned_workouts",
                "recording_journal",
                "sync_account",
                "sync_clock",
                "sync_devices",
                "sync_peers",
                "sync_profile_before",
                "sync_state",
                "user_profile",
                "workout_tags",
                "workouts"
            ]
        );
    }

    #[test]
    fn creating_again_changes_nothing() {
        let (_dir, _path, mut connection) = new_database();
        create_if_new(&mut connection).unwrap();
        insert_profile(&connection);

        create_if_new(&mut connection).unwrap();

        assert_eq!(user_version(&connection).unwrap(), SCHEMA_VERSION);
        let profiles: i64 = connection
            .query_row("SELECT count(*) FROM user_profile", [], |row| row.get(0))
            .unwrap();
        assert_eq!(profiles, 1);
    }

    #[test]
    fn a_newer_schema_is_refused() {
        let (_dir, _path, mut connection) = new_database();
        create_if_new(&mut connection).unwrap();
        connection
            .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();

        let error = check_version(&connection).unwrap_err();

        assert!(
            matches!(
                error,
                StoreError::NewerSchema {
                    found,
                    supported: SCHEMA_VERSION
                } if found == SCHEMA_VERSION + 1
            ),
            "{error}"
        );
    }

    #[test]
    fn a_new_database_and_a_fiets_database_are_ours() {
        let (_dir, path, mut connection) = new_database();
        check_ownership(&connection, &path).unwrap();
        check_version(&connection).unwrap();

        create_if_new(&mut connection).unwrap();

        check_ownership(&connection, &path).unwrap();
        check_version(&connection).unwrap();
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
        let connection = created();
        insert_profile(&connection);

        let second = connection.execute(
            "INSERT INTO user_profile (id, name, date_format, weight_unit, updated_at)
             VALUES (2, 'Other', 'system', 'kg', 0)",
            [],
        );

        assert_eq!(
            constraint_code(second),
            Some(rusqlite::ErrorCode::ConstraintViolation)
        );
    }

    #[test]
    fn a_date_format_and_a_weight_unit_are_known_ones() {
        let connection = created();
        let insert = |date_format: &str, weight_unit: &str| {
            connection.execute(
                "INSERT INTO user_profile (id, name, date_format, weight_unit, updated_at)
                 VALUES (1, 'Lyn', ?1, ?2, 0)",
                [date_format, weight_unit],
            )
        };

        assert!(constraint_code(insert("dd-mm", "kg")).is_some());
        assert!(constraint_code(insert("system", "stone")).is_some());
        insert("year_month_day", "lb").unwrap();
    }

    #[test]
    fn a_last_device_is_a_trainer_or_a_heart_rate_monitor_once_each() {
        let connection = created();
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
    fn a_workout_is_either_imported_or_made_in_the_editor() {
        let connection = created();
        let insert = |source_hash: Option<&str>, created_key: Option<&str>| {
            connection.execute(
                "INSERT INTO workouts
                   (name, source_hash, created_key, format_version, blocks, duration_ms, imported_at)
                 VALUES ('W', ?1, ?2, 1, '[]', 0, 0)",
                rusqlite::params![source_hash, created_key],
            )
        };

        insert(Some("hash"), None).unwrap();
        insert(None, Some("key")).unwrap();
        assert!(constraint_code(insert(None, None)).is_some());
        assert!(constraint_code(insert(Some("other"), Some("other"))).is_some());
        assert!(
            constraint_code(insert(None, Some("key"))).is_some(),
            "the key is unique"
        );
    }

    #[test]
    fn a_workouts_category_is_a_known_one_or_none() {
        let connection = created();
        let insert = |key: &str, category: Option<&str>| {
            connection.execute(
                "INSERT INTO workouts
                   (name, created_key, format_version, blocks, duration_ms, imported_at, category)
                 VALUES ('W', ?1, 1, '[]', 0, 0, ?2)",
                rusqlite::params![key, category],
            )
        };

        insert("a", None).unwrap();
        insert("b", Some("sweet_spot")).unwrap();
        assert!(constraint_code(insert("c", Some("easy"))).is_some());
    }

    #[test]
    fn deleting_a_workout_deletes_its_tags() {
        let connection = created();
        connection
            .execute_batch(
                "INSERT INTO workouts
                   (id, name, source_hash, format_version, blocks, duration_ms, imported_at)
                 VALUES (1, 'Sweet spot', 'hash', 1, '[]', 0, 0);
                 INSERT INTO workout_tags VALUES (1, 'indoor'), (1, 'base');
                 DELETE FROM workouts WHERE id = 1;",
            )
            .unwrap();

        assert_eq!(count(&connection, "workout_tags"), 0);
    }

    #[test]
    fn a_completed_workout_has_data_exactly_when_it_is_no_longer_recording() {
        let connection = created();
        let insert = |status: &str, data: Option<&str>| {
            connection.execute(
                "INSERT INTO completed_workouts (recording_id, run_id, started_at, status, data)
                 VALUES (?1, 'run', 0, ?2, ?3)",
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
        let connection = created();
        connection
            .execute_batch(
                "INSERT INTO completed_workouts (id, recording_id, run_id, started_at, status)
                 VALUES (1, 'r1', 'run', 0, 'recording');
                 INSERT INTO recording_journal VALUES (1, 0, 1, '{}'), (1, 1, 1, '{}');
                 DELETE FROM completed_workouts WHERE id = 1;",
            )
            .unwrap();

        assert_eq!(count(&connection, "recording_journal"), 0);
    }

    #[test]
    fn deleting_a_workout_unlinks_its_plans_and_completed_workouts() {
        let connection = created();
        connection
            .execute_batch(
                "INSERT INTO workouts
                   (id, name, source_hash, format_version, blocks, duration_ms, imported_at)
                 VALUES (1, 'Sweet spot', 'hash', 1, '[]', 0, 0);
                 INSERT INTO planned_workouts (id, plan_key, planned_for, workout_id, created_at)
                 VALUES (1, 'p1', 0, 1, 0);
                 INSERT INTO completed_workouts
                   (recording_id, run_id, workout_id, planned_workout_id, started_at, status)
                 VALUES ('r1', 'run', 1, 1, 0, 'recording');
                 DELETE FROM workouts WHERE id = 1;",
            )
            .unwrap();

        let links: (Option<i64>, Option<i64>, i64) = connection
            .query_row(
                "SELECT (SELECT workout_id FROM planned_workouts),
                   workout_id, planned_workout_id FROM completed_workouts",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(links, (None, None, 1), "both kept, the plan still linked");
    }

    #[test]
    fn deleting_a_plan_keeps_its_completed_workouts() {
        let connection = created();
        connection
            .execute_batch(
                "INSERT INTO planned_workouts (id, plan_key, planned_for, created_at)
                 VALUES (1, 'p1', 0, 0);
                 INSERT INTO completed_workouts
                   (recording_id, run_id, planned_workout_id, started_at, status)
                 VALUES ('r1', 'run', 1, 0, 'recording');
                 DELETE FROM planned_workouts WHERE id = 1;",
            )
            .unwrap();

        let plan: Option<i64> = connection
            .query_row(
                "SELECT planned_workout_id FROM completed_workouts",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(plan, None);
        assert_eq!(count(&connection, "completed_workouts"), 1);
    }

    fn new_database() -> (TempDir, PathBuf, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fiets.db");
        let connection = Connection::open(&path).unwrap();
        (dir, path, connection)
    }

    /** An in-memory database with the schema, foreign keys on as the app runs it */
    fn created() -> Connection {
        let mut connection = Connection::open_in_memory().unwrap();
        connection
            .pragma_update(None, "foreign_keys", true)
            .unwrap();
        create_if_new(&mut connection).unwrap();
        connection
    }

    fn insert_profile(connection: &Connection) {
        connection
            .execute(
                "INSERT INTO user_profile (id, name, date_format, weight_unit, updated_at)
                 VALUES (1, 'Lyn', 'system', 'kg', 0)",
                [],
            )
            .unwrap();
    }

    fn count(connection: &Connection, table: &str) -> i64 {
        connection
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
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
