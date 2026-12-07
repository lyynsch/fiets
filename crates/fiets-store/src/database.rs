use std::any::Any;
use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, Transaction, TransactionBehavior};
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};

use crate::error::{ErrorSink, StoreError};
use crate::retry::RetryPolicy;
use crate::schema;

const LOGGER_TARGET: &str = "Database";
const THREAD_NAME: &str = "fiets-db";
/** How long SQLite waits for a lock another connection holds before it reports busy */
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/** `synchronous = FULL`: a commit is on disk, also after a power cut */
const SYNCHRONOUS_FULL: i32 = 2;
/** How many problems `PRAGMA quick_check` lists at most */
const QUICK_CHECK_LIMIT: u32 = 5;

/**
 * The one place that touches the database file. A worker thread (`fiets-db`) owns the only
 * `Connection`, and every read and write is a job sent to it. Each job is one transaction,
 * repeated on a transient error by its `RetryPolicy`.
 *
 * The file is opened by the first job, not by `open`, so opening never blocks the caller.
 * Opening checks that the file is Fiets's and undamaged, applies the connection settings and
 * creates the tables in a new one. Until that succeeds, every job fails with `StoreError::Unavailable` and the
 * next one tries again. A job that panics is rolled back, and the next job reopens the file.
 * If the thread itself dies, the next job starts a new one.
 */
#[derive(Clone)]
pub(crate) struct Database {
    shared: Arc<Shared>,
}

struct Shared {
    location: Location,
    worker: Mutex<Option<mpsc::Sender<Job>>>,
}

enum Location {
    File(FileLocation),
    /** No file to open: every job fails with this reason */
    Missing(String),
}

#[derive(Clone)]
struct FileLocation {
    path: PathBuf,
    errors: ErrorSink,
}

type Job = Box<dyn FnOnce(&mut Worker) + Send>;

/**
 * Lives on the worker thread and owns the connection.
 */
struct Worker {
    location: FileLocation,
    connection: Option<Connection>,
}

impl Database {
    /**
     * A database at `path`, opened by the first job. Damaged files that opening sets aside are
     * reported to `errors`, since no caller hears of them.
     */
    pub(crate) fn open(path: PathBuf, errors: ErrorSink) -> Database {
        Database::new(Location::File(FileLocation { path, errors }))
    }

    /** A database that can't be opened, because there is no place for it. */
    pub(crate) fn missing(reason: String) -> Database {
        Database::new(Location::Missing(reason))
    }

    /** The file, None for a database that can't be opened */
    pub(crate) fn path(&self) -> Option<&Path> {
        match &self.shared.location {
            Location::File(file) => Some(&file.path),
            Location::Missing(_) => None,
        }
    }

    fn new(location: Location) -> Database {
        Database {
            shared: Arc::new(Shared {
                location,
                worker: Mutex::new(None),
            }),
        }
    }

