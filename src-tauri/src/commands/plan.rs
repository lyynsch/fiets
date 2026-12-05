use tauri::State;
use fliets_store::planned_workouts::{PlannedWorkoutId, PlannedWorkouts};
use fliets_store::workout_library::{WorkoutId, WorkoutLibrary};

use crate::{
    app::{error::AppResult, intervals::IntervalsService, session},
    ipc::{library::SelectedWorkout, plan::PlannedWorkoutDto},
    ride::workout::WorkoutState,
};

/**
 * Plans a library workout for `planned_for` (unix ms), with an optional note.
 */
#[tauri::command(async)]
pub async fn plan_workout(
    workout_id: i64,
    planned_for: i64,
    note: Option<String>,
    plans: State<'_, PlannedWorkouts>,
    intervals: State<'_, IntervalsService>,
) -> AppResult<PlannedWorkoutDto> {
    let plan = plans
        .plan(WorkoutId(workout_id), planned_for, note.as_deref())
        .await?;
    intervals.sync_soon();
    Ok(plan.into())
}

/**
 * The plans from `from` up to `to` (unix ms, `to` excluded), the earliest first, each with the
 * completed workouts ridden for it.
 */
#[tauri::command(async)]
pub async fn list_planned_workouts(
    from: i64,
    to: i64,
    plans: State<'_, PlannedWorkouts>,
) -> AppResult<Vec<PlannedWorkoutDto>> {
    let plans = plans.list(from, to).await?;
    Ok(plans.into_iter().map(PlannedWorkoutDto::from).collect())
}

/**
 * Moves a plan to `planned_for` (unix ms).
 */
#[tauri::command(async)]
pub async fn reschedule_planned_workout(
    id: i64,
    planned_for: i64,
    plans: State<'_, PlannedWorkouts>,
    intervals: State<'_, IntervalsService>,
) -> AppResult<PlannedWorkoutDto> {
    let plan = plans.reschedule(PlannedWorkoutId(id), planned_for).await?;
    intervals.sync_soon();
    Ok(plan.into())
}

/**
 * Replaces a plan's note. Null, or spaces only, removes it.
 */
#[tauri::command(async)]
pub async fn set_planned_workout_note(
    id: i64,
    note: Option<String>,
    plans: State<'_, PlannedWorkouts>,
) -> AppResult<PlannedWorkoutDto> {
    let plan = plans
        .set_note(PlannedWorkoutId(id), note.as_deref())
        .await?;
    Ok(plan.into())
}

/**
 * Removes a plan. The completed workouts ridden for it stay in the history. A plan from or on
 * intervals.icu is deleted there too.
 */
#[tauri::command(async)]
pub async fn delete_planned_workout(
    id: i64,
    plans: State<'_, PlannedWorkouts>,
    intervals: State<'_, IntervalsService>,
) -> AppResult<()> {
    plans.delete(PlannedWorkoutId(id)).await?;
    intervals.sync_soon();
    Ok(())
}

/**
 * Makes a plan's workout the one `start_workout` runs, ridden for the plan, and returns it with
 * its blocks.
 */
#[tauri::command(async)]
pub async fn select_planned_workout(
    id: i64,
    plans: State<'_, PlannedWorkouts>,
    library: State<'_, WorkoutLibrary>,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<SelectedWorkout> {
    let selection =
        session::select_planned_workout(PlannedWorkoutId(id), &plans, &library, &workout_state)
            .await?;
    Ok(SelectedWorkout::from(&selection))
}
