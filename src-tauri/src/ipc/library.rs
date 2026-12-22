use serde::{Deserialize, Serialize};
use fiets_store::workout_library::{LibraryEntry, LibraryWorkout, WorkoutCategory};

use super::built_in::BuiltInLinkDto;
use super::workout::{BlockDto, CueDto};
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
    pub category: Option<WorkoutCategoryDto>,
    /** By name */
    pub tags: Vec<String>,
    /** The built-in workout it was made from, its length changeable; null: none */
    pub built_in: Option<BuiltInLinkDto>,
}

/**
 * `WorkoutCategory`, both ways (`create_workout` and `update_workout` take it).
 * `WorkoutCategory` in src/workout/workoutLibrary.models.ts.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkoutCategoryDto {
    Recovery,
    Endurance,
    Tempo,
    SweetSpot,
    Threshold,
    Vo2Max,
    Anaerobic,
    Sprint,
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
    /** In time order */
    pub cues: Vec<CueDto>,
}

/**
 * A library workout with its blocks and cues, to look at without selecting it.
 * `WorkoutDetail` in src/workout/workoutLibrary.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutDetail {
    pub id: i64,
    pub name: String,
    /** The whole workout, its blocks back to back */
    pub duration_ms: u64,
    pub category: Option<WorkoutCategoryDto>,
    /** By name */
    pub tags: Vec<String>,
    /** The built-in workout it was made from, its length changeable; null: none */
    pub built_in: Option<BuiltInLinkDto>,
    pub blocks: Vec<BlockDto>,
    /** In time order */
    pub cues: Vec<CueDto>,
}

impl From<WorkoutCategory> for WorkoutCategoryDto {
    fn from(category: WorkoutCategory) -> WorkoutCategoryDto {
        match category {
            WorkoutCategory::Recovery => WorkoutCategoryDto::Recovery,
            WorkoutCategory::Endurance => WorkoutCategoryDto::Endurance,
            WorkoutCategory::Tempo => WorkoutCategoryDto::Tempo,
            WorkoutCategory::SweetSpot => WorkoutCategoryDto::SweetSpot,
            WorkoutCategory::Threshold => WorkoutCategoryDto::Threshold,
            WorkoutCategory::Vo2Max => WorkoutCategoryDto::Vo2Max,
            WorkoutCategory::Anaerobic => WorkoutCategoryDto::Anaerobic,
            WorkoutCategory::Sprint => WorkoutCategoryDto::Sprint,
        }
    }
}

impl From<WorkoutCategoryDto> for WorkoutCategory {
    fn from(category: WorkoutCategoryDto) -> WorkoutCategory {
        match category {
            WorkoutCategoryDto::Recovery => WorkoutCategory::Recovery,
            WorkoutCategoryDto::Endurance => WorkoutCategory::Endurance,
            WorkoutCategoryDto::Tempo => WorkoutCategory::Tempo,
            WorkoutCategoryDto::SweetSpot => WorkoutCategory::SweetSpot,
            WorkoutCategoryDto::Threshold => WorkoutCategory::Threshold,
            WorkoutCategoryDto::Vo2Max => WorkoutCategory::Vo2Max,
            WorkoutCategoryDto::Anaerobic => WorkoutCategory::Anaerobic,
            WorkoutCategoryDto::Sprint => WorkoutCategory::Sprint,
        }
    }
}

impl From<LibraryEntry> for WorkoutSummary {
    fn from(entry: LibraryEntry) -> WorkoutSummary {
        WorkoutSummary {
            id: entry.id.0,
            name: entry.name,
            duration_ms: entry.duration_ms,
            imported_at: entry.imported_at,
            category: entry.labels.category.map(Into::into),
            tags: entry.labels.tags,
            built_in: BuiltInLinkDto::of(entry.recipe),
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
            cues: selection.workout.cues.iter().map(CueDto::from).collect(),
        }
    }
}

impl From<LibraryWorkout> for WorkoutDetail {
    fn from(workout: LibraryWorkout) -> WorkoutDetail {
        WorkoutDetail {
            id: workout.entry.id.0,
            name: workout.entry.name,
            duration_ms: workout.entry.duration_ms,
            category: workout.entry.labels.category.map(Into::into),
            tags: workout.entry.labels.tags,
            built_in: BuiltInLinkDto::of(workout.entry.recipe),
            blocks: workout.blocks.iter().map(BlockDto::from).collect(),
            cues: workout.cues.iter().map(CueDto::from).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use fiets_workout::workout_parser::{Block, Workout};

    use super::*;

    #[test]
    fn a_summary_is_camel_case() {
        let summary = WorkoutSummary {
            id: 3,
            name: "Sweet spot".into(),
            duration_ms: 3_150_000,
            imported_at: 1_761_475_200_000,
            category: Some(WorkoutCategoryDto::SweetSpot),
            tags: vec!["indoor".into()],
            built_in: None,
        };

        assert_eq!(
            serde_json::to_value(summary).unwrap(),
            serde_json::json!({
                "id": 3,
                "name": "Sweet spot",
                "durationMs": 3_150_000,
                "importedAt": 1_761_475_200_000_i64,
                "category": "sweetSpot",
                "tags": ["indoor"],
                "builtIn": null
            })
        );
    }

    #[test]
    fn categories_are_camel_case_both_ways() {
        for (category, wire) in [
            (WorkoutCategoryDto::Recovery, "recovery"),
            (WorkoutCategoryDto::Endurance, "endurance"),
            (WorkoutCategoryDto::Tempo, "tempo"),
            (WorkoutCategoryDto::SweetSpot, "sweetSpot"),
            (WorkoutCategoryDto::Threshold, "threshold"),
            (WorkoutCategoryDto::Vo2Max, "vo2Max"),
            (WorkoutCategoryDto::Anaerobic, "anaerobic"),
            (WorkoutCategoryDto::Sprint, "sprint"),
        ] {
            assert_eq!(serde_json::to_value(category).unwrap(), wire);
            assert_eq!(
                serde_json::from_value::<WorkoutCategoryDto>(wire.into()).unwrap(),
                category
            );
            assert_eq!(
                WorkoutCategoryDto::from(WorkoutCategory::from(category)),
                category
            );
        }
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
                cues: vec![],
            },
        });

        assert_eq!(
            serde_json::to_value(selected).unwrap(),
            serde_json::json!({
                "id": 3,
                "plannedWorkoutId": 4,
                "name": "Short",
                "blocks": [{ "type": "freeRide", "duration_ms": 60_000, "cadence": null }],
                "cues": []
            })
        );
    }

    #[test]
    fn a_detail_has_the_duration_and_the_blocks() {
        let detail = WorkoutDetail {
            id: 3,
            name: "Short".into(),
            duration_ms: 60_000,
            category: None,
            tags: vec![],
            built_in: None,
            blocks: vec![BlockDto::from(&Block::FreeRide {
                duration_ms: 60_000,
                cadence: None,
            })],
            cues: vec![CueDto {
                block: 0,
                offset_ms: 1_000,
                message: "Go".into(),
                duration_ms: None,
            }],
        };

        assert_eq!(
            serde_json::to_value(detail).unwrap(),
            serde_json::json!({
                "id": 3,
                "name": "Short",
                "durationMs": 60_000,
                "category": null,
                "tags": [],
                "builtIn": null,
                "blocks": [{ "type": "freeRide", "duration_ms": 60_000, "cadence": null }],
                "cues": [{ "block": 0, "offsetMs": 1_000, "message": "Go", "durationMs": null }]
            })
        );
    }
}
