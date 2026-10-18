use std::path::Path;
use std::sync::Arc;

use serde::Serialize;
use tauri::State;
use thiserror::Error;
use tokio::sync::mpsc::{error::TrySendError, Sender};
use tokio::sync::{watch, Mutex};

use crate::{
    error::{AppError, AppResult},
    ride::{target::TargetSink, trainer::Trainer},
    state::Slot,
    workout::workout_parser::WorkoutParser,
    WorkoutFinishedChannel,
};

use super::{
    plan::WorkoutPlan,
    runner::{Command, Phase, WorkoutHandle, WorkoutStatus},
    workout_parser::Block,
};

const LOGGER_TARGET: &str = "WorkoutCommands";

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
}

/**
 * The selected workout and, once one is started, its runner. The lock is only held for short
 * state access, never while waiting for the runner or the trainer.
 */
#[derive(Default)]
pub struct WorkoutAppStateInner {
    blocks: Vec<Block>,
    running: Option<WorkoutHandle>,
}

pub type WorkoutAppState = Mutex<WorkoutAppStateInner>;

impl WorkoutAppStateInner {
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
 * Parse a selected workout file
 */
#[tauri::command(async)]
pub async fn parse_workout(
    file: &Path,
    workout_state: State<'_, WorkoutAppState>,
) -> AppResult<Vec<Block>> {
    log::debug!(target: &LOGGER_TARGET, "Selected workout file path {}", file.display());

    let blocks = WorkoutParser::new().parse(file).inspect_err(|e| {
        log::debug!(target: &LOGGER_TARGET, "Failed to parse workout file: {e}");
    })?;

    select_blocks(&workout_state, blocks.clone()).await?;
    Ok(blocks)
}

/**
 * Starts a workout with the previously parsed workout file and the given ftp
 */
#[tauri::command(async)]
pub async fn start_workout(
    base_ftp: u16,
    workout_state: State<'_, WorkoutAppState>,
    trainer: State<'_, Slot<Trainer>>,
    workout_finished: State<'_, WorkoutFinishedChannel>,
) -> AppResult<()> {
    let sink = trainer
        .get()
        .await
        .map(|trainer| trainer.targets as Arc<dyn TargetSink>);
    start(
        &workout_state,
        base_ftp,
        sink,
        workout_finished.sender.clone(),
    )
    .await
}

/**
 * Stops a workout
 */
#[tauri::command(async)]
pub async fn stop_workout(workout_state: State<'_, WorkoutAppState>) -> AppResult<()> {
    stop(&workout_state).await?;
    Ok(())
}

#[tauri::command(async)]
pub async fn pause_workout(workout_state: State<'_, WorkoutAppState>) -> AppResult<()> {
    send_command(&workout_state, Command::Pause).await?;
    Ok(())
}

#[tauri::command(async)]
pub async fn resume_workout(workout_state: State<'_, WorkoutAppState>) -> AppResult<()> {
    send_command(&workout_state, Command::Resume).await?;
    Ok(())
}

/**
 * Stops the running workout, if any. It sets targets on the current trainer, so this has to
 * happen before the trainer is replaced.
 */
pub async fn stop_running_workout(workout_state: &WorkoutAppState) {
    let handle = workout_state.lock().await.running.take();
    if let Some(handle) = handle {
        log::info!(target: &LOGGER_TARGET, "Stopping the workout, the trainer is replaced.");
        handle.stop().await;
    }
}

async fn select_blocks(
    workout_state: &WorkoutAppState,
    blocks: Vec<Block>,
) -> Result<(), WorkoutError> {
    let mut state = workout_state.lock().await;
    if state.active().is_some() {
        return Err(WorkoutError::AlreadyRunning);
    }
    state.blocks = blocks;
    Ok(())
}

/**
 * Starts the runner with the trainer's target sink (None if there is no trainer), and a task
 * that sends on `finished` when all segments are done (not when the workout is stopped).
 */
async fn start(
    workout_state: &WorkoutAppState,
    ftp: u16,
    sink: Option<Arc<dyn TargetSink>>,
    finished: Sender<()>,
) -> AppResult<()> {
    if ftp == 0 {
        return Err(WorkoutError::InvalidFtp.into());
    }

    let mut state = workout_state.lock().await;
    if state.active().is_some() {
        return Err(WorkoutError::AlreadyRunning.into());
    } else if state.blocks.is_empty() {
        return Err(WorkoutError::NoWorkoutSelected.into());
    }
    let sink = sink.ok_or(AppError::NoTrainer)?;

    log::debug!(target: &LOGGER_TARGET, "Starting workout with an FTP of {ftp} W.");
    let handle = WorkoutHandle::start(WorkoutPlan::new(&state.blocks, ftp), sink);
    tokio::spawn(report_finished(handle.status(), finished));
    state.running = Some(handle);
    Ok(())
}

/**
 * Sends a command to the running workout without waiting. A full channel means the runner
 * has unprocessed commands already, so this one is dropped.
 */
async fn send_command(
    workout_state: &WorkoutAppState,
    command: Command,
) -> Result<(), WorkoutError> {
    let commands = workout_state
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

async fn stop(workout_state: &WorkoutAppState) -> Result<(), WorkoutError> {
    let handle = {
        let mut state = workout_state.lock().await;
        state.active().ok_or(WorkoutError::NotRunning)?;
        state.running.take()
    };
    if let Some(handle) = handle {
        handle.stop().await;
    }
    Ok(())
}

/**
 * The per-workout task: sends on `finished` once the workout is Finished. The status is
 * terminal before that, so the workout no longer counts as active when the frontend hears it.
 * Ends on a terminal phase, or when the runner is gone.
 */
async fn report_finished(mut status: watch::Receiver<WorkoutStatus>, finished: Sender<()>) {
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
        if status.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::mpsc;
    use tokio::time::{sleep, timeout};

    use super::*;
    use crate::ride::target::Target;

    #[tokio::test(start_paused = true)]
    async fn finished_message_comes_after_the_workout_ended() {
        guard(async {
            let state = selected(vec![steady(2)]).await;
            let (finished, mut finished_rx) = mpsc::channel(1);

            start(&state, 200, Some(sink()), finished).await.unwrap();
            finished_rx.recv().await.unwrap();

            assert!(state.lock().await.active().is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn stop_takes_the_workout_out_and_sends_no_finished_message() {
        guard(async {
            let state = selected(vec![steady(60)]).await;
            let (finished, mut finished_rx) = mpsc::channel(1);
            start(&state, 200, Some(sink()), finished).await.unwrap();

            stop(&state).await.unwrap();
            sleep(Duration::from_secs(120)).await;

            assert!(state.lock().await.running.is_none());
            assert!(finished_rx.try_recv().is_err());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn starting_while_active_is_rejected() {
        guard(async {
            let state = selected(vec![steady(60)]).await;
            start(&state, 200, Some(sink()), mpsc::channel(1).0)
                .await
                .unwrap();

            let result = start(&state, 200, Some(sink()), mpsc::channel(1).0).await;

            assert!(matches!(
                result,
                Err(AppError::Workout(WorkoutError::AlreadyRunning))
            ));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn commands_without_a_workout_are_rejected() {
        guard(async {
            let state = WorkoutAppState::default();

            assert!(matches!(
                send_command(&state, Command::Pause).await,
                Err(WorkoutError::NotRunning)
            ));
            assert!(matches!(stop(&state).await, Err(WorkoutError::NotRunning)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn many_presses_never_block() {
        guard(async {
            let state = selected(vec![steady(600)]).await;
            start(&state, 200, Some(sink()), mpsc::channel(1).0)
                .await
                .unwrap();
            let status = state.lock().await.running.as_ref().unwrap().status();

            timeout(Duration::from_secs(1), async {
                for i in 0..100 {
                    let command = if i % 2 == 0 {
                        Command::Pause
                    } else {
                        Command::Resume
                    };
                    send_command(&state, command).await.unwrap();
                }
            })
            .await
            .expect("a press blocked");
            sleep(Duration::from_millis(1)).await;
            assert_eq!(status.borrow().phase, Phase::Running);

            send_command(&state, Command::Pause).await.unwrap();
            sleep(Duration::from_millis(1)).await;
            assert_eq!(status.borrow().phase, Phase::Paused);
        })
        .await;
    }

    #[derive(Debug)]
    struct NullSink;

    impl TargetSink for NullSink {
        fn set(&self, _target: Target) {}
    }

    fn sink() -> Arc<dyn TargetSink> {
        Arc::new(NullSink)
    }

    async fn selected(blocks: Vec<Block>) -> WorkoutAppState {
        let state = WorkoutAppState::default();
        select_blocks(&state, blocks).await.unwrap();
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
