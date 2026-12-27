use fiets_store::workout_history::CompletedWorkout;
use fiets_store::workout_library::LibraryWorkout;
use fiets_workout::workout_parser::Workout;
use serde::{Deserialize, Serialize};

use super::history::{CompletedWorkoutDetail, CompletedWorkoutSummary};
use super::library::WorkoutDetail;
use super::recording::SkipDto;
use super::workout::{BlockDto, CueDto};

/**
 * How the tables of a data export are written (`export_data` takes it). `ExportFormat` in
 * src/export/export.models.ts.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportFormatDto {
    Csv,
    Json,
    Xml,
}

/** What a data export wrote. `ExportSummary` in src/export/export.models.ts. */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSummaryDto {
    /** Those of plans and rides that aren't in the library included */
    pub workouts: usize,
    pub plans: usize,
    pub rides: usize,
    /** Workouts and recordings this Fiets can't read, left out */
    pub unreadable: usize,
}

/** A workout in the export's `workouts` file */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedWorkout {
    #[serde(flatten)]
    pub workout: WorkoutDetail,
    /** False for one that only a plan or a ride has */
    pub in_library: bool,
    /** Its .zwo file's name in `workouts/`, without the extension */
    pub file: String,
}

/** A ride in the export's `rides` file */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedRideSummary {
    #[serde(flatten)]
    pub ride: CompletedWorkoutSummary,
    /** Its files' name in `rides/`, without the extension; null: its recording isn't here */
    pub file: Option<String>,
}

/** A ride with everything recorded, a file of its own in the export's `rides/` */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedRide {
    #[serde(flatten)]
    pub ride: CompletedWorkoutDetail,
    pub skips: Vec<SkipDto>,
    /** The workout as it was when it was ridden */
    pub ridden_workout: RiddenWorkoutDto,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RiddenWorkoutDto {
    pub name: String,
    pub blocks: Vec<BlockDto>,
    pub cues: Vec<CueDto>,
}

impl ExportedWorkout {
    pub fn new(workout: LibraryWorkout, in_library: bool, file: String) -> ExportedWorkout {
        ExportedWorkout {
            workout: workout.into(),
            in_library,
            file,
        }
    }
}

impl From<CompletedWorkout> for ExportedRide {
    fn from(completed: CompletedWorkout) -> ExportedRide {
        let recording = &completed.record.recording;
        ExportedRide {
            skips: SkipDto::all(recording),
            ridden_workout: RiddenWorkoutDto::from(&recording.workout),
            ride: completed.into(),
        }
    }
}

impl From<&Workout> for RiddenWorkoutDto {
    fn from(workout: &Workout) -> RiddenWorkoutDto {
        RiddenWorkoutDto {
            name: workout.name.clone(),
            blocks: workout.blocks.iter().map(BlockDto::from).collect(),
            cues: workout.cues.iter().map(CueDto::from).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_formats_are_read_camel_case() {
        let formats: Vec<ExportFormatDto> =
            serde_json::from_value(serde_json::json!(["csv", "json", "xml"])).unwrap();

        assert_eq!(
            formats,
            [
                ExportFormatDto::Csv,
                ExportFormatDto::Json,
                ExportFormatDto::Xml
            ]
        );
    }

    #[test]
    fn a_summary_is_camel_case() {
        let summary = ExportSummaryDto {
            workouts: 1,
            plans: 2,
            rides: 3,
            unreadable: 4,
        };

        assert_eq!(
            serde_json::to_value(summary).unwrap(),
            serde_json::json!({ "workouts": 1, "plans": 2, "rides": 3, "unreadable": 4 })
        );
    }
}
