use tauri::State;
use velo_store::workout_history::{CompletedWorkoutId, WorkoutHistory};

use crate::{
    app::error::AppResult,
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
