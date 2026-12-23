use fiets_store::workout_history::{
    CompletedWorkout, HistoryEntry, PerceivedEffort, RideLinks, UploadState, UploadStatus,
};
use fiets_workout::plan::WorkoutPlan;
use fiets_workout::record::RecordEnd;
use fiets_workout::stats::RideStats;
use serde::{Deserialize, Serialize};

use super::recording::{IntensityChangeDto, PauseDto, SeriesDto, StepChangeDto};

/**
 * A completed workout in the history list. `CompletedWorkoutSummary` in
 * src/history/history.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletedWorkoutSummary {
    pub id: i64,
    /** The library workout's name, null once it is deleted */
    pub workout_name: Option<String>,
    /** Unix ms */
    pub started_at: i64,
    /** Unix ms */
    pub ended_at: i64,
    pub end: WorkoutEnd,
    /** Pauses included */
    pub elapsed_ms: u64,
    pub paused_ms: u64,
    /** Elapsed minus paused */
    pub workout_ms: u64,
    /** The library workout it was ridden from, null once deleted */
    pub workout_id: Option<i64>,
    /** The plan it was ridden for, null if none or once deleted */
    pub planned_workout_id: Option<i64>,
    /** Its upload to intervals.icu, null if it was never meant to go there */
    pub upload: Option<UploadDto>,
    /** How hard the rider found it, null until they say */
    pub perceived_effort: Option<PerceivedEffortDto>,
    /** False for another device's ride, synced without its series: they are on that device */
    pub recorded_here: bool,
}

/**
 * How hard a ride felt to the rider, sent with the ride and taken by
 * `set_perceived_effort`. `PerceivedEffort` in src/history/history.models.ts.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PerceivedEffortDto {
    Easy,
    Moderate,
    Hard,
    VeryHard,
}

impl From<PerceivedEffort> for PerceivedEffortDto {
    fn from(effort: PerceivedEffort) -> PerceivedEffortDto {
        match effort {
            PerceivedEffort::Easy => PerceivedEffortDto::Easy,
            PerceivedEffort::Moderate => PerceivedEffortDto::Moderate,
            PerceivedEffort::Hard => PerceivedEffortDto::Hard,
            PerceivedEffort::VeryHard => PerceivedEffortDto::VeryHard,
        }
    }
}

impl From<PerceivedEffortDto> for PerceivedEffort {
    fn from(effort: PerceivedEffortDto) -> PerceivedEffort {
        match effort {
            PerceivedEffortDto::Easy => PerceivedEffort::Easy,
            PerceivedEffortDto::Moderate => PerceivedEffort::Moderate,
            PerceivedEffortDto::Hard => PerceivedEffort::Hard,
            PerceivedEffortDto::VeryHard => PerceivedEffort::VeryHard,
        }
    }
}

/**
 * Where a ride's upload to intervals.icu stands. `RideUpload` in
 * src/history/history.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadDto {
    pub status: UploadStatusDto,
    /** intervals.icu's activity, once uploaded (if it said) */
    pub activity_id: Option<String>,
    /** Why the last attempt failed */
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UploadStatusDto {
    Pending,
    Uploaded,
    Failed,
}

impl From<UploadState> for UploadDto {
    fn from(upload: UploadState) -> UploadDto {
        UploadDto {
            status: match upload.status {
                UploadStatus::Pending => UploadStatusDto::Pending,
                UploadStatus::Uploaded => UploadStatusDto::Uploaded,
                UploadStatus::Failed => UploadStatusDto::Failed,
            },
            activity_id: upload.activity_id,
            error: upload.error,
        }
    }
}

/**
 * A completed workout with its series, `workoutMs` on every point like the live recording.
 * `CompletedWorkoutDetail` in src/history/history.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletedWorkoutDetail {
    #[serde(flatten)]
    pub summary: CompletedWorkoutSummary,
    /** W */
    pub ftp: u16,
    pub stats: RideStatsDto,
    pub pauses: Vec<PauseDto>,
    pub intensities: Vec<IntensityChangeDto>,
    pub step_changes: Vec<StepChangeDto>,
    /** How many intervals the workout has, as planned: what a step change's `step` counts in */
    pub step_count: usize,
    pub series: SeriesDto,
}

