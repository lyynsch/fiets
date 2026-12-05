use fliets_store::workout_history::{CompletedWorkoutId, WorkoutHistory};
use fliets_workout::recorder::RecordingId;
use tauri::State;

use crate::{
    app::{error::AppResult, recovered_rides::RecoveredRides},
    ipc::history::{CompletedWorkoutDetail, CompletedWorkoutSummary},
};

/**
 * The completed workouts started from `from` up to `to` (unix ms, `to` excluded; either may
 * be left out), the latest first.
 */
#[tauri::command(async)]
pub async fn list_completed_workouts(
    from: Option<i64>,
    to: Option<i64>,
    history: State<'_, WorkoutHistory>,
) -> AppResult<Vec<CompletedWorkoutSummary>> {
    let entries = history.list_between(from, to).await?;
    Ok(entries
        .into_iter()
        .map(CompletedWorkoutSummary::from)
        .collect())
}

/**
 * A completed workout with its series.
 */
#[tauri::command(async)]
pub async fn get_completed_workout(
    id: i64,
    history: State<'_, WorkoutHistory>,
) -> AppResult<CompletedWorkoutDetail> {
    let completed = history.get(CompletedWorkoutId(id)).await?;
    Ok(completed.into())
}

/**
 * The completed workout recorded as `recording_id` (a live recording's `recordingId`), None
 * until its record is saved, which is normally within a second of the workout's end.
 */
#[tauri::command(async)]
pub async fn find_completed_workout(
    recording_id: String,
    history: State<'_, WorkoutHistory>,
) -> AppResult<Option<CompletedWorkoutDetail>> {
    let completed = history
        .find(&RecordingId::from_stored(recording_id))
        .await?;
    Ok(completed.map(CompletedWorkoutDetail::from))
}

/**
 * Removes a completed workout from the history.
 */
#[tauri::command(async)]
pub async fn delete_completed_workout(
    id: i64,
    history: State<'_, WorkoutHistory>,
) -> AppResult<()> {
    history.delete(CompletedWorkoutId(id)).await?;
    Ok(())
}

/**
 * How many rides the recovery at startup brought back, those an earlier run was recording when
 * it ended (closed while the database failed, or killed). Waits for the recovery. Only the
 * first call gets the number, later ones 0, so the rider is told once.
 */
#[tauri::command(async)]
pub async fn take_recovered_rides(recovered: State<'_, RecoveredRides>) -> AppResult<usize> {
    Ok(recovered.take().await)
}
