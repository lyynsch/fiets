use std::time::Duration;

use fiets_store::recording_journal::WorkoutJournal;
use fiets_workout::runner::Command;
use tauri::State;

use crate::{
    app::{error::AppResult, session, state::Slot},
    ipc::{
        library::SelectedWorkout,
        recording::LiveRecording,
        workout::{IntensityDto, StepOffsetDto, WorkoutProgressDto},
    },
    ride::{recordings::Recordings, trainer::Trainer, workout::WorkoutState},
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
    intensity: IntensityDto,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<()> {
    workout_state.set_intensity(intensity.into()).await?;
    Ok(())
}

/**
 * Skips the rest of the interval that starts at `step_start_ms` in the workout and goes on with
 * the next one. Does nothing when that interval isn't the one being ridden, or is the last, or
 * within a second of the last skip (a double tap).
 */
#[tauri::command(async)]
pub async fn skip_workout_step(
    step_start_ms: u64,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<()> {
    let from = Duration::from_millis(step_start_ms);
    workout_state
        .send_command(Command::SkipStep { from })
        .await?;
    Ok(())
}

/**
 * Makes only the interval that starts at `step_start_ms` harder or easier: `offset` is W on top
 * of the intensity, or percentage points of a resistance. Does nothing when that interval isn't
 * the one being ridden.
 */
#[tauri::command(async)]
pub async fn set_workout_step_offset(
    step_start_ms: u64,
    offset: StepOffsetDto,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<()> {
    let step = Duration::from_millis(step_start_ms);
    workout_state
        .send_command(Command::SetStepOffset {
            step,
            offset: offset.into(),
        })
        .await?;
    Ok(())
}

/**
 * Turns ERG off for the interval that starts at `step_start_ms`: the trainer holds `resistance`
 * (% of its range) instead of the power. Null turns ERG on again, as the next interval does.
 * Does nothing when that interval isn't the one being ridden, or has no power target.
 */
#[tauri::command(async)]
pub async fn set_workout_erg_off(
    step_start_ms: u64,
    resistance: Option<u8>,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<()> {
    let step = Duration::from_millis(step_start_ms);
    workout_state
        .send_command(Command::SetErgOff { step, resistance })
        .await?;
    Ok(())
}

/**
 * Makes the interval that starts at `step_start_ms` longer by `by_ms`, at its target now. Does
 * nothing when that interval isn't the one being ridden, or the workout would get longer than a
 * day.
 */
#[tauri::command(async)]
pub async fn extend_workout_step(
    step_start_ms: u64,
    by_ms: u64,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<()> {
    let step = Duration::from_millis(step_start_ms);
    let by = Duration::from_millis(by_ms);
    workout_state
        .send_command(Command::ExtendStep { step, by })
        .await?;
    Ok(())
}

/**
 * Holds the interval that starts at `step_start_ms`: it goes on, the time left in it standing
 * still, until `held` is false or it is skipped. Does nothing when that interval isn't the one
 * being ridden.
 */
#[tauri::command(async)]
pub async fn set_workout_step_held(
    step_start_ms: u64,
    held: bool,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<()> {
    let step = Duration::from_millis(step_start_ms);
    workout_state
        .send_command(Command::SetHold { step, held })
        .await?;
    Ok(())
}

/**
 * Adds the interval that starts at `step_start_ms` once more, as planned: with its recovery
 * after that, or a repeat group's blocks after the group's run; an interval outside a repeat
 * right after itself. `repeatMs` of the progress is how long that takes. Does nothing when that
 * interval isn't the one being ridden, or the workout would get longer than a day.
 */
#[tauri::command(async)]
pub async fn repeat_workout_step(
    step_start_ms: u64,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<()> {
    let step = Duration::from_millis(step_start_ms);
    workout_state
        .send_command(Command::RepeatStep { step })
        .await?;
    Ok(())
}

/**
 * The workout the next start runs, None before one is selected. While a workout is running,
 * the one being ridden.
 */
#[tauri::command(async)]
pub async fn get_selected_workout(
    workout_state: State<'_, WorkoutState>,
) -> AppResult<Option<SelectedWorkout>> {
    Ok(workout_state
        .selected()
        .await
        .as_ref()
        .map(SelectedWorkout::from))
}

/**
 * The latest workout's progress, None before the first one. WORKOUT_STATUS sends each change.
 */
#[tauri::command(async)]
pub async fn get_workout_status(
    workout_state: State<'_, WorkoutState>,
) -> AppResult<Option<WorkoutProgressDto>> {
    Ok(workout_state
        .progress()
        .as_ref()
        .map(WorkoutProgressDto::from))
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
