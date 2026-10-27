use serde::Serialize;
use tauri::State;
use velo_store::workout_history::{
    CompletedWorkout, CompletedWorkoutId, HistoryEntry, WorkoutHistory,
};
use velo_workout::record::RecordEnd;

use crate::{
    app::error::AppResult,
    ride::recording_dto::{IntensityChangeDto, PauseDto, SeriesDto},
};

/**
 * A completed workout in the history list. `CompletedWorkoutSummary` in
 * src/history/history.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletedWorkoutSummary {
    pub id: i64,
    /** The name it was ridden under */
    pub workout_name: String,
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
    pub pauses: Vec<PauseDto>,
    pub intensities: Vec<IntensityChangeDto>,
    pub series: SeriesDto,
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

/**
 * Every completed workout, the latest first.
 */
#[tauri::command(async)]
pub async fn list_completed_workouts(
    history: State<'_, WorkoutHistory>,
) -> AppResult<Vec<CompletedWorkoutSummary>> {
    let entries = history.list().await?;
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
                workout_name: recording.workout.name.clone(),
                started_at: recording.started_at,
                ended_at: record.ended_at,
                end: record.end.into(),
                elapsed_ms: record.elapsed_ms,
                paused_ms: record.paused_ms,
                workout_ms: record.workout_ms(),
            },
            ftp: recording.ftp_w,
            pauses: PauseDto::all(recording),
            intensities: IntensityChangeDto::all(recording),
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
    use velo_workout::{
        record::{Measurement, RecordBuilder, RecordingEvent, RecordingStart, TrainerMeasurement},
        runner::WorkoutEvent,
        workout_parser::{Block, Workout},
    };

    use super::*;

    #[test]
    fn a_summary_is_camel_case() {
        let summary = CompletedWorkoutSummary::from(HistoryEntry {
            id: CompletedWorkoutId(3),
            workout_name: "Sweet spot".into(),
            started_at: 1_000,
            ended_at: 61_000,
            end: RecordEnd::Recovered,
            elapsed_ms: 60_000,
            paused_ms: 15_000,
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
            })
        );
    }

    #[test]
    fn a_detail_has_the_summary_and_the_series_in_workout_time() {
        let mut builder = RecordBuilder::new(RecordingStart {
            workout: Workout {
                name: "Steady".into(),
                blocks: vec![Block::FreeRide {
                    duration_ms: 60_000,
                }],
            },
            ftp_w: 200,
            started_at: 1_761_475_200_000,
        });
        builder.apply(1_000, &power(150));
        builder.apply(2_000, &RecordingEvent::Workout(WorkoutEvent::Paused));
        builder.apply(5_000, &RecordingEvent::Workout(WorkoutEvent::Resumed));
        builder.apply(6_000, &power(160));
        let record = builder.finish(RecordEnd::Finished, 7_000);

        let json = serde_json::to_value(CompletedWorkoutDetail::from(CompletedWorkout {
            id: CompletedWorkoutId(3),
            record,
        }))
        .unwrap();

        assert_eq!(json["id"], 3);
        assert_eq!(json["workoutName"], "Steady");
        assert_eq!(json["end"], "finished");
        assert_eq!(json["workoutMs"], 4_000);
        assert_eq!(json["ftp"], 200);
        assert_eq!(
            json["pauses"],
            serde_json::json!([{ "startMs": 2_000, "endMs": 5_000, "workoutMs": 2_000 }])
        );
        assert_eq!(
            json["series"]["power"],
            serde_json::json!({ "tMs": [1_000, 6_000], "workoutMs": [1_000, 3_000], "values": [150, 160] })
        );
    }

    fn power(watts: i16) -> RecordingEvent {
        RecordingEvent::Measurement(Measurement::Trainer(TrainerMeasurement {
            power_w: Some(watts),
            ..TrainerMeasurement::default()
        }))
    }
}
