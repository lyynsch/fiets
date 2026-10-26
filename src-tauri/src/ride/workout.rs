use std::sync::Arc;

use serde::Serialize;
use thiserror::Error;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::mpsc::{self, error::TrySendError, Sender};
use tokio::sync::{watch, Mutex};
use velo_ftms::gatt::GattPeripheral;
use velo_workout::{
    plan::WorkoutPlan,
    runner::{Command, Phase, WorkoutHandle, WorkoutStatus},
    target::TargetSink,
    workout_parser::Block,
};

use super::trainer::{Trainer, TrainerEvent};

const LOGGER_TARGET: &str = "Workout";

/**
 * The selected workout and, once one is started, its runner. The lock is only held for short
 * state access, never while waiting for the runner or the trainer.
 */
#[derive(Default)]
pub struct WorkoutState {
    inner: Mutex<WorkoutStateInner>,
}

#[derive(Debug, Clone, Serialize, Error)]
pub enum WorkoutError {
    #[error("A workout is already running.")]
    AlreadyRunning,
    #[error("No workout is running.")]
    NotRunning,
    #[error("No workout selected.")]
    NoWorkoutSelected,
    #[error("The FTP must be greater than 0 W.")]
    InvalidFtp,
    #[error("No trainer is set up. Connect to a trainer first.")]
    NoTrainer,
}

/**
 * What a workout needs from the trainer: where to set targets, and the rider's pauses.
 */
pub struct WorkoutTrainer {
    pub sink: Arc<dyn TargetSink>,
    pub events: broadcast::Receiver<TrainerEvent>,
}

impl<P: GattPeripheral> From<&Trainer<P>> for WorkoutTrainer {
    fn from(trainer: &Trainer<P>) -> WorkoutTrainer {
        WorkoutTrainer {
            sink: trainer.targets.clone(),
            events: trainer.events(),
        }
    }
}

#[derive(Default)]
struct WorkoutStateInner {
    blocks: Vec<Block>,
    running: Option<WorkoutHandle>,
}

impl WorkoutState {
    /**
     * Makes `blocks` the workout the next `start` runs. Rejected while a workout is active.
     */
    pub async fn select(&self, blocks: Vec<Block>) -> Result<(), WorkoutError> {
        let mut state = self.inner.lock().await;
        if state.active().is_some() {
            return Err(WorkoutError::AlreadyRunning);
        }
        state.blocks = blocks;
        Ok(())
    }

    /**
     * Starts the runner on the trainer (None if there is none), and the per-workout task that
     * follows the trainer's pauses and reports when all segments are done.
     */
    pub async fn start(
        &self,
        ftp: u16,
        trainer: Option<WorkoutTrainer>,
        finished: Sender<()>,
    ) -> Result<(), WorkoutError> {
        if ftp == 0 {
            return Err(WorkoutError::InvalidFtp);
        }

        let mut state = self.inner.lock().await;
        if state.active().is_some() {
            return Err(WorkoutError::AlreadyRunning);
        } else if state.blocks.is_empty() {
            return Err(WorkoutError::NoWorkoutSelected);
        }
        let trainer = trainer.ok_or(WorkoutError::NoTrainer)?;

        log::debug!(target: &LOGGER_TARGET, "Starting workout with an FTP of {ftp} W.");
        let handle = WorkoutHandle::start(WorkoutPlan::new(&state.blocks, ftp), trainer.sink);
        tokio::spawn(follow_workout(
            handle.status(),
            Some(trainer.events),
            handle.commands(),
            finished,
        ));
        state.running = Some(handle);
        Ok(())
    }

    /**
     * Sends a command to the running workout without waiting. A full channel means the runner
     * has unprocessed commands already, so this one is dropped.
     */
    pub async fn send_command(&self, command: Command) -> Result<(), WorkoutError> {
        let commands = self
            .inner
            .lock()
            .await
            .active()
            .ok_or(WorkoutError::NotRunning)?
            .commands();

        match commands.try_send(command) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(command)) => {
                log::warn!(target: &LOGGER_TARGET, "Dropping {command:?}, the runner is busy");
                Ok(())
            }
            Err(TrySendError::Closed(_)) => Err(WorkoutError::NotRunning),
        }
    }

    /**
     * Stops the active workout and waits for its runner to end.
     */
    pub async fn stop(&self) -> Result<(), WorkoutError> {
        let handle = {
            let mut state = self.inner.lock().await;
            state.active().ok_or(WorkoutError::NotRunning)?;
            state.running.take()
        };
        if let Some(handle) = handle {
            handle.stop().await;
        }
        Ok(())
    }

    /**
     * Takes the workout out, whether it is still active or not.
     */
    pub async fn take_running(&self) -> Option<WorkoutHandle> {
        self.inner.lock().await.running.take()
    }

    /**
     * Makes `handle` the running workout, for tests of code that stops it.
     */
    #[cfg(test)]
    pub async fn set_running(&self, handle: WorkoutHandle) {
        self.inner.lock().await.running = Some(handle);
    }
}

