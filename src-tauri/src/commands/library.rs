use std::path::Path;

use tauri::State;
use velo_store::workout_library::{WorkoutId, WorkoutLibrary};

use crate::{
    app::{error::AppResult, session},
    ipc::library::{SelectedWorkout, WorkoutDetail, WorkoutSummary},
    ride::workout::WorkoutState,
};

/**
 * Adds a workout file to the library. A file imported before isn't added again; the workout
 * that is already there comes back.
 */
#[tauri::command(async)]
pub async fn import_workout(
    file: &Path,
    library: State<'_, WorkoutLibrary>,
) -> AppResult<WorkoutSummary> {
    let entry = session::import_workout(file, &library).await?;
    Ok(entry.into())
}

/**
 * Every workout in the library, by name.
 */
#[tauri::command(async)]
pub async fn list_workouts(library: State<'_, WorkoutLibrary>) -> AppResult<Vec<WorkoutSummary>> {
    let entries = library.list().await?;
    Ok(entries.into_iter().map(WorkoutSummary::from).collect())
}

/**
 * A library workout with its blocks. Unlike `select_workout`, it changes nothing.
 */
#[tauri::command(async)]
pub async fn get_workout(id: i64, library: State<'_, WorkoutLibrary>) -> AppResult<WorkoutDetail> {
    let workout = library.get(WorkoutId(id)).await?;
    Ok(workout.into())
}

/**
 * Renames a library workout, and with it its plans and completed workouts.
 */
#[tauri::command(async)]
pub async fn rename_workout(
    id: i64,
    name: String,
    library: State<'_, WorkoutLibrary>,
) -> AppResult<WorkoutSummary> {
    let entry = library.rename(WorkoutId(id), &name).await?;
    Ok(entry.into())
}

/**
 * Makes a library workout the one `start_workout` runs, and returns it with its blocks.
 */
#[tauri::command(async)]
pub async fn select_workout(
    id: i64,
    library: State<'_, WorkoutLibrary>,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<SelectedWorkout> {
    let workout = session::select_workout(WorkoutId(id), &library, &workout_state).await?;
    Ok(workout.into())
}

/**
 * Removes a workout from the library. A selected or running workout goes on as it is; its
 * plans and completed workouts stay, without a name.
 */
#[tauri::command(async)]
pub async fn delete_workout(id: i64, library: State<'_, WorkoutLibrary>) -> AppResult<()> {
    library.delete(WorkoutId(id)).await?;
    Ok(())
}
