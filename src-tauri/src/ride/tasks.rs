use std::time::Duration;

use tokio::task::JoinHandle;
use tokio::time::{timeout_at, Instant};

const LOGGER_TARGET: &str = "Tasks";

/**
 * How long a `shutdown` waits for a device's tasks to end after cancelling them, in total.
 * Tasks still running then are aborted.
 */
pub(super) const TASK_STOP_TIMEOUT: Duration = Duration::from_secs(2);

/**
 * Waits for cancelled tasks to end, and aborts those still running after `TASK_STOP_TIMEOUT`.
 * The trainer's and the heart rate monitor's `shutdown` use it.
 */
pub(super) async fn stop_tasks(tasks: impl IntoIterator<Item = JoinHandle<()>>) {
    let deadline = Instant::now() + TASK_STOP_TIMEOUT;
    for mut task in tasks {
        if timeout_at(deadline, &mut task).await.is_err() {
            log::warn!(target: &LOGGER_TARGET, "A task didn't stop in time, aborting it");
            task.abort();
            // Ends at its next await now.
            let _ = task.await;
        }
    }
}
