use fiets_store::planned_workouts::PlannedWorkout;
use serde::Serialize;

use super::built_in::BuiltInLinkDto;
use super::history::CompletedWorkoutSummary;

/**
 * A planned workout with the completed workouts ridden for it. `PlannedWorkout` in
 * src/plan/plan.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedWorkoutDto {
    pub id: i64,
    /** Unix ms */
    pub planned_for: i64,
    /** The library workout, null once it is deleted */
    pub workout_id: Option<i64>,
    /** The library workout's name, null once it is deleted */
    pub workout_name: Option<String>,
    /** False for the plan's own copy of an intervals.icu workout, and once it is deleted */
    pub workout_in_library: bool,
    /** The built-in workout its workout was made from, its length changeable; null: none */
    pub workout_built_in: Option<BuiltInLinkDto>,
    pub note: Option<String>,
    /** Unix ms */
    pub created_at: i64,
    /** The planned workout on intervals.icu it is kept in step with */
    pub intervals_event_id: Option<i64>,
    /** The earliest first */
    pub rides: Vec<CompletedWorkoutSummary>,
}

impl From<PlannedWorkout> for PlannedWorkoutDto {
    fn from(plan: PlannedWorkout) -> PlannedWorkoutDto {
        PlannedWorkoutDto {
            id: plan.id.0,
            planned_for: plan.planned_for,
            workout_id: plan.workout_id.map(|id| id.0),
            workout_name: plan.workout_name,
            workout_in_library: plan.workout_in_library,
            workout_built_in: BuiltInLinkDto::of(plan.workout_recipe),
            note: plan.note,
            created_at: plan.created_at,
            intervals_event_id: plan.intervals_event_id,
            rides: plan
                .rides
                .into_iter()
                .map(CompletedWorkoutSummary::from)
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use fiets_store::planned_workouts::PlannedWorkoutId;
    use fiets_store::workout_history::{CompletedWorkoutId, HistoryEntry, RideLinks};
    use fiets_store::workout_library::WorkoutId;
    use fiets_workout::record::RecordEnd;

    use super::*;

    #[test]
    fn a_plan_is_camel_case_with_its_rides() {
        let plan = PlannedWorkoutDto::from(PlannedWorkout {
            id: PlannedWorkoutId(2),
            planned_for: 1_761_955_200_000,
            workout_id: Some(WorkoutId(3)),
            workout_name: Some("Sweet spot".into()),
            workout_in_library: true,
            workout_recipe: None,
            note: Some("easy legs".into()),
            created_at: 1_761_475_200_000,
            intervals_event_id: Some(42),
            rides: vec![HistoryEntry {
                id: CompletedWorkoutId(5),
                workout_name: Some("Sweet spot".into()),
                started_at: 1_761_955_300_000,
                ended_at: 1_761_955_360_000,
                end: RecordEnd::Finished,
                elapsed_ms: 60_000,
                paused_ms: 0,
                links: RideLinks {
                    workout_id: Some(WorkoutId(3)),
                    planned_workout_id: Some(PlannedWorkoutId(2)),
                },
                upload: None,
                perceived_effort: None,
                recorded_here: true,
            }],
        });

        let json = serde_json::to_value(plan).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "id": 2,
                "plannedFor": 1_761_955_200_000_i64,
                "workoutId": 3,
                "workoutName": "Sweet spot",
                "workoutInLibrary": true,
                "workoutBuiltIn": null,
                "note": "easy legs",
                "createdAt": 1_761_475_200_000_i64,
                "intervalsEventId": 42,
                "rides": [json["rides"][0].clone()],
            })
        );
        assert_eq!(json["rides"][0]["id"], 5);
    }

    #[test]
    fn a_plan_whose_workout_was_deleted_has_nulls() {
        let plan = PlannedWorkoutDto::from(PlannedWorkout {
            id: PlannedWorkoutId(2),
            planned_for: 0,
            workout_id: None,
            workout_name: None,
            workout_in_library: false,
            workout_recipe: None,
            note: None,
            created_at: 0,
            intervals_event_id: None,
            rides: vec![],
        });

        let json = serde_json::to_value(plan).unwrap();

        assert_eq!(json["workoutId"], serde_json::Value::Null);
        assert_eq!(json["workoutName"], serde_json::Value::Null);
        assert_eq!(json["note"], serde_json::Value::Null);
        assert_eq!(json["rides"], serde_json::json!([]));
    }
}
