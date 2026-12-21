use fiets_store::planned_workouts::{PlannedWorkoutId, PlannedWorkouts};
use fiets_store::workout_library::{WorkoutId, WorkoutLibrary};
use fiets_workout::recipes::catalog;
use tauri::State;

use crate::{
    app::{error::AppResult, intervals::IntervalsService, session},
    ipc::{
        built_in::BuiltInWorkoutDto,
        library::{SelectedWorkout, WorkoutDetail, WorkoutSummary},
        plan::PlannedWorkoutDto,
    },
    ride::workout::WorkoutState,
};

/**
 * Every built-in workout, easiest zone first, each made at the length it is offered at first.
 */
#[tauri::command(async)]
pub async fn list_built_in_workouts() -> AppResult<Vec<BuiltInWorkoutDto>> {
    catalog()
        .iter()
        .map(|recipe| {
            let made = session::make_built_in(recipe.id, None)?;
            Ok(BuiltInWorkoutDto::from(&made))
        })
        .collect()
}

/**
 * A built-in workout made `minutes` long: a length in its range makes a new workout for it,
 * the same every time. Changes nothing.
 */
#[tauri::command(async)]
pub async fn get_built_in_workout(
    built_in_id: String,
    minutes: u32,
) -> AppResult<BuiltInWorkoutDto> {
    let made = session::make_built_in(&built_in_id, Some(minutes))?;
    Ok(BuiltInWorkoutDto::from(&made))
}

/**
 * Makes a built-in workout `minutes` long the one `start_workout` runs, without adding it to the
 * library, and returns it with its blocks.
 */
#[tauri::command(async)]
pub async fn select_built_in_workout(
    built_in_id: String,
    minutes: u32,
    library: State<'_, WorkoutLibrary>,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<SelectedWorkout> {
    let selection =
        session::select_built_in(&built_in_id, minutes, &library, &workout_state).await?;
    Ok(SelectedWorkout::from(&selection))
}

/**
 * Adds a built-in workout `minutes` long to the library. Its length can be changed there later
 * (`set_workout_length`), until its blocks are changed in the editor.
 */
#[tauri::command(async)]
pub async fn save_built_in_workout(
    built_in_id: String,
    minutes: u32,
    library: State<'_, WorkoutLibrary>,
) -> AppResult<WorkoutSummary> {
    let entry = session::save_built_in(&built_in_id, minutes, &library).await?;
    Ok(entry.into())
}

/**
 * Plans a built-in workout `minutes` long for `planned_for` (unix ms), with an optional note.
 * The workout is the plan's own, outside the library.
 */
#[tauri::command(async)]
pub async fn plan_built_in_workout(
    built_in_id: String,
    minutes: u32,
    planned_for: i64,
    note: Option<String>,
    plans: State<'_, PlannedWorkouts>,
    intervals: State<'_, IntervalsService>,
) -> AppResult<PlannedWorkoutDto> {
    let plan =
        session::plan_built_in(&built_in_id, minutes, planned_for, note.as_deref(), &plans).await?;
    intervals.sync_soon();
    Ok(plan.into())
}

/**
 * Makes a library workout from a built-in one again, `minutes` long; its name and labels stay,
 * its plans ride the new blocks. One whose blocks were changed in the editor is refused.
 */
#[tauri::command(async)]
pub async fn set_workout_length(
    id: i64,
    minutes: u32,
    library: State<'_, WorkoutLibrary>,
    intervals: State<'_, IntervalsService>,
) -> AppResult<WorkoutDetail> {
    let workout = session::change_workout_length(WorkoutId(id), minutes, &library).await?;
    // Its plans on intervals.icu get the new blocks.
    intervals.sync_soon();
    Ok(workout.into())
}

/**
 * Makes a plan's workout from a built-in one again, `minutes` long. The plan's own workout
 * changes; a library workout stays as it is and the plan gets its own at the new length.
 */
#[tauri::command(async)]
pub async fn set_planned_workout_length(
    id: i64,
    minutes: u32,
    plans: State<'_, PlannedWorkouts>,
    intervals: State<'_, IntervalsService>,
) -> AppResult<PlannedWorkoutDto> {
    let plan = session::change_plan_length(PlannedWorkoutId(id), minutes, &plans).await?;
    intervals.sync_soon();
    Ok(plan.into())
}
