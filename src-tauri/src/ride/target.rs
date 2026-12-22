use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{sleep_until, timeout, Instant};
use tokio_util::sync::CancellationToken;
use fiets_workout::target::{Target, TargetSink};

use super::ride_controller::RideControllerError;

const LOGGER_TARGET: &str = "TargetWriter";

/**
 * Backstop for one `TrainerControl::apply`: 4 × `RESPONSE_TIMEOUT`, for request control, the
 * command, and one retry of each. The connect inside it has no timeout of its own yet.
 */
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(20);
const RETRY_DELAY_MIN: Duration = Duration::from_secs(1);
const RETRY_DELAY_MAX: Duration = Duration::from_secs(30);

/**
 * Applies one target to the trainer: `RideController` in the app, a fake in tests.
 */
#[async_trait]
pub trait TrainerControl: Send + Sync {
    async fn apply(&self, target: Target) -> Result<(), RideControllerError>;
}

/**
 * Receives the first error of each failure streak. The app layer turns it into APP_ERROR.
 */
pub type ErrorSink = Arc<dyn Fn(RideControllerError) + Send + Sync>;

/**
 * Holds the desired target. A task per trainer makes the trainer match it: it writes only the
 * latest target, retries failures with backoff, and applies the target again after a
 * reconnect or when a status revokes control. A target the trainer rejects (see
 * `RideControllerError::is_rejection`) is reported and not retried until a new target is set
 * or the link is new.
 */
#[derive(Debug)]
pub struct TargetWriter {
    // None until the first set: nothing is written before.
    desired: watch::Sender<Option<Target>>,
}

impl TargetSink for TargetWriter {
    fn set(&self, target: Target) {
        self.desired.send_if_modified(|current| {
            let changed = *current != Some(target);
            *current = Some(target);
            changed
        });
    }
}

impl TargetWriter {
    /**
     * Starts the writer task, which runs until `token` is cancelled or the writer is dropped.
     * `link` changes on every connect, `revocations` when a status revokes control.
     */
    pub fn start(
        control: Arc<dyn TrainerControl>,
        link: watch::Receiver<u64>,
        revocations: watch::Receiver<u64>,
        errors: ErrorSink,
        token: CancellationToken,
    ) -> (TargetWriter, JoinHandle<()>) {
        let (desired, desired_rx) = watch::channel(None);
        let task = tokio::spawn(write_targets(
            control,
            desired_rx,
            link,
            revocations,
            errors,
            token,
        ));
        (TargetWriter { desired }, task)
    }
}

