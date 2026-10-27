use tauri::State;
use velo_store::recording_journal::WorkoutJournal;
use velo_workout::{intensity::Intensity, runner::Command};

use crate::{
    app::{error::AppResult, session, state::Slot},
    ride::{
        recording_dto::LiveRecording,
        recordings::Recordings,
        trainer::Trainer,
        workout::{WorkoutProgress, WorkoutState},
    },
};

/**
 * Starts the selected workout (`select_workout`) with the given FTP, and records it
 */
#[tauri::command(async)]
pub async fn start_workout(
    base_ftp: u16,
    workout_state: State<'_, WorkoutState>,
    trainer: State<'_, Slot<Trainer>>,
    recordings: State<'_, Recordings<WorkoutJournal>>,
) -> AppResult<()> {
    session::start_workout(base_ftp, &workout_state, &trainer, &recordings).await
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

/**
 * The running workout's recording so far, None when no workout is recording. RECORDING_UPDATE
 * sends each event after `lastSeq`.
 */
#[tauri::command(async)]
pub async fn get_live_recording(
    recordings: State<'_, Recordings<WorkoutJournal>>,
) -> AppResult<Option<LiveRecording>> {
    let snapshot = recordings.live_recording().await;
    Ok(snapshot.map(LiveRecording::from))
}
