use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{sleep_until, timeout, Instant};

use crate::ride::target::{Target, TargetSink};

use super::plan::WorkoutPlan;

const LOGGER_TARGET: &str = "WorkoutRunner";

/**
 * What the trainer does while the workout is paused (D1 in BACKEND_PLAN.md): leave ERG, like
 * FreeRide. Resume sets the segment's target again.
 */
pub const PAUSE_TARGET: Target = Target::Free;
/**
 * How often the status refreshes `elapsed`. Targets change exactly at segment boundaries.
 */
pub const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);
/**
 * How long `WorkoutHandle::stop` waits for the runner before aborting it.
 */
pub const STOP_TIMEOUT: Duration = Duration::from_secs(1);
const COMMAND_BUFFER: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Running,
    Paused,
    /** All segments are done. */
    Finished,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Pause,
    Resume,
    Stop,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkoutStatus {
    pub phase: Phase,
    /** Workout time, frozen while paused */
    pub elapsed: Duration,
    pub total: Duration,
    /** Index into `WorkoutPlan::segments`, None once the workout has ended */
    pub segment: Option<usize>,
    pub target: Option<Target>,
}

/**
 * A started workout. There is no idle state: creating a handle starts the runner task, which
 * sets each segment's target on the sink at the segment's start. Dropping the handle aborts it.
 */
#[derive(Debug)]
pub struct WorkoutHandle {
    commands: mpsc::Sender<Command>,
    status: watch::Receiver<WorkoutStatus>,
    sink: Arc<dyn TargetSink>,
    task: Option<JoinHandle<()>>,
}

/**
 * Workout time: frozen while paused. Uses tokio's `Instant`, so paused-time tests drive it.
 */
#[derive(Debug)]
struct Clock {
    // Time run before the last resume.
    banked: Duration,
    // None while paused.
    resumed_at: Option<Instant>,
}

impl Phase {
    pub fn is_active(self) -> bool {
        matches!(self, Phase::Running | Phase::Paused)
    }
}

impl WorkoutHandle {
    pub fn start(plan: WorkoutPlan, sink: Arc<dyn TargetSink>) -> WorkoutHandle {
        let (commands, commands_rx) = mpsc::channel(COMMAND_BUFFER);
        let (status_tx, status) = watch::channel(WorkoutStatus {
            phase: Phase::Running,
            elapsed: Duration::ZERO,
            total: plan.total(),
            segment: None,
            target: None,
        });
        let task = tokio::spawn(run(plan, Arc::clone(&sink), commands_rx, status_tx));
        WorkoutHandle {
            commands,
            status,
            sink,
            task: Some(task),
        }
    }

    pub fn status(&self) -> watch::Receiver<WorkoutStatus> {
        self.status.clone()
    }

    /** Running or Paused. */
    pub fn is_active(&self) -> bool {
        self.status.borrow().phase.is_active()
    }

    /** For commands: clone it under the state lock, send after releasing the lock. */
    pub fn commands(&self) -> mpsc::Sender<Command> {
        self.commands.clone()
    }

    /**
     * Sends Stop and waits up to `STOP_TIMEOUT` for the runner, then aborts it. Sets the free
     * target either way, so an aborted runner can't leave ERG on.
     */
    pub async fn stop(mut self) {
        if let Some(mut task) = self.task.take() {
            let stopped = timeout(STOP_TIMEOUT, async {
                // Fails only if the runner has ended already.
                let _ = self.commands.send(Command::Stop).await;
                let _ = (&mut task).await;
            })
            .await;
            if stopped.is_err() {
                log::warn!(target: LOGGER_TARGET, "The runner didn't stop in time, aborting it");
                task.abort();
            }
        }
        self.sink.set(Target::Free);
    }
}