impl WorkoutStateInner {
    /**
     * The running (or paused) workout. A workout that has ended is cleared here, so it doesn't
     * block the next one.
     */
    fn active(&mut self) -> Option<&mut WorkoutHandle> {
        if self.running.as_ref().is_some_and(|w| !w.is_active()) {
            log::debug!(target: &LOGGER_TARGET, "The previous workout has ended.");
            self.running = None;
        }
        self.running.as_mut()
    }
}

/**
 * The per-workout task.
 * - Pauses and resumes the workout when the rider does that on the trainer.
 * - Sends on `finished` once the workout is Finished. The status is terminal before that, so
 *   the workout no longer counts as active when the frontend hears it.
 *
 * Ends on a terminal phase, or when the runner is gone.
 */
async fn follow_workout(
    mut status: watch::Receiver<WorkoutStatus>,
    mut events: Option<broadcast::Receiver<TrainerEvent>>,
    commands: mpsc::Sender<Command>,
    finished: Sender<()>,
) {
    loop {
        let phase = status.borrow_and_update().phase;
        match phase {
            Phase::Finished => {
                if finished.try_send(()).is_err() {
                    log::warn!(target: &LOGGER_TARGET, "Could not report the finished workout");
                }
                return;
            }
            Phase::Stopped => return,
            Phase::Running | Phase::Paused => {}
        }

        tokio::select! {
            changed = status.changed() => if changed.is_err() { return },
            event = next_event(&mut events) => match event {
                Ok(TrainerEvent::PausedByUser) => forward(&commands, Command::Pause),
                Ok(TrainerEvent::ResumedByUser) => forward(&commands, Command::Resume),
                Err(RecvError::Lagged(missed)) => {
                    log::warn!(target: &LOGGER_TARGET, "Missed {missed} trainer events");
                }
                // The trainer is gone. Keep watching the status.
                Err(RecvError::Closed) => events = None,
            },
        }
    }
}

/**
 * The next trainer event. Never ready without a receiver.
 */
async fn next_event(
    events: &mut Option<broadcast::Receiver<TrainerEvent>>,
) -> Result<TrainerEvent, RecvError> {
    match events {
        Some(events) => events.recv().await,
        None => std::future::pending().await,
    }
}