async fn write_targets(
    control: Arc<dyn TrainerControl>,
    mut desired: watch::Receiver<Option<Target>>,
    mut link: watch::Receiver<u64>,
    mut revocations: watch::Receiver<u64>,
    errors: ErrorSink,
    token: CancellationToken,
) {
    let mut applied: Option<Target> = None;
    // The last target the trainer rejected. Not written again until it changes.
    let mut rejected: Option<Target> = None;
    let mut retry_at: Option<Instant> = None;
    let mut delay = RETRY_DELAY_MIN;
    let mut failing = false;

    loop {
        let wanted = *desired.borrow_and_update();
        let backing_off = retry_at.is_some_and(|at| Instant::now() < at);
        let pending = wanted.filter(|t| applied != Some(*t) && rejected != Some(*t));
        if let Some(target) = pending.filter(|_| !backing_off) {
            // Whatever comes of it, the trainer may not hold the last one any more: a
            // resistance it can't take releases it, and a write that timed out may have arrived.
            applied = None;
            let result = tokio::select! {
                _ = token.cancelled() => break,
                result = timeout(WRITE_TIMEOUT, control.apply(target)) => {
                    result.unwrap_or(Err(RideControllerError::Timeout))
                }
            };
            match result {
                Ok(()) => {
                    if failing {
                        log::info!(target: LOGGER_TARGET, "Applied {target:?} again");
                    }
                    applied = Some(target);
                    retry_at = None;
                    delay = RETRY_DELAY_MIN;
                    failing = false;
                }
                Err(e) if e.is_rejection() => {
                    log::warn!(target: LOGGER_TARGET, "The trainer rejected {target:?}, not retrying it: {e}");
                    errors(e);
                    rejected = Some(target);
                    retry_at = None;
                    delay = RETRY_DELAY_MIN;
                    failing = false;
                }
                Err(e) => {
                    log::warn!(target: LOGGER_TARGET, "Could not apply {target:?}, retrying in {delay:?}: {e}");
                    if !failing {
                        errors(e);
                    }
                    failing = true;
                    retry_at = Some(Instant::now() + delay);
                    delay = (delay * 2).min(RETRY_DELAY_MAX);
                }
            }
        }

        tokio::select! {
            _ = token.cancelled() => break,
            changed = desired.changed() => {
                if changed.is_err() { break }
                // A new target is written right away, even while backing off.
                retry_at = None;
                rejected = None;
            }
            changed = link.changed() => {
                if changed.is_err() { break }
                applied = None;
                rejected = None;
                retry_at = None;
            }
            changed = revocations.changed() => {
                if changed.is_err() { break }
                // Free may be applied with a command that revokes control itself. Applying it
                // again would loop on a trainer that reports that as a status.
                if matches!(applied, Some(Target::Power(_) | Target::Resistance(_))) {
                    applied = None;
                }
            }
            _ = sleep_until(retry_at.unwrap_or_else(Instant::now)), if retry_at.is_some() => {}
        }
    }
    log::debug!(target: LOGGER_TARGET, "Target writer stopped");
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use tokio::sync::Semaphore;
    use tokio::time::sleep;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn nothing_is_written_before_the_first_set() {
        guard(async {
            let harness = Harness::start(FakeControl::new());

            settle().await;

            assert!(harness.control.targets().is_empty());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn only_the_latest_target_is_written_after_a_slow_write() {
        guard(async {
            let harness = Harness::start(FakeControl::gated());

            harness.writer.set(Target::Power(100));
            settle().await;
            harness.writer.set(Target::Power(150));
            harness.writer.set(Target::Power(200));
            harness.control.release(2);
            settle().await;

            assert_eq!(
                harness.control.targets(),
                vec![Target::Power(100), Target::Power(200)]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_same_target_is_written_once() {
        guard(async {
            let harness = Harness::start(FakeControl::new());

            harness.writer.set(Target::Power(100));
            settle().await;
            harness.writer.set(Target::Power(100));
            settle().await;

            assert_eq!(harness.control.targets(), vec![Target::Power(100)]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn failures_are_retried_with_backoff_and_reported_once() {
        guard(async {
            let harness = Harness::start(FakeControl::new());
            harness.control.fail_next(3);
            let start = Instant::now();

            harness.writer.set(Target::Power(100));
            sleep(secs(20)).await;

            assert_eq!(
                harness.control.offsets(start),
                vec![secs(0), secs(1), secs(3), secs(7)]
            );
            assert_eq!(harness.errors().len(), 1);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_rejected_target_is_reported_and_not_retried() {
        guard(async {
            let harness = Harness::start(FakeControl::new());
            harness.control.reject_next();

            harness.writer.set(Target::Power(100));
            // Retries would have come after 1, 3, 7, 15 and 31 s.
            sleep(secs(45)).await;

            assert_eq!(harness.control.targets(), vec![Target::Power(100)]);
            assert!(matches!(
                harness.errors()[..],
                [RideControllerError::PowerTargetUnsupported]
            ));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_target_or_link_after_a_rejection_is_written() {
        guard(async {
            let harness = Harness::start(FakeControl::new());
            harness.control.reject_next();
            harness.control.reject_next();
            harness.writer.set(Target::Power(100));
            settle().await;

            harness.writer.set(Target::Free);
            settle().await;
            harness.writer.set(Target::Power(100));
            settle().await;
            harness.link.send_modify(|count| *count += 1);
            settle().await;

            assert_eq!(
                harness.control.targets(),
                vec![
                    Target::Power(100),
                    Target::Free,
                    Target::Power(100),
                    Target::Power(100)
                ]
            );
            assert_eq!(harness.errors().len(), 2);
        })
        .await;
    }

    /** The trainer may have been released for the one it couldn't take. */
    #[tokio::test(start_paused = true)]
    async fn the_target_before_one_that_failed_is_written_again() {
        guard(async {
            let harness = Harness::start(FakeControl::new());
            let (power, resistance) = (Target::Power(200), Target::Resistance(40));
            harness.writer.set(power);
            settle().await;

            harness.control.reject_next();
            harness.writer.set(resistance);
            settle().await;
            harness.writer.set(power);
            settle().await;
            harness.control.fail_next(1);
            harness.writer.set(resistance);
            settle().await;
            harness.writer.set(power);
            settle().await;

            assert_eq!(
                harness.control.targets(),
                vec![power, resistance, power, resistance, power]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_reconnect_writes_the_target_again() {
        guard(async {
            let harness = Harness::start(FakeControl::new());
            harness.writer.set(Target::Power(100));
            settle().await;

            harness.link.send_modify(|count| *count += 1);
            settle().await;

            assert_eq!(
                harness.control.targets(),
                vec![Target::Power(100), Target::Power(100)]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_revocation_writes_a_power_target_again() {
        guard(async {
            let harness = Harness::start(FakeControl::new());
            harness.writer.set(Target::Power(100));
            settle().await;

            harness.revocations.send_modify(|count| *count += 1);
            settle().await;

            assert_eq!(
                harness.control.targets(),
                vec![Target::Power(100), Target::Power(100)]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_revocation_after_free_writes_nothing() {
        guard(async {
            let harness = Harness::start(FakeControl::new());
            harness.writer.set(Target::Free);
            settle().await;

            harness.revocations.send_modify(|count| *count += 1);
            settle().await;

            assert_eq!(harness.control.targets(), vec![Target::Free]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_hung_write_times_out_and_is_retried() {
        guard(async {
            let harness = Harness::start(FakeControl::gated());
            let start = Instant::now();

            harness.writer.set(Target::Power(100));
            sleep(WRITE_TIMEOUT + secs(2)).await;

            assert_eq!(
                harness.control.offsets(start),
                vec![secs(0), WRITE_TIMEOUT + RETRY_DELAY_MIN]
            );
            assert!(matches!(
                harness.errors()[..],
                [RideControllerError::Timeout]
            ));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_ends_the_task_during_a_hung_write() {
        guard(async {
            let harness = Harness::start(FakeControl::gated());
            harness.writer.set(Target::Power(100));
            settle().await;

            harness.token.cancel();

            timeout(secs(1), harness.task)
                .await
                .expect("the task didn't end")
                .unwrap();
        })
        .await;
    }

    /**
     * Records every call. A gated control holds each call until `release` gives it a permit.
     */
    struct FakeControl {
        calls: Mutex<Vec<(Instant, Target)>>,
        // What the next calls fail with, in order. The others succeed.
        failures: Mutex<VecDeque<RideControllerError>>,
        gate: Option<Semaphore>,
    }

    impl FakeControl {
        fn new() -> Arc<FakeControl> {
            Arc::new(FakeControl {
                calls: Mutex::new(vec![]),
                failures: Mutex::new(VecDeque::new()),
                gate: None,
            })
        }

        fn gated() -> Arc<FakeControl> {
            Arc::new(FakeControl {
                calls: Mutex::new(vec![]),
                failures: Mutex::new(VecDeque::new()),
                gate: Some(Semaphore::new(0)),
            })
        }

        /** The next `count` calls fail with an error worth retrying. */
        fn fail_next(&self, count: usize) {
            let mut failures = self.failures.lock().unwrap();
            failures.extend((0..count).map(|_| RideControllerError::Timeout));
        }

        /** The next call is rejected. */
        fn reject_next(&self) {
            let mut failures = self.failures.lock().unwrap();
            failures.push_back(RideControllerError::PowerTargetUnsupported);
        }

        fn release(&self, calls: usize) {
            if let Some(gate) = &self.gate {
                gate.add_permits(calls);
            }
        }

        fn targets(&self) -> Vec<Target> {
            self.calls.lock().unwrap().iter().map(|(_, t)| *t).collect()
        }

        fn offsets(&self, start: Instant) -> Vec<Duration> {
            let calls = self.calls.lock().unwrap();
            calls.iter().map(|(at, _)| *at - start).collect()
        }
    }

    #[async_trait]
    impl TrainerControl for FakeControl {
        async fn apply(&self, target: Target) -> Result<(), RideControllerError> {
            self.calls.lock().unwrap().push((Instant::now(), target));
            if let Some(gate) = &self.gate {
                gate.acquire().await.unwrap().forget();
            }
            match self.failures.lock().unwrap().pop_front() {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }
    }

    struct Harness {
        control: Arc<FakeControl>,
        writer: TargetWriter,
        task: JoinHandle<()>,
        link: watch::Sender<u64>,
        revocations: watch::Sender<u64>,
        errors: Arc<Mutex<Vec<RideControllerError>>>,
        token: CancellationToken,
    }

    impl Harness {
        fn start(control: Arc<FakeControl>) -> Harness {
            let link = watch::channel(0).0;
            let revocations = watch::channel(0).0;
            let errors = Arc::new(Mutex::new(vec![]));
            let token = CancellationToken::new();
            let sink_errors = Arc::clone(&errors);
            let (writer, task) = TargetWriter::start(
                control.clone(),
                link.subscribe(),
                revocations.subscribe(),
                Arc::new(move |e| sink_errors.lock().unwrap().push(e)),
                token.clone(),
            );
            Harness {
                control,
                writer,
                task,
                link,
                revocations,
                errors,
                token,
            }
        }

        fn errors(&self) -> std::sync::MutexGuard<'_, Vec<RideControllerError>> {
            self.errors.lock().unwrap()
        }
    }

    /**
     * Fails a test that deadlocks instead of hanging the suite. With paused time, the runtime
     * jumps to the timeout as soon as every task is blocked.
     */
    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(60), test)
            .await
            .expect("deadlock or hang");
    }

    /**
     * Lets the writer task run until it waits again.
     */
    async fn settle() {
        sleep(Duration::from_millis(1)).await;
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }
}