/**
 * What a ride amounts to over its workout time, null for what the devices never sent.
 * `RideStats` in src/history/history.models.ts.
 */
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RideStatsDto {
    /** m */
    pub distance_m: Option<u32>,
    /** W */
    pub average_power_w: Option<f64>,
    /** W */
    pub max_power_w: Option<i16>,
    /** W */
    pub normalized_power_w: Option<f64>,
    pub intensity_factor: Option<f64>,
    pub training_stress_score: Option<f64>,
    pub work_kj: Option<f64>,
    pub average_heart_rate_bpm: Option<f64>,
    pub max_heart_rate_bpm: Option<u16>,
    pub average_cadence_rpm: Option<f64>,
}

/** How a completed workout ended */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkoutEnd {
    /** Every block was ridden */
    Finished,
    /** Stopped early */
    Stopped,
    /** Rebuilt after the app ended during the workout */
    Recovered,
}

impl From<HistoryEntry> for CompletedWorkoutSummary {
    fn from(entry: HistoryEntry) -> CompletedWorkoutSummary {
        CompletedWorkoutSummary {
            id: entry.id.0,
            workout_name: entry.workout_name,
            started_at: entry.started_at,
            ended_at: entry.ended_at,
            end: entry.end.into(),
            elapsed_ms: entry.elapsed_ms,
            paused_ms: entry.paused_ms,
            workout_ms: entry.elapsed_ms.saturating_sub(entry.paused_ms),
            workout_id: workout_id(entry.links),
            planned_workout_id: planned_workout_id(entry.links),
            upload: entry.upload.map(UploadDto::from),
            perceived_effort: entry.perceived_effort.map(PerceivedEffortDto::from),
            recorded_here: entry.recorded_here,
        }
    }
}

fn workout_id(links: RideLinks) -> Option<i64> {
    links.workout_id.map(|id| id.0)
}

fn planned_workout_id(links: RideLinks) -> Option<i64> {
    links.planned_workout_id.map(|id| id.0)
}

impl From<RideStats> for RideStatsDto {
    fn from(stats: RideStats) -> RideStatsDto {
        RideStatsDto {
            distance_m: stats.distance_m,
            average_power_w: stats.average_power_w,
            max_power_w: stats.max_power_w,
            normalized_power_w: stats.normalized_power_w,
            intensity_factor: stats.intensity_factor,
            training_stress_score: stats.training_stress_score,
            work_kj: stats.work_kj,
            average_heart_rate_bpm: stats.average_heart_rate_bpm,
            max_heart_rate_bpm: stats.max_heart_rate_bpm,
            average_cadence_rpm: stats.average_cadence_rpm,
        }
    }
}

impl From<CompletedWorkout> for CompletedWorkoutDetail {
    fn from(completed: CompletedWorkout) -> CompletedWorkoutDetail {
        let record = completed.record;
        let recording = &record.recording;
        CompletedWorkoutDetail {
            summary: CompletedWorkoutSummary {
                id: completed.id.0,
                workout_name: completed.workout_name,
                started_at: recording.started_at,
                ended_at: record.ended_at,
                end: record.end.into(),
                elapsed_ms: record.elapsed_ms,
                paused_ms: record.paused_ms,
                workout_ms: record.workout_ms(),
                workout_id: workout_id(completed.links),
                planned_workout_id: planned_workout_id(completed.links),
                upload: completed.upload.map(UploadDto::from),
                perceived_effort: completed.perceived_effort.map(PerceivedEffortDto::from),
                recorded_here: true,
            },
            ftp: recording.ftp_w,
            stats: RideStats::of(&record).into(),
            pauses: PauseDto::all(recording),
            intensities: IntensityChangeDto::all(recording),
            step_changes: StepChangeDto::all(recording),
            step_count: WorkoutPlan::new(&recording.workout.blocks, recording.ftp_w).step_count(),
            series: SeriesDto::from(recording),
        }
    }
}