impl Drop for WorkoutHandle {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

async fn run(
    plan: WorkoutPlan,
    sink: Arc<dyn TargetSink>,
    mut commands: mpsc::Receiver<Command>,
    status: watch::Sender<WorkoutStatus>,
) {
    let total = plan.total();
    let mut clock = Clock::started();
    let end = loop {
        let Some((index, segment)) = plan.segment_at(clock.elapsed()) else {
            break Phase::Finished;
        };
        let (phase, target) = if clock.is_paused() {
            (Phase::Paused, PAUSE_TARGET)
        } else {
            (Phase::Running, segment.target)
        };
        // The writer only writes changes.
        sink.set(target);
        status.send_replace(WorkoutStatus {
            phase,
            elapsed: clock.elapsed(),
            total,
            segment: Some(index),
            target: Some(target),
        });

        let progress = Instant::now() + PROGRESS_INTERVAL;
        let wake = clock
            .deadline(segment.end)
            .map_or(progress, |deadline| deadline.min(progress));
        tokio::select! {
            _ = sleep_until(wake), if !clock.is_paused() => {}
            command = commands.recv() => match command {
                Some(Command::Pause) => clock.pause(),
                Some(Command::Resume) => clock.resume(),
                Some(Command::Stop) | None => break Phase::Stopped,
            },
        }
    };

    log::info!(target: LOGGER_TARGET, "Workout {end:?}");
    sink.set(Target::Free);
    status.send_replace(WorkoutStatus {
        phase: end,
        elapsed: clock.elapsed(),
        total,
        segment: None,
        target: Some(Target::Free),
    });
}

impl Clock {
    fn started() -> Clock {
        Clock {
            banked: Duration::ZERO,
            resumed_at: Some(Instant::now()),
        }
    }

    fn elapsed(&self) -> Duration {
        let running = self.resumed_at.map_or(Duration::ZERO, |at| at.elapsed());
        self.banked.saturating_add(running)
    }

    fn is_paused(&self) -> bool {
        self.resumed_at.is_none()
    }

    /** No-op while paused. */
    fn pause(&mut self) {
        if !self.is_paused() {
            self.banked = self.elapsed();
            self.resumed_at = None;
        }
    }

    /** No-op while running. */
    fn resume(&mut self) {
        if self.is_paused() {
            self.resumed_at = Some(Instant::now());
        }
    }

