use std::path::PathBuf;
use std::sync::Arc;

use fiets_workout::validation::WorkoutValidationError;
use rusqlite::ErrorCode;
use thiserror::Error;

/**
 * Where the store reports what no caller sees: a damaged file it set aside while opening
 * (`StoreError::SetAside`). The app sends it on as APP_ERROR.
 */
pub type ErrorSink = Arc<dyn Fn(StoreError) + Send + Sync>;

/**
 * Every failure of the store. `is_transient` decides whether `Database::run` tries again.
 */
#[derive(Debug, Error)]
pub enum StoreError {
    /** Opening the file failed. The next call tries again. */
    #[error("The database is unavailable. {0}")]
    Unavailable(Box<StoreError>),
    /** The app has no folder to keep the database in. */
    #[error("There is no folder to keep it in: {0}")]
    NoLocation(String),
    /** A SQLite file that another program wrote. It is never changed. */
    #[error("{} is not a Fiets database (application id {application_id:#x}). It was left as it is.", path.display())]
    ForeignFile { path: PathBuf, application_id: i32 },
    /** A database with a schema a newer Fiets made. It is never changed. */
    #[error("The database was written by a newer version of Fiets (schema {found}, this version knows up to {supported}). It was left as it is.")]
    NewerSchema { found: u32, supported: u32 },
    /** `PRAGMA quick_check` found problems. */
    #[error("The database file is damaged: {0}")]
    Corrupt(String),
    /** A damaged file was renamed, and a new database created in its place. */
    #[error("The database file was damaged. It was kept as {} and a new database was created.", .0.display())]
    SetAside(PathBuf),
    #[error("Database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("File error: {0}")]
    Io(#[from] std::io::Error),
    /** A job panicked. Its transaction was rolled back. */
    #[error("A database job failed unexpectedly: {0}")]
    Panicked(String),
    /**
     * The worker didn't answer an interactive call in time, most likely busy with a slow job.
     * The call may still go through.
     */
    #[error("The database didn't answer within {0:?}. It may still finish the change; try again.")]
    Timeout(std::time::Duration),
    /** The worker thread stopped before it answered. The next call starts a new one. */
    #[error("The database worker stopped.")]
    WorkerGone,
    /** Stored data that can't be written or read back. The row is left as it is. */
    #[error(transparent)]
    Codec(#[from] CodecError),
    #[error("The workout isn't in the library (any more).")]
    WorkoutNotFound(i64),
    #[error("A workout needs a name.")]
    EmptyName,
    /** A duration change for a workout that isn't (any more) the built-in one it came from */
    #[error("This workout was changed since it was made from a built-in one, so its duration can't be changed any more.")]
    NotFromRecipe(i64),
    /** Blocks the editor sent that can't be ridden as meant. The message says which. */
    #[error(transparent)]
    InvalidWorkout(#[from] WorkoutValidationError),
    /** Tags the editor sent that can't be kept. The message says why. */
    #[error("{0}")]
    InvalidTags(&'static str),
    /** A profile value the schema doesn't allow. The message says which. */
    #[error("{0}")]
    InvalidProfile(&'static str),
    /** The journal has no recording with this id: `begin` never got through. */
    #[error("The workout recording {0} isn't in the database.")]
    RecordingNotFound(String),
    #[error("The completed workout isn't in the history (any more).")]
    CompletedWorkoutNotFound(i64),
    /** Another device's ride, synced without its record: its series are on that device */
    #[error("This ride was recorded on another device: its chart and numbers are there.")]
    RecordedElsewhere(i64),
    #[error("The planned workout isn't in the plan (any more).")]
    PlannedWorkoutNotFound(i64),
    /** A plan whose library workout was deleted, so there is nothing to ride */
    #[error("The planned workout was deleted from the library.")]
    PlannedWorkoutDeleted(i64),
    /** A recording's journal that doesn't start with `Started`, so it can't be rebuilt */
    #[error("The journal of recording {0} has no start, so it can't be recovered.")]
    JournalWithoutStart(i64),
    /** Asked for the intervals.icu account while Fiets has none */
    #[error("Fiets isn't connected to intervals.icu.")]
    IntervalsNotConnected,
    /** Asked for the sync storage while Fiets syncs through none */
    #[error("Fiets doesn't sync with other devices.")]
    SyncNotConnected,
}

/**
 * Turning a model into its stored JSON or back (`codec/`).
 */
#[derive(Debug, Error)]
pub enum CodecError {
    /** Written by a newer Fiets, most likely. */
    #[error("The data is stored in format version {0}, which this version of Fiets can't read.")]
    UnknownVersion(u32),
    #[error("The stored data can't be read or written: {0}")]
    Json(#[from] serde_json::Error),
    /** JSON has no NaN or infinity: serde_json would write null, which can't be read back. */
    #[error("The {0} is not a finite number, so it can't be stored.")]
    NotFinite(&'static str),
    /** Valid JSON that doesn't hold together, such as a series with more times than values */
    #[error("The stored {0} doesn't hold together.")]
    Inconsistent(&'static str),
}

impl StoreError {
    /**
     * Whether the same call may succeed when it is repeated: a busy or locked database, I/O
     * errors, a full disk, a file that can't be opened right now, a worker that panicked or
     * stopped. Constraint violations, a damaged or foreign file and a newer schema stay as
     * they are, so they aren't retried.
     */
    pub fn is_transient(&self) -> bool {
        match self {
            StoreError::Unavailable(cause) => cause.is_transient(),
            StoreError::Sqlite(error) => is_transient_sqlite(error),
            StoreError::Io(_)
            | StoreError::Panicked(_)
            | StoreError::Timeout(_)
            | StoreError::WorkerGone => true,
            StoreError::NoLocation(_)
            | StoreError::ForeignFile { .. }
            | StoreError::NewerSchema { .. }
            | StoreError::Corrupt(_)
            | StoreError::SetAside(_)
            | StoreError::Codec(_)
            | StoreError::WorkoutNotFound(_)
            | StoreError::EmptyName
            | StoreError::NotFromRecipe(_)
            | StoreError::InvalidWorkout(_)
            | StoreError::InvalidTags(_)
            | StoreError::InvalidProfile(_)
            | StoreError::RecordingNotFound(_)
            | StoreError::CompletedWorkoutNotFound(_)
            | StoreError::RecordedElsewhere(_)
            | StoreError::PlannedWorkoutNotFound(_)
            | StoreError::PlannedWorkoutDeleted(_)
            | StoreError::JournalWithoutStart(_)
            | StoreError::IntervalsNotConnected
            | StoreError::SyncNotConnected => false,
        }
    }

    /**
     * Whether the file itself is damaged (or isn't a database at all), so opening sets it
     * aside.
     */
    pub(crate) fn is_corrupt(&self) -> bool {
        match self {
            StoreError::Corrupt(_) => true,
            StoreError::Sqlite(error) => matches!(
                error.sqlite_error_code(),
                Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
            ),
            _ => false,
        }
    }
}

fn is_transient_sqlite(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(
            ErrorCode::DatabaseBusy
                | ErrorCode::DatabaseLocked
                | ErrorCode::SystemIoFailure
                | ErrorCode::DiskFull
                | ErrorCode::CannotOpen
        )
    )
}

#[cfg(test)]
mod tests {
    use rusqlite::ffi;

    use super::*;

    #[test]
    fn busy_locked_io_full_and_cant_open_are_transient() {
        for code in [
            ffi::SQLITE_BUSY,
            ffi::SQLITE_LOCKED,
            ffi::SQLITE_IOERR,
            ffi::SQLITE_FULL,
            ffi::SQLITE_CANTOPEN,
        ] {
            let error = StoreError::Sqlite(sqlite_error(code));

            assert!(error.is_transient(), "{error}");
            assert!(StoreError::Unavailable(Box::new(error)).is_transient());
        }
    }

    #[test]
    fn constraints_and_damage_are_not_transient() {
        for code in [
            ffi::SQLITE_CONSTRAINT,
            ffi::SQLITE_CORRUPT,
            ffi::SQLITE_NOTADB,
        ] {
            assert!(!StoreError::Sqlite(sqlite_error(code)).is_transient());
        }
        assert!(!StoreError::NewerSchema {
            found: 2,
            supported: 1
        }
        .is_transient());
        assert!(
            !StoreError::Unavailable(Box::new(StoreError::NoLocation("none".into())))
                .is_transient()
        );
    }

    #[test]
    fn a_panicked_slow_or_stopped_worker_is_transient() {
        assert!(StoreError::Panicked("boom".into()).is_transient());
        assert!(StoreError::Timeout(std::time::Duration::from_secs(3)).is_transient());
        assert!(StoreError::WorkerGone.is_transient());
    }

    #[test]
    fn corrupt_and_not_a_database_are_corrupt() {
        assert!(StoreError::Sqlite(sqlite_error(ffi::SQLITE_CORRUPT)).is_corrupt());
        assert!(StoreError::Sqlite(sqlite_error(ffi::SQLITE_NOTADB)).is_corrupt());
        assert!(StoreError::Corrupt("page 2".into()).is_corrupt());
        assert!(!StoreError::Sqlite(sqlite_error(ffi::SQLITE_BUSY)).is_corrupt());
    }

    fn sqlite_error(code: i32) -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(ffi::Error::new(code), None)
    }
}