impl From<RecordEnd> for WorkoutEnd {
    fn from(end: RecordEnd) -> WorkoutEnd {
        match end {
            RecordEnd::Finished => WorkoutEnd::Finished,
            RecordEnd::Stopped => WorkoutEnd::Stopped,
            RecordEnd::Recovered => WorkoutEnd::Recovered,
        }
    }
}

#[cfg(test)]
mod tests {
    use fiets_store::planned_workouts::PlannedWorkoutId;
    use fiets_store::workout_history::CompletedWorkoutId;
    use fiets_store::workout_library::WorkoutId;
    use fiets_workout::{
        record::{Measurement, RecordBuilder, RecordingEvent, RecordingStart, TrainerMeasurement},
        runner::{StepAction, StepOffset, StepRef, WorkoutEvent},
        workout_parser::{Block, Workout},
    };

    use super::*;

    #[test]
    fn a_summary_is_camel_case() {
        let summary = CompletedWorkoutSummary::from(HistoryEntry {
            id: CompletedWorkoutId(3),
            workout_name: Some("Sweet spot".into()),
            started_at: 1_000,
            ended_at: 61_000,
            end: RecordEnd::Recovered,
            elapsed_ms: 60_000,
            paused_ms: 15_000,
            links: RideLinks {
                workout_id: Some(WorkoutId(4)),
                planned_workout_id: Some(PlannedWorkoutId(5)),
            },
            upload: Some(UploadState {
                status: UploadStatus::Uploaded,
                activity_id: Some("i123".into()),
                error: None,
            }),
            perceived_effort: Some(PerceivedEffort::VeryHard),
            recorded_here: true,
        });

        assert_eq!(
            serde_json::to_value(summary).unwrap(),
            serde_json::json!({
                "id": 3,
                "workoutName": "Sweet spot",
                "startedAt": 1_000,
                "endedAt": 61_000,
                "end": "recovered",
                "elapsedMs": 60_000,
                "pausedMs": 15_000,
                "workoutMs": 45_000,
                "workoutId": 4,
                "plannedWorkoutId": 5,
                "upload": { "status": "uploaded", "activityId": "i123", "error": null },
                "perceivedEffort": "veryHard",
                "recordedHere": true,
            })
        );
    }

    #[test]
    fn a_deleted_workout_has_no_name() {
        let summary = CompletedWorkoutSummary::from(HistoryEntry {
            id: CompletedWorkoutId(3),
            workout_name: None,
            started_at: 1_000,
            ended_at: 61_000,
            end: RecordEnd::Finished,
            elapsed_ms: 60_000,
            paused_ms: 0,
            links: RideLinks::default(),
            upload: None,
            perceived_effort: None,
            recorded_here: false,
        });

        let json = serde_json::to_value(summary).unwrap();
        for key in [
            "workoutName",
            "workoutId",
            "plannedWorkoutId",
            "upload",
            "perceivedEffort",
        ] {
            assert_eq!(json[key], serde_json::Value::Null, "{key}");
        }
    }