    /**
     * When workout time reaches `at`. None while paused, or if `at` is too far out for an
     * `Instant` (durations come from a file).
     */
    fn deadline(&self, at: Duration) -> Option<Instant> {
        self.resumed_at?.checked_add(at.saturating_sub(self.banked))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tokio::time::sleep;

    use super::*;
    use crate::workout::workout_parser::Block;

    #[tokio::test(start_paused = true)]
    async fn intervals_set_targets_exactly_at_segment_boundaries() {
        guard(async {
            let sink = RecordingSink::new();
            let handle = WorkoutHandle::start(intervals(3, 30, 120), sink.clone());

            let end = wait_for_end(&handle).await;

            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(250)),
                    (secs(30), Target::Power(125)),
                    (secs(150), Target::Power(250)),
                    (secs(180), Target::Power(125)),
                    (secs(300), Target::Power(250)),
                    (secs(330), Target::Power(125)),
                    (secs(450), Target::Free),
                ]
            );
            assert_eq!(end, (Phase::Finished, secs(450)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn tabata_efforts_and_the_last_recovery_are_on_time() {
        guard(async {
            let sink = RecordingSink::new();
            let handle = WorkoutHandle::start(intervals(8, 20, 10), sink.clone());

            wait_for_end(&handle).await;

            let targets = sink.targets();
            assert_eq!(targets.len(), 17);
            assert_eq!(targets[14], (secs(210), Target::Power(250)));
            assert_eq!(targets[15], (secs(230), Target::Power(125)));
            assert_eq!(targets[16], (secs(240), Target::Free));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn pause_sets_the_pause_target_and_freezes_the_workout() {
        guard(async {
            let sink = RecordingSink::new();
            let plan = WorkoutPlan::new(&[steady(30, 1.0), steady(30, 0.5)], 200);
            let handle = WorkoutHandle::start(plan, sink.clone());

            sleep(secs(10)).await;
            handle.commands().try_send(Command::Pause).unwrap();
            sleep(secs(60)).await;
            handle.commands().try_send(Command::Resume).unwrap();
            wait_for_end(&handle).await;

            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(200)),
                    (secs(10), PAUSE_TARGET),
                    (secs(70), Target::Power(200)),
                    (secs(90), Target::Power(100)),
                    (secs(120), Target::Free),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn elapsed_grows_while_running_and_stays_frozen_while_paused() {
        guard(async {
            let plan = WorkoutPlan::new(&[steady(60, 1.0)], 200);
            let handle = WorkoutHandle::start(plan, RecordingSink::new());
            let status = handle.status();

            sleep(Duration::from_millis(3_500)).await;
            assert_eq!(status.borrow().elapsed, secs(3));

            handle.commands().try_send(Command::Pause).unwrap();
            settle().await;
            assert_eq!(status.borrow().phase, Phase::Paused);
            assert_eq!(status.borrow().elapsed, Duration::from_millis(3_500));

            sleep(secs(10)).await;
            assert_eq!(status.borrow().elapsed, Duration::from_millis(3_500));

            handle.commands().try_send(Command::Resume).unwrap();
            sleep(PROGRESS_INTERVAL).await;
            settle().await;
            assert_eq!(status.borrow().phase, Phase::Running);
            assert_eq!(status.borrow().elapsed, Duration::from_millis(4_500));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn stop_sets_free_and_ends_the_runner_in_time() {
        guard(async {
            let sink = RecordingSink::new();
            let plan = WorkoutPlan::new(&[steady(60, 1.0)], 200);
            let handle = WorkoutHandle::start(plan, sink.clone());
            let status = handle.status();
            sleep(secs(5)).await;

            let before = Instant::now();
            handle.stop().await;

            assert!(before.elapsed() <= STOP_TIMEOUT);
            assert_eq!(status.borrow().phase, Phase::Stopped);
            assert_eq!(sink.targets().last(), Some(&(secs(5), Target::Free)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_empty_plan_finishes_right_away() {
        guard(async {
            let sink = RecordingSink::new();
            let handle = WorkoutHandle::start(WorkoutPlan::default(), sink.clone());

            let end = wait_for_end(&handle).await;

            assert_eq!(end, (Phase::Finished, Duration::ZERO));
            assert_eq!(sink.targets(), vec![(Duration::ZERO, Target::Free)]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_the_handle_ends_the_runner() {
        guard(async {
            let plan = WorkoutPlan::new(&[steady(60, 1.0)], 200);
            let handle = WorkoutHandle::start(plan, RecordingSink::new());
            let mut status = handle.status();
            settle().await;

            drop(handle);

            // The status sender is dropped with the aborted task.
            while status.changed().await.is_ok() {}
        })
        .await;
    }

    #[test]
    fn huge_deadlines_do_not_overflow() {
        let clock = Clock {
            banked: Duration::ZERO,
            resumed_at: Some(Instant::now()),
        };

        assert_eq!(clock.deadline(Duration::MAX), None);
    }

    /**
     * Records each change of the target with its offset from the start.
     */
    #[derive(Debug)]
    struct RecordingSink {
        start: Instant,
        targets: Mutex<Vec<(Duration, Target)>>,
    }

    impl RecordingSink {
        fn new() -> Arc<RecordingSink> {
            Arc::new(RecordingSink {
                start: Instant::now(),
                targets: Mutex::new(vec![]),
            })
        }

        fn targets(&self) -> Vec<(Duration, Target)> {
            self.targets.lock().unwrap().clone()
        }
    }

    impl TargetSink for RecordingSink {
        fn set(&self, target: Target) {
            let mut targets = self.targets.lock().unwrap();
            if targets.last().map(|(_, last)| *last) != Some(target) {
                targets.push((self.start.elapsed(), target));
            }
        }
    }

    /**
     * Waits for Finished or Stopped and returns the phase and the workout time it ended at.
     */
    async fn wait_for_end(handle: &WorkoutHandle) -> (Phase, Duration) {
        let mut status = handle.status();
        let end = status.wait_for(|s| !s.phase.is_active()).await.unwrap();
        (end.phase, end.elapsed)
    }

    fn intervals(repeat: u8, on_secs: u64, off_secs: u64) -> WorkoutPlan {
        let block = Block::Interval {
            repeat,
            on_power: 1.0,
            on_duration_ms: on_secs * 1_000,
            off_power: 0.5,
            off_duration_ms: off_secs * 1_000,
        };
        WorkoutPlan::new(&[block], 250)
    }

    fn steady(duration_secs: u64, power: f64) -> Block {
        Block::SteadyState {
            duration_ms: duration_secs * 1_000,
            power,
        }
    }

    /**
     * Fails a test that deadlocks instead of hanging the suite. With paused time, the runtime
     * jumps to the timeout as soon as every task is blocked. Longer than any test workout,
     * since the workouts run on the same paused clock.
     */
    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(3_600), test)
            .await
            .expect("deadlock or hang");
    }

    async fn settle() {
        sleep(Duration::from_millis(1)).await;
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }
}
