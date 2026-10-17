use std::path::Path;

use serde::Serialize;
use tauri::State;
use thiserror::Error;
use tokio::sync::Mutex;

use crate::{
    error::{AppError, AppResult},
    ride::trainer::Trainer,
    state::Slot,
    workout::{workout_controller::WorkoutController, workout_parser::WorkoutParser},
    AppErrorChannel,
};

use super::workout_parser::Block;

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
 * The selected workout and, while one runs, its controller
 */
#[derive(Default)]
pub struct WorkoutAppStateInner {
    workout_blocks: Vec<Block>,
    controller: Option<WorkoutController>,
}

pub type WorkoutAppState = Mutex<WorkoutAppStateInner>;

/**
 * Stops the running workout, if any. Its controller drives the current trainer, so this has
 * to happen before the trainer is replaced.
 */
pub async fn stop_running_workout(workout_state: &WorkoutAppState) {
    if let Some(mut controller) = workout_state.lock().await.controller.take() {
        log::info!(target: &LOGGER_TARGET, "Stopping the workout, the trainer is replaced.");
        controller.stop().await;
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

    let mut current_state = workout_state.lock().await;
    if current_state.controller.is_some() {
        return Err(WorkoutError::AlreadyRunning.into());
    }

    let blocks = WorkoutParser::new().parse(file).inspect_err(|e| {
        log::debug!(target: &LOGGER_TARGET, "Failed to parse workout file: {e}");
    })?;

    current_state.workout_blocks = blocks.clone();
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
    app_errors: State<'_, AppErrorChannel>,
) -> AppResult<()> {
    if base_ftp == 0 {
        return Err(WorkoutError::InvalidFtp.into());
    }

    let mut current_state = workout_state.lock().await;
    if current_state.controller.is_some() {
        return Err(WorkoutError::AlreadyRunning.into());
    } else if current_state.workout_blocks.is_empty() {
        return Err(WorkoutError::NoWorkoutSelected.into());
    }

    let trainer = trainer.get().await.ok_or(AppError::NoTrainer)?;

    log::debug!(target: &LOGGER_TARGET, "Starting workout with an FTP of {base_ftp} W.");

    let mut workout_controller =
        WorkoutController::new(trainer.ride_controller, app_errors.sender.clone());
    workout_controller
        .start(current_state.workout_blocks.clone(), base_ftp)
        .await;
    current_state.controller = Some(workout_controller);
    Ok(())
}

/**
 * Stops a workout
 */
#[tauri::command(async)]
pub async fn stop_workout(workout_state: State<'_, WorkoutAppState>) -> AppResult<()> {
    let mut current_state = workout_state.lock().await;
    let mut controller = current_state
        .controller
        .take()
        .ok_or(WorkoutError::NotRunning)?;

    controller.stop().await;
    Ok(())
}

#[tauri::command(async)]
pub async fn pause_workout(workout_state: State<'_, WorkoutAppState>) -> AppResult<()> {
    let mut current_state = workout_state.lock().await;
    let controller = current_state
        .controller
        .as_mut()
        .ok_or(WorkoutError::NotRunning)?;

    controller.pause().await;
    Ok(())
}

#[tauri::command(async)]
pub async fn resume_workout(workout_state: State<'_, WorkoutAppState>) -> AppResult<()> {
    let mut current_state = workout_state.lock().await;
    let controller = current_state
        .controller
        .as_mut()
        .ok_or(WorkoutError::NotRunning)?;

    controller.resume().await;
    Ok(())
}