fn forward(commands: &mpsc::Sender<Command>, command: Command) {
    log::info!(target: &LOGGER_TARGET, "{command:?} from the trainer");
    if let Err(TrySendError::Full(command)) = commands.try_send(command) {
        log::warn!(target: &LOGGER_TARGET, "Dropping {command:?}, the runner is busy");
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::{sleep, timeout};
    use velo_workout::{runner::PAUSE_TARGET, target::Target, testing::RecordingSink};

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn finished_message_comes_after_the_workout_ended() {
        guard(async {
            let state = selected(vec![steady(2)]).await;
            let (finished, mut finished_rx) = mpsc::channel(1);

            state.start(200, trainer(), finished).await.unwrap();
            finished_rx.recv().await.unwrap();

            assert!(state.inner.lock().await.active().is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn stop_takes_the_workout_out_and_sends_no_finished_message() {
        guard(async {
            let state = selected(vec![steady(60)]).await;
            let (finished, mut finished_rx) = mpsc::channel(1);
            state.start(200, trainer(), finished).await.unwrap();

            state.stop().await.unwrap();
            sleep(Duration::from_secs(120)).await;

            assert!(state.inner.lock().await.running.is_none());
            assert!(finished_rx.try_recv().is_err());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn starting_while_active_is_rejected() {
        guard(async {
            let state = selected(vec![steady(60)]).await;
            state
                .start(200, trainer(), mpsc::channel(1).0)
                .await
                .unwrap();

            let result = state.start(200, trainer(), mpsc::channel(1).0).await;

            assert!(matches!(result, Err(WorkoutError::AlreadyRunning)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn starting_without_a_trainer_is_rejected() {
        guard(async {
            let state = selected(vec![steady(60)]).await;

            let result = state.start(200, None, mpsc::channel(1).0).await;

            assert!(matches!(result, Err(WorkoutError::NoTrainer)));
            assert!(state.inner.lock().await.running.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_missing_workout_is_reported_before_a_missing_trainer() {
        guard(async {
            let state = WorkoutState::default();

            let result = state.start(200, None, mpsc::channel(1).0).await;

            assert!(matches!(result, Err(WorkoutError::NoWorkoutSelected)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn commands_without_a_workout_are_rejected() {
        guard(async {
            let state = WorkoutState::default();

            assert!(matches!(
                state.send_command(Command::Pause).await,
                Err(WorkoutError::NotRunning)
            ));
            assert!(matches!(state.stop().await, Err(WorkoutError::NotRunning)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_on_the_trainer_pauses_the_workout() {
        guard(async {
            let (handle, sink, events, _task) = followed(600);
            sleep(Duration::from_secs(5)).await;

            events.send(TrainerEvent::PausedByUser).unwrap();
            sleep(Duration::from_millis(1)).await;

            assert_eq!(handle.status().borrow().phase, Phase::Paused);
            assert_eq!(sink.last(), Some(PAUSE_TARGET));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_resume_on_the_trainer_resumes_the_workout() {
        guard(async {
            let (handle, sink, events, _task) = followed(600);
            events.send(TrainerEvent::PausedByUser).unwrap();
            sleep(Duration::from_secs(5)).await;

            events.send(TrainerEvent::ResumedByUser).unwrap();
            sleep(Duration::from_millis(1)).await;

            assert_eq!(handle.status().borrow().phase, Phase::Running);
            assert_eq!(sink.last(), Some(Target::Power(100)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_per_workout_task_ends_after_a_stop() {
        guard(async {
            let (handle, _sink, _events, task) = followed(600);

            handle.stop().await;

            timeout(Duration::from_secs(1), task)
                .await
                .expect("the task didn't end")
                .unwrap();
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn many_presses_never_block() {
        guard(async {
            let state = selected(vec![steady(600)]).await;
            state
                .start(200, trainer(), mpsc::channel(1).0)
                .await
                .unwrap();
            let status = state.inner.lock().await.running.as_ref().unwrap().status();

            timeout(Duration::from_secs(1), async {
                for i in 0..100 {
                    let command = if i % 2 == 0 {
                        Command::Pause
                    } else {
                        Command::Resume
                    };
                    state.send_command(command).await.unwrap();
                }
            })
            .await
            .expect("a press blocked");
            sleep(Duration::from_millis(1)).await;
            assert_eq!(status.borrow().phase, Phase::Running);

            state.send_command(Command::Pause).await.unwrap();
            sleep(Duration::from_millis(1)).await;
            assert_eq!(status.borrow().phase, Phase::Paused);
        })
        .await;
    }

    fn trainer() -> Option<WorkoutTrainer> {
        Some(WorkoutTrainer {
            sink: RecordingSink::new(),
            events: broadcast::channel(4).1,
        })
    }

    /**
     * A runner on a recording sink, followed by `follow_workout` with test-controlled events.
     */
    fn followed(
        duration_secs: u64,
    ) -> (
        WorkoutHandle,
        Arc<RecordingSink>,
        broadcast::Sender<TrainerEvent>,
        tokio::task::JoinHandle<()>,
    ) {
        let sink = RecordingSink::new();
        let plan = WorkoutPlan::new(&[steady(duration_secs)], 200);
        let handle = WorkoutHandle::start(plan, sink.clone());
        let (events, events_rx) = broadcast::channel(4);
        let task = tokio::spawn(follow_workout(
            handle.status(),
            Some(events_rx),
            handle.commands(),
            mpsc::channel(1).0,
        ));
        (handle, sink, events, task)
    }

    async fn selected(blocks: Vec<Block>) -> WorkoutState {
        let state = WorkoutState::default();
        state.select(blocks).await.unwrap();
        state
    }

    fn steady(duration_secs: u64) -> Block {
        Block::SteadyState {
            duration_ms: duration_secs * 1_000,
            power: 0.5,
        }
    }

    /**
     * Fails a test that deadlocks instead of hanging the suite. Longer than any test workout,
     * since the workouts run on the same paused clock.
     */
    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(3_600), test)
            .await
            .expect("deadlock or hang");
    }
}