    #[test]
    fn a_detail_has_the_summary_and_the_series_in_workout_time() {
        let mut builder = RecordBuilder::new(RecordingStart {
            workout: Workout {
                name: "Steady".into(),
                blocks: vec![Block::FreeRide {
                    duration_ms: 60_000,
                    cadence: None,
                }],
                cues: vec![],
            },
            ftp_w: 200,
            started_at: 1_761_475_200_000,
        });
        builder.apply(1_000, &power(150));
        builder.apply(2_000, &RecordingEvent::Workout(WorkoutEvent::Paused));
        builder.apply(5_000, &RecordingEvent::Workout(WorkoutEvent::Resumed));
        builder.apply(6_000, &power(160));
        for action in [
            StepAction::Extended { by_ms: 30_000 },
            StepAction::Held,
            StepAction::LetGo,
            StepAction::Repeated { by_ms: 60_000 },
            StepAction::Skipped { left_ms: 1_500 },
            StepAction::OffsetChanged(StepOffset::Power(10)),
            StepAction::OffsetChanged(StepOffset::Resistance(-5)),
            StepAction::ErgOff { resistance: 40 },
            StepAction::ErgOn,
        ] {
            let step = StepRef {
                planned: 0,
                start_ms: 60_000,
            };
            builder.apply(
                6_000,
                &RecordingEvent::Workout(WorkoutEvent::StepChanged { step, action }),
            );
        }
        let record = builder.finish(RecordEnd::Finished, 7_000);

        let json = serde_json::to_value(CompletedWorkoutDetail::from(CompletedWorkout {
            id: CompletedWorkoutId(3),
            workout_name: Some("Steady".into()),
            links: RideLinks::default(),
            upload: None,
            perceived_effort: Some(PerceivedEffort::Easy),
            record,
        }))
        .unwrap();

        assert_eq!(json["id"], 3);
        assert_eq!(json["workoutName"], "Steady");
        assert_eq!(json["end"], "finished");
        assert_eq!(json["workoutMs"], 4_000);
        assert_eq!(json["perceivedEffort"], "easy");
        assert_eq!(json["ftp"], 200);
        assert_eq!(json["stats"]["maxPowerW"], 160);
        assert_eq!(json["stats"]["maxHeartRateBpm"], serde_json::Value::Null);
        assert!(json["stats"]["averagePowerW"].is_number());
        assert_eq!(
            json["pauses"],
            serde_json::json!([{ "startMs": 2_000, "endMs": 5_000, "workoutMs": 2_000 }])
        );
        assert_eq!(json["stepCount"], 1);
        assert_eq!(
            json["stepChanges"][0],
            serde_json::json!({
                "workoutMs": 3_000,
                "step": 0,
                "stepStartMs": 60_000,
                "action": { "kind": "extended", "byMs": 30_000 },
            })
        );
        let actions: Vec<_> = json["stepChanges"]
            .as_array()
            .unwrap()
            .iter()
            .skip(1)
            .map(|change| change["action"].clone())
            .collect();
        assert_eq!(
            serde_json::Value::from(actions),
            serde_json::json!([
                { "kind": "held" },
                { "kind": "letGo" },
                { "kind": "repeated", "byMs": 60_000 },
                { "kind": "skipped", "leftMs": 1_500 },
                { "kind": "powerOffset", "watts": 10 },
                { "kind": "resistanceOffset", "percent": -5 },
                { "kind": "ergOff", "resistance": 40 },
                { "kind": "ergOn" },
            ])
        );
        assert_eq!(
            json["series"]["power"],
            serde_json::json!({ "tMs": [1_000, 6_000], "workoutMs": [1_000, 3_000], "values": [150, 160] })
        );
    }

    #[test]
    fn a_perceived_effort_is_read_camel_case() {
        let efforts: Vec<PerceivedEffort> =
            serde_json::from_value::<Vec<PerceivedEffortDto>>(serde_json::json!([
                "easy", "moderate", "hard", "veryHard"
            ]))
            .unwrap()
            .into_iter()
            .map(PerceivedEffort::from)
            .collect();

        assert_eq!(
            efforts,
            [
                PerceivedEffort::Easy,
                PerceivedEffort::Moderate,
                PerceivedEffort::Hard,
                PerceivedEffort::VeryHard
            ]
        );
    }

    fn power(watts: i16) -> RecordingEvent {
        RecordingEvent::Measurement(Measurement::Trainer(TrainerMeasurement {
            power_w: Some(watts),
            ..TrainerMeasurement::default()
        }))
    }
}
