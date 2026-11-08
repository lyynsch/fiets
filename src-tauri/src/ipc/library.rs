use serde::Serialize;
use velo_store::workout_library::{LibraryEntry, LibraryWorkout};

use super::workout::BlockDto;
use crate::ride::workout::Selection;

/**
 * A workout in the library, for the list. `WorkoutSummary` in
 * src/workout/workoutLibrary.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutSummary {
    pub id: i64,
    pub name: String,
    /** The whole workout, its blocks back to back */
    pub duration_ms: u64,
    /** Unix ms */
    pub imported_at: i64,
}

/**
 * The workout the next start runs, with its blocks (`select_workout`, `select_planned_workout`,
 * `get_selected_workout`). `SelectedWorkout` in src/workout/workoutLibrary.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedWorkout {
    /** The library workout's id */
    pub id: Option<i64>,
    /** The plan it is ridden for, if any */
    pub planned_workout_id: Option<i64>,
    pub name: String,
    pub blocks: Vec<BlockDto>,
}

/**
 * A library workout with its blocks, to look at without selecting it. `WorkoutDetail` in
 * src/workout/workoutLibrary.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutDetail {
    pub id: i64,
    pub name: String,
    /** The whole workout, its blocks back to back */
    pub duration_ms: u64,
    pub blocks: Vec<BlockDto>,
}

impl From<LibraryEntry> for WorkoutSummary {
    fn from(entry: LibraryEntry) -> WorkoutSummary {
        WorkoutSummary {
            id: entry.id.0,
            name: entry.name,
            duration_ms: entry.duration_ms,
            imported_at: entry.imported_at,
        }
    }
}

impl From<&Selection> for SelectedWorkout {
    fn from(selection: &Selection) -> SelectedWorkout {
        SelectedWorkout {
            id: selection.library_id,
            planned_workout_id: selection.planned_id,
            name: selection.workout.name.clone(),
            blocks: selection
                .workout
                .blocks
                .iter()
                .map(BlockDto::from)
                .collect(),
        }
    }
}

impl From<LibraryWorkout> for WorkoutDetail {
    fn from(workout: LibraryWorkout) -> WorkoutDetail {
        WorkoutDetail {
            id: workout.entry.id.0,
            name: workout.entry.name,
            duration_ms: workout.entry.duration_ms,
            blocks: workout.blocks.iter().map(BlockDto::from).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use velo_workout::workout_parser::{Block, Workout};

    use super::*;

    #[test]
    fn a_summary_is_camel_case() {
        let summary = WorkoutSummary {
            id: 3,
            name: "Sweet spot".into(),
            duration_ms: 3_150_000,
            imported_at: 1_761_475_200_000,
        };

        assert_eq!(
            serde_json::to_value(summary).unwrap(),
            serde_json::json!({
                "id": 3,
                "name": "Sweet spot",
                "durationMs": 3_150_000,
                "importedAt": 1_761_475_200_000_i64
            })
        );
    }

    #[test]
    fn a_selected_workout_has_its_blocks_as_the_frontend_reads_them() {
        let selected = SelectedWorkout::from(&Selection {
            library_id: Some(3),
            planned_id: Some(4),
            workout: Workout {
                name: "Short".into(),
                blocks: vec![Block::FreeRide {
                    duration_ms: 60_000,
                    cadence: None,
                }],
            },
        });

        assert_eq!(
            serde_json::to_value(selected).unwrap(),
            serde_json::json!({
                "id": 3,
                "plannedWorkoutId": 4,
                "name": "Short",
                "blocks": [{ "type": "freeRide", "duration_ms": 60_000, "cadence": null }]
            })
        );
    }

    #[test]
    fn a_detail_has_the_duration_and_the_blocks() {
        let detail = WorkoutDetail {
            id: 3,
            name: "Short".into(),
            duration_ms: 60_000,
            blocks: vec![BlockDto::from(&Block::FreeRide {
                duration_ms: 60_000,
                cadence: None,
            })],
        };

        assert_eq!(
            serde_json::to_value(detail).unwrap(),
            serde_json::json!({
                "id": 3,
                "name": "Short",
                "durationMs": 60_000,
                "blocks": [{ "type": "freeRide", "duration_ms": 60_000, "cadence": null }]
            })
        );
    }
}
