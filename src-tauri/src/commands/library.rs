use std::path::Path;

use serde::Serialize;
use tauri::State;
use velo_store::workout_library::{LibraryEntry, LibraryWorkout, WorkoutId, WorkoutLibrary};
use velo_workout::workout_parser::Block;

use crate::{
    app::{error::AppResult, session},
    ride::workout::WorkoutState,
};

/**
 * A workout in the library, for the list. `WorkoutSummary` in
 * src/workout/workoutLibrary.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutSummary {
    pub id: i64,
    pub name: String,
    /** Unix ms */
    pub imported_at: i64,
}

/**
 * The workout the next start runs, with its blocks. `SelectedWorkout` in
 * src/workout/workoutLibrary.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedWorkout {
    pub id: i64,
    pub name: String,
    pub blocks: Vec<Block>,
}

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
 * Renames a library workout. Completed workouts keep the name they were ridden under.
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
 * Removes a workout from the library. A selected or running workout goes on as it is.
 */
#[tauri::command(async)]
pub async fn delete_workout(id: i64, library: State<'_, WorkoutLibrary>) -> AppResult<()> {
    library.delete(WorkoutId(id)).await?;
    Ok(())
}

impl From<LibraryEntry> for WorkoutSummary {
    fn from(entry: LibraryEntry) -> WorkoutSummary {
        WorkoutSummary {
            id: entry.id.0,
            name: entry.name,
            imported_at: entry.imported_at,
        }
    }
}

impl From<LibraryWorkout> for SelectedWorkout {
    fn from(workout: LibraryWorkout) -> SelectedWorkout {
        SelectedWorkout {
            id: workout.entry.id.0,
            name: workout.entry.name,
            blocks: workout.blocks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_summary_is_camel_case() {
        let summary = WorkoutSummary {
            id: 3,
            name: "Sweet spot".into(),
            imported_at: 1_761_475_200_000,
        };

        assert_eq!(
            serde_json::to_value(summary).unwrap(),
            serde_json::json!({ "id": 3, "name": "Sweet spot", "importedAt": 1_761_475_200_000_i64 })
        );
    }

    #[test]
    fn a_selected_workout_has_its_blocks_as_the_frontend_reads_them() {
        let selected = SelectedWorkout {
            id: 3,
            name: "Short".into(),
            blocks: vec![Block::FreeRide {
                duration_ms: 60_000,
            }],
        };

        assert_eq!(
            serde_json::to_value(selected).unwrap(),
            serde_json::json!({
                "id": 3,
                "name": "Short",
                "blocks": [{ "type": "freeRide", "duration_ms": 60_000 }]
            })
        );
    }
}