    /**
     * Runs `op` in a read transaction (`BEGIN DEFERRED`).
     */
    pub(crate) async fn read<T, F>(&self, policy: RetryPolicy, op: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: Fn(&Transaction<'_>) -> Result<T, StoreError> + Send + Sync + 'static,
    {
        self.run(policy, TransactionBehavior::Deferred, op).await
    }

    /**
     * Runs `op` in a write transaction (`BEGIN IMMEDIATE`, so it holds the write lock from the
     * start and can't fail half-way for a lock). `op` may run more than once, so repeating it
     * must not duplicate anything: a commit that failed with an I/O error may have gone
     * through.
     */
    pub(crate) async fn write<T, F>(&self, policy: RetryPolicy, op: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: Fn(&Transaction<'_>) -> Result<T, StoreError> + Send + Sync + 'static,
    {
        self.run(policy, TransactionBehavior::Immediate, op).await
    }

    /**
     * Sends `op` to the worker until it succeeds, fails with an error that isn't transient, or
     * the policy gives up. Waits with tokio's clock in between. An attempt that misses the
     * policy's deadline isn't repeated: the worker is busy, and another job would only queue
     * behind the first.
     */
    async fn run<T, F>(
        &self,
        policy: RetryPolicy,
        behavior: TransactionBehavior,
        op: F,
    ) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: Fn(&Transaction<'_>) -> Result<T, StoreError> + Send + Sync + 'static,
    {
        let op = Arc::new(op);
        let mut attempt = 1;
        loop {
            match self.attempt(policy, behavior, &op).await {
                Err(error @ StoreError::Timeout(_)) => {
                    log::warn!(target: LOGGER_TARGET, "{error}");
                    return Err(error);
                }
                Err(error) if error.is_transient() => {
                    let Some(delay) = policy.delay_after(attempt) else {
                        return Err(error);
                    };
                    log::warn!(target: LOGGER_TARGET, "{error} Trying again in {delay:?}.");
                    sleep(delay).await;
                    attempt += 1;
                }
                result => return result,
            }
        }
    }

    async fn attempt<T, F>(
        &self,
        policy: RetryPolicy,
        behavior: TransactionBehavior,
        op: &Arc<F>,
    ) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: Fn(&Transaction<'_>) -> Result<T, StoreError> + Send + Sync + 'static,
    {
        let (reply, answer) = oneshot::channel();
        let op = Arc::clone(op);
        self.send(Box::new(move |worker| {
            // The caller may have stopped waiting. The transaction is done either way.
            let _ = reply.send(worker.run(behavior, &*op));
        }))?;
        let answer = match policy.attempt_deadline() {
            Some(deadline) => timeout(deadline, answer)
                .await
                .map_err(|_| StoreError::Timeout(deadline))?,
            None => answer.await,
        };
        answer.map_err(|_| StoreError::WorkerGone)?
    }

    /**
     * Hands the job to the worker thread, starting one if there is none or it died.
     */
    fn send(&self, job: Job) -> Result<(), StoreError> {
        let location = match &self.shared.location {
            Location::File(location) => location,
            Location::Missing(reason) => {
                let cause = StoreError::NoLocation(reason.clone());
                return Err(StoreError::Unavailable(Box::new(cause)));
            }
        };
        let mut worker = self
            .shared
            .worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let job = match worker.as_ref() {
            Some(sender) => match sender.send(job) {
                Ok(()) => return Ok(()),
                Err(mpsc::SendError(job)) => {
                    log::warn!(target: LOGGER_TARGET, "The database worker stopped, starting a new one");
                    job
                }
            },
            None => job,
        };
        let sender = spawn_worker(location.clone())?;
        sender.send(job).map_err(|_| StoreError::WorkerGone)?;
        *worker = Some(sender);
        Ok(())
    }
}

fn spawn_worker(location: FileLocation) -> Result<mpsc::Sender<Job>, StoreError> {
    let (sender, jobs) = mpsc::channel::<Job>();
    let mut worker = Worker {
        location,
        connection: None,
    };
    thread::Builder::new()
        .name(THREAD_NAME.into())
        .spawn(move || {
            // Ends when every `Database` clone is gone, which closes the connection.
            while let Ok(job) = jobs.recv() {
                job(&mut worker);
            }
        })?;
    Ok(sender)
}

impl Worker {
    /**
     * Runs one job in its own transaction, opening the file first if needed. A panic rolls the
     * transaction back and drops the connection, so the next job starts from a fresh one. A
     * job that finds the file damaged sets it aside, as opening does, so the next job starts a
     * new database instead of failing the same way until the app restarts.
     */
    fn run<T>(
        &mut self,
        behavior: TransactionBehavior,
        op: &dyn Fn(&Transaction<'_>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let transaction = self.connection()?.transaction_with_behavior(behavior)?;
            let value = op(&transaction)?;
            transaction.commit()?;
            Ok(value)
        }));
        let result = outcome.unwrap_or_else(|panic| {
            self.connection = None;
            let message = panic_message(&*panic);
            log::error!(target: LOGGER_TARGET, "A database job panicked: {message}");
            Err(StoreError::Panicked(message))
        });
        if let Err(error) = &result {
            if error.is_corrupt() {
                self.set_aside_damaged(error);
            }
        }
        result
    }

    /**
     * Closes the connection and sets the damaged file aside (renamed, never deleted), reporting
     * it like opening does. The next job opens a new database in its place.
     */
    fn set_aside_damaged(&mut self, error: &StoreError) {
        let path = &self.location.path;
        log::error!(target: LOGGER_TARGET, "{} turned out damaged: {error}", path.display());
        // Closed first, so its write-ahead log is gone or goes along with the file.
        self.connection = None;
        match set_aside(path) {
            Ok(kept) => (self.location.errors)(StoreError::SetAside(kept)),
            Err(e) => {
                log::error!(target: LOGGER_TARGET, "Could not set the damaged database aside: {e}")
            }
        }
    }

    fn connection(&mut self) -> Result<&mut Connection, StoreError> {
        let connection = match self.connection.take() {
            Some(connection) => connection,
            None => open(&self.location).map_err(|error| {
                log::warn!(target: LOGGER_TARGET, "Could not open the database: {error}");
                StoreError::Unavailable(Box::new(error))
            })?,
        };
        Ok(self.connection.insert(connection))
    }
}

/**
 * Opens the database, setting a damaged file aside (renamed, never deleted) for a new one.
 */
fn open(location: &FileLocation) -> Result<Connection, StoreError> {
    let FileLocation { path, errors } = location;
    match open_checked(path) {
        Err(error) if error.is_corrupt() => {
            log::error!(target: LOGGER_TARGET, "{} is damaged: {error}", path.display());
            let kept = set_aside(path)?;
            errors(StoreError::SetAside(kept));
            open_checked(path)
        }
        result => result,
    }
}

/**
 * Opens the file and checks it before changing anything: a foreign file or one from a newer
 * Fiets is left exactly as it is. Then applies the settings and creates the tables if the file
 * is new.
 */
fn open_checked(path: &Path) -> Result<Connection, StoreError> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut connection = Connection::open(path)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    schema::check_ownership(&connection, path)?;
    schema::check_version(&connection)?;
    quick_check(&connection)?;

    let journal_mode: String =
        connection.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
    if !journal_mode.eq_ignore_ascii_case("wal") {
        log::warn!(target: LOGGER_TARGET, "The database runs in {journal_mode} mode, not WAL");
    }
    connection.pragma_update(None, "synchronous", SYNCHRONOUS_FULL)?;
    // Off while creating or migrating: rebuilding a table must not cascade into its children.
    // Each migration checks the keys before it commits.
    connection.pragma_update(None, "foreign_keys", false)?;
    schema::create_if_new(&mut connection)?;
    schema::migrate_if_older(&mut connection, path)?;
    connection.pragma_update(None, "foreign_keys", true)?;
    log::info!(target: LOGGER_TARGET, "Opened the database at {}", path.display());
    Ok(connection)
}

fn quick_check(connection: &Connection) -> Result<(), StoreError> {
    let mut statement = connection.prepare(&format!("PRAGMA quick_check({QUICK_CHECK_LIMIT})"))?;
    let problems = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if problems == ["ok"] {
        return Ok(());
    }
    Err(StoreError::Corrupt(problems.join("; ")))
}

/**
 * Renames a damaged file to `<file>.corrupt-<unix ms>`, with its `-wal` and `-shm` files, so a
 * new database can take its place. Those go first: a new database must never pick up the old
 * one's write-ahead log.
 */
fn set_aside(path: &Path) -> Result<PathBuf, StoreError> {
    let stamp = unix_ms_now();
    let mut kept = sibling(path, &format!(".corrupt-{stamp}"));
    let mut copy = 1;
    while kept.exists() {
        kept = sibling(path, &format!(".corrupt-{stamp}-{copy}"));
        copy += 1;
    }
    for suffix in ["-wal", "-shm"] {
        let companion = sibling(path, suffix);
        if companion.exists() {
            fs::rename(&companion, sibling(&kept, suffix))?;
        }
    }
    fs::rename(path, &kept)?;
    log::warn!(target: LOGGER_TARGET, "Kept the damaged database as {}", kept.display());
    Ok(kept)
}

/**
 * Now, in ms since the Unix epoch: how the database stores points in time.
 */
pub(crate) fn unix_ms_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/**
 * `path` with `suffix` appended to its file name: `fiets.db` becomes `fiets.db<suffix>`.
 */
pub(crate) fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

fn panic_message(panic: &(dyn Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|message| (*message).to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_string())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use rusqlite::ffi;
    use tempfile::TempDir;

    use super::*;

    // Real time throughout: the worker is a thread, and paused tokio time would jump ahead
    // while a test waits for it.

    #[tokio::test]
    async fn the_first_job_creates_the_database() {
        let (dir, database, _) = database();

        let version = database
            .read(RetryPolicy::Interactive, |tx| schema::user_version(tx))
            .await
            .unwrap();

        assert_eq!(version, schema::SCHEMA_VERSION);
        assert!(dir.path().join("data").join("fiets.db").exists());
    }

    #[tokio::test]
    async fn applies_the_connection_settings() {
        let (_dir, database, _) = database();

        let settings = database
            .read(RetryPolicy::Interactive, |tx| {
                let number = |name: &str| tx.pragma_query_value(None, name, |row| row.get(0));
                let journal_mode: String =
                    tx.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
                let numbers: [i64; 3] = [
                    number("synchronous")?,
                    number("foreign_keys")?,
                    number("busy_timeout")?,
                ];
                Ok((journal_mode, numbers))
            })
            .await
            .unwrap();

        assert_eq!(settings, ("wal".to_string(), [2, 1, 5000]));
    }

    #[tokio::test]
    async fn a_write_is_committed() {
        let (_dir, database, _) = database();

        database
            .write(RetryPolicy::Interactive, insert_profile)
            .await
            .unwrap();

        assert_eq!(profile_count(&database).await, 1);
    }

    #[tokio::test]
    async fn a_failed_job_is_rolled_back_and_not_retried() {
        let (_dir, database, _) = database();
        let attempts = Arc::new(AtomicU32::new(0));

        let error = database
            .write(RetryPolicy::Interactive, {
                let attempts = attempts.clone();
                move |tx| {
                    attempts.fetch_add(1, Ordering::SeqCst);
                    insert_profile(tx)?;
                    insert_profile(tx) // the same id again: a constraint violation
                }
            })
            .await
            .unwrap_err();

        assert!(!error.is_transient(), "{error}");
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
        assert_eq!(profile_count(&database).await, 0);
    }

    #[tokio::test]
    async fn a_transient_error_is_retried() {
        let (_dir, database, _) = database();
        let attempts = Arc::new(AtomicU32::new(0));

        let result = database
            .write(RetryPolicy::Interactive, {
                let attempts = attempts.clone();
                move |tx| {
                    insert_profile(tx)?;
                    match attempts.fetch_add(1, Ordering::SeqCst) {
                        0 => Err(busy()),
                        _ => Ok("done"),
                    }
                }
            })
            .await;

        assert_eq!(result.unwrap(), "done");
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        assert_eq!(
            profile_count(&database).await,
            1,
            "the failed attempt was rolled back"
        );
    }

    #[tokio::test]
    async fn an_interactive_call_behind_a_slow_job_times_out_once_and_the_job_finishes() {
        let (_dir, database, _) = database();
        profile_count(&database).await; // opened
        let slow = tokio::spawn({
            let database = database.clone();
            async move {
                database
                    .write(RetryPolicy::Background, |tx| {
                        thread::sleep(Duration::from_millis(3_500));
                        insert_profile(tx)
                    })
                    .await
            }
        });
        sleep(Duration::from_millis(100)).await;
        let asked = tokio::time::Instant::now();

        let result = profile_count_result(&database).await;

        assert!(matches!(result, Err(StoreError::Timeout(_))), "{result:?}");
        assert!(
            asked.elapsed() < Duration::from_millis(3_300),
            "not repeated"
        );
        slow.await.unwrap().unwrap();
        assert_eq!(profile_count(&database).await, 1);
    }

    #[tokio::test]
    async fn gives_up_when_the_policy_runs_out() {
        let (_dir, database, _) = database();
        let attempts = Arc::new(AtomicU32::new(0));

        let error = database
            .read(RetryPolicy::Interactive, {
                let attempts = attempts.clone();
                move |_| -> Result<(), StoreError> {
                    attempts.fetch_add(1, Ordering::SeqCst);
                    Err(busy())
                }
            })
            .await
            .unwrap_err();

        assert!(error.is_transient());
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    #[expect(clippy::panic, reason = "the test is about a panic")]
    async fn a_panicking_job_is_rolled_back_and_the_next_job_runs() {
        let (_dir, database, _) = database();

        let error = database
            .write(RetryPolicy::Interactive, |tx| -> Result<(), StoreError> {
                insert_profile(tx)?;
                std::panic::panic_any("the job panics")
            })
            .await
            .unwrap_err();

        assert!(matches!(&error, StoreError::Panicked(message) if message == "the job panics"));
        assert_eq!(profile_count(&database).await, 0);
        database
            .write(RetryPolicy::Interactive, insert_profile)
            .await
            .unwrap();
        assert_eq!(profile_count(&database).await, 1);
    }

    #[tokio::test]
    #[expect(clippy::panic, reason = "the test is about a panic")]
    async fn a_new_worker_takes_over_when_the_thread_dies() {
        let (_dir, database, _) = database();
        database
            .write(RetryPolicy::Interactive, insert_profile)
            .await
            .unwrap();

        // Outside the job's catch_unwind: the panic ends the thread.
        database
            .send(Box::new(|_| {
                std::panic::panic_any("the worker thread dies")
            }))
            .unwrap();

        assert_eq!(profile_count(&database).await, 1);
    }

    #[tokio::test]
    async fn stays_unavailable_until_opening_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("data");
        fs::write(&blocker, b"a file where the folder should be").unwrap();
        let database = Database::open(blocker.join("fiets.db"), ignore_errors());

        let error = profile_count_result(&database).await.unwrap_err();
        assert!(matches!(error, StoreError::Unavailable(_)), "{error}");

        fs::remove_file(&blocker).unwrap();
        assert_eq!(profile_count(&database).await, 0);
    }

    #[tokio::test]
    async fn a_store_without_a_location_is_unavailable_at_once() {
        let database = Database::missing("no app data folder".into());

        let error = profile_count_result(&database).await.unwrap_err();

        assert!(!error.is_transient());
        assert_eq!(
            error.to_string(),
            "The database is unavailable. There is no folder to keep it in: no app data folder"
        );
    }

    #[tokio::test]
    async fn a_file_that_is_not_a_database_is_set_aside() {
        let (dir, database, reported) = database();
        let path = dir.path().join("data").join("fiets.db");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let garbage = vec![0xA5_u8; 8192];
        fs::write(&path, &garbage).unwrap();

        assert_eq!(profile_count(&database).await, 0);

        let kept = set_aside_files(&dir);
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(fs::read(&kept[0]).unwrap(), garbage, "kept as it was");
        assert!(
            matches!(reported.lock().unwrap().as_slice(), [StoreError::SetAside(path)] if *path == kept[0])
        );
    }

    #[tokio::test]
    async fn a_damaged_database_is_set_aside() {
        let (dir, database, reported) = database();
        let path = dir.path().join("data").join("fiets.db");
        database
            .write(RetryPolicy::Interactive, insert_profile)
            .await
            .unwrap();
        drop(database);
        wait_for_a_closed_database(&path);
        damage_the_table_pages(&path);

        let database = Database::open(path.clone(), sink(&reported));
        assert_eq!(profile_count(&database).await, 0, "a new database");

        assert_eq!(set_aside_files(&dir).len(), 1);
        assert_eq!(reported.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn damage_a_job_finds_sets_the_file_aside_and_the_next_job_starts_anew() {
        let (dir, database, reported) = database();
        database
            .write(RetryPolicy::Interactive, insert_profile)
            .await
            .unwrap();

        let error = database
            .read(RetryPolicy::Interactive, |_| Err::<(), _>(corrupt()))
            .await
            .unwrap_err();

        assert!(error.is_corrupt(), "{error}");
        assert_eq!(set_aside_files(&dir).len(), 1);
        assert!(matches!(
            reported.lock().unwrap().as_slice(),
            [StoreError::SetAside(_)]
        ));
        assert_eq!(profile_count(&database).await, 0, "a new database");
        let kept = Connection::open(&set_aside_files(&dir)[0]).unwrap();
        let profiles: i64 = kept
            .query_row("SELECT count(*) FROM user_profile", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            profiles, 1,
            "the old data is kept, with its write-ahead log"
        );
    }

    #[tokio::test]
    async fn a_foreign_database_is_left_as_it_is() {
        let (dir, database, reported) = database();
        let path = dir.path().join("data").join("fiets.db");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        {
            let other = Connection::open(&path).unwrap();
            other
                .execute_batch("PRAGMA application_id = 42; CREATE TABLE notes (text TEXT);")
                .unwrap();
        }
        let before = fs::read(&path).unwrap();

        let error = profile_count_result(&database).await.unwrap_err();

        assert!(!error.is_transient());
        assert!(
            matches!(&error, StoreError::Unavailable(cause) if matches!(**cause, StoreError::ForeignFile { application_id: 42, .. })),
            "{error}"
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(set_aside_files(&dir).is_empty());
        assert!(reported.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_database_from_a_newer_fiets_is_left_as_it_is() {
        let (dir, database, _) = database();
        let path = dir.path().join("data").join("fiets.db");
        database
            .write(RetryPolicy::Interactive, |tx| {
                Ok(tx.pragma_update(None, "user_version", 9)?)
            })
            .await
            .unwrap();
        drop(database);
        let before = wait_for_a_closed_database(&path);

        let database = Database::open(path.clone(), ignore_errors());
        let error = profile_count_result(&database).await.unwrap_err();

        assert!(
            error
                .to_string()
                .contains("written by a newer version of Fiets (schema 9"),
            "{error}"
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn sibling_appends_to_the_file_name() {
        assert_eq!(
            sibling(Path::new("/data/fiets.db"), ".unsaved"),
            PathBuf::from("/data/fiets.db.unsaved")
        );
    }

    type Reported = Arc<Mutex<Vec<StoreError>>>;

    /// A database at `<temp>/data/fiets.db` (the folder doesn't exist yet) and what it reports.
    fn database() -> (TempDir, Database, Reported) {
        let dir = tempfile::tempdir().unwrap();
        let reported = Reported::default();
        let database = Database::open(dir.path().join("data").join("fiets.db"), sink(&reported));
        (dir, database, reported)
    }

    fn sink(reported: &Reported) -> ErrorSink {
        let reported = reported.clone();
        Arc::new(move |error| reported.lock().unwrap().push(error))
    }

    fn ignore_errors() -> ErrorSink {
        Arc::new(|_| {})
    }

    fn insert_profile(tx: &Transaction<'_>) -> Result<(), StoreError> {
        tx.execute(
            "INSERT INTO user_profile (id, name, date_format, weight_unit, updated_at)
             VALUES (1, 'Lyn', 'system', 'kg', 0)",
            [],
        )?;
        Ok(())
    }

    async fn profile_count(database: &Database) -> i64 {
        profile_count_result(database).await.unwrap()
    }

    async fn profile_count_result(database: &Database) -> Result<i64, StoreError> {
        database
            .read(RetryPolicy::Interactive, |tx| {
                Ok(tx.query_row("SELECT count(*) FROM user_profile", [], |row| row.get(0))?)
            })
            .await
    }

    fn busy() -> StoreError {
        StoreError::Sqlite(rusqlite::Error::SqliteFailure(
            ffi::Error::new(ffi::SQLITE_BUSY),
            None,
        ))
    }

    fn corrupt() -> StoreError {
        StoreError::Sqlite(rusqlite::Error::SqliteFailure(
            ffi::Error::new(ffi::SQLITE_CORRUPT),
            None,
        ))
    }

    fn set_aside_files(dir: &TempDir) -> Vec<PathBuf> {
        let mut kept: Vec<PathBuf> = fs::read_dir(dir.path().join("data"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                let name = path.file_name().unwrap().to_string_lossy();
                name.contains(".corrupt-") && !name.ends_with("-wal") && !name.ends_with("-shm")
            })
            .collect();
        kept.sort();
        kept
    }

    /// Overwrites every page after the header page, so the tables can't be read.
    fn damage_the_table_pages(path: &Path) {
        let mut bytes = fs::read(path).unwrap();
        let page_size = usize::from(u16::from_be_bytes([bytes[16], bytes[17]]));
        assert!(
            bytes.len() > page_size,
            "the database has more than one page"
        );
        bytes[page_size..].fill(0xA5);
        fs::write(path, bytes).unwrap();
    }

    /// The file's bytes once the last connection closed, which checkpoints and removes the
    /// write-ahead log. Dropping a `Database` ends its worker thread soon after, not at once.
    fn wait_for_a_closed_database(path: &Path) -> Vec<u8> {
        let wal = sibling(path, "-wal");
        for _ in 0..200 {
            if !wal.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!wal.exists(), "the old worker never closed the database");
        fs::read(path).unwrap()
    }
}
