use std::path::Path;

use tauri::State;
use velo_workout::{
    intensity::Intensity,
    runner::Command,
    workout_parser::{Block, WorkoutParser},
};

use crate::{
    app::{error::AppResult, session, state::Slot},
    ride::{
        trainer::Trainer,
        workout::{WorkoutProgress, WorkoutState},
    },
};

const LOGGER_TARGET: &str = "WorkoutCommands";

/**
 * Parse a selected workout file
 */
#[tauri::command(async)]
pub async fn parse_workout(
    file: &Path,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<Vec<Block>> {
    log::debug!(target: &LOGGER_TARGET, "Selected workout file path {}", file.display());

    let blocks = WorkoutParser::new().parse(file).inspect_err(|e| {
        log::debug!(target: &LOGGER_TARGET, "Failed to parse workout file: {e}");
    })?;

    workout_state.select(blocks.clone()).await?;
    Ok(blocks)
}

/**
 * Starts a workout with the previously parsed workout file and the given ftp
 */
#[tauri::command(async)]
pub async fn start_workout(
    base_ftp: u16,
    workout_state: State<'_, WorkoutState>,
    trainer: State<'_, Slot<Trainer>>,
) -> AppResult<()> {
    session::start_workout(base_ftp, &workout_state, &trainer).await
}

/**
 * Stops a workout
 */
#[tauri::command(async)]
pub async fn stop_workout(workout_state: State<'_, WorkoutState>) -> AppResult<()> {
    workout_state.stop().await?;
    Ok(())
}

#[tauri::command(async)]
pub async fn pause_workout(workout_state: State<'_, WorkoutState>) -> AppResult<()> {
    workout_state.send_command(Command::Pause).await?;
    Ok(())
}

#[tauri::command(async)]
pub async fn resume_workout(workout_state: State<'_, WorkoutState>) -> AppResult<()> {
    workout_state.send_command(Command::Resume).await?;
    Ok(())
}

/**
 * Makes the running workout harder or easier: `intensity` adjusts each power target from now
 * on.
 */
#[tauri::command(async)]
pub async fn set_workout_intensity(
    intensity: Intensity,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<()> {
    workout_state.set_intensity(intensity).await?;
    Ok(())
}

/**
 * The latest workout's progress, None before the first one. WORKOUT_STATUS sends each change.
 */
#[tauri::command(async)]
pub async fn get_workout_status(
    workout_state: State<'_, WorkoutState>,
) -> AppResult<Option<WorkoutProgress>> {
    Ok(workout_state.progress())
}
