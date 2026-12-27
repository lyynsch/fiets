use serde::Serialize;
use fiets_workout::{
    record::{Measurement, Recording, RecordingEvent, StepChange, TimeSeries},
    recorder::{LiveUpdate, RecordingSnapshot},
    runner::{StepAction, StepOffset, WorkoutEvent},
    target::Target,
};

use super::workout::{IntensityDto, PhaseDto};

/**
 * The recording so far, for the live chart (`get_live_recording`). `lastSeq` is the last event
 * in it: the `recording_update`s after it follow on. `LiveRecording` in
 * src/workout/liveRecording.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveRecording {
    pub recording_id: String,
    pub last_seq: u64,
    pub workout_name: String,
    /** Unix ms */
    pub started_at: i64,
    /** W */
    pub ftp: u16,
    pub pauses: Vec<PauseDto>,
    pub intensities: Vec<IntensityChangeDto>,
    pub skips: Vec<SkipDto>,
    pub series: SeriesDto,
}

/**
 * One event of the recording as it happens (RECORDING_UPDATE). `tMs` counts pauses,
 * `workoutMs` is the time ridden.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingUpdate {
    pub recording_id: String,
    pub seq: u64,
    pub t_ms: u64,
    pub workout_ms: u64,
    pub event: RecordingUpdateEvent,
}

/** A value missing from a measurement is null. */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum RecordingUpdateEvent {
    /** The recording began; its snapshot has the workout */
    Started,
    #[serde(rename_all = "camelCase")]
    Trainer {
        power: Option<i16>,
        cadence: Option<f32>,
        speed: Option<f32>,
        distance: Option<u32>,
    },
    /** null: no skin contact */
    #[serde(rename_all = "camelCase")]
    HeartRate {
        bpm: Option<u16>,
    },
    Paused,
    Resumed,
    IntensityChanged {
        intensity: IntensityDto,
    },
    /** The workout went on at `toMs`, ms from its start with what the rider had added */
    #[serde(rename_all = "camelCase")]
    Skipped {
        to_ms: u64,
    },
    /** What the rider did to an interval; the live recording doesn't show it, a finished ride does */
    StepChanged,
    /** null while the target is free */
    TargetChanged {
        power: Option<u16>,
    },
    Ended {
        phase: PhaseDto,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PauseDto {
    pub start_ms: u64,
    /** null while still paused */
    pub end_ms: Option<u64>,
    /** The workout time it paused at */
    pub workout_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntensityChangeDto {
    pub at_ms: u64,
    pub workout_ms: u64,
    pub intensity: IntensityDto,
}

/**
 * The rider skipped the rest of an interval: from here on the place in the workout is ahead of
 * `workoutMs`, the time ridden.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipDto {
    pub at_ms: u64,
    pub workout_ms: u64,
    /** Where in the workout it went on, ms from its start with what the rider had added */
    pub to_ms: u64,
}

/** What the rider did to the interval they were riding, in a completed workout */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepChangeDto {
    pub workout_ms: u64,
    /** Index of the workout's interval that it is, or repeats: those with a duration, in order */
    pub step: usize,
    /** Where it starts in the workout as ridden, ms: tells an interval from its repeats */
    pub step_start_ms: u64,
    pub action: StepActionDto,
}

/** `StepAction` */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum StepActionDto {
    Extended { by_ms: u64 },
    Held,
    LetGo,
    Repeated { by_ms: u64 },
    Skipped { left_ms: u64 },
    /** W, the interval's offset from here on */
    PowerOffset { watts: i16 },
    /** Percentage points, the same of a resistance */
    ResistanceOffset { percent: i16 },
    /** %, held instead of the interval's power */
    ErgOff { resistance: u8 },
    ErgOn,
}

/**
 * The series, each a column of times, a column of workout times and a column of values. The
 * live recording and a completed workout share it, and so do their charts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesDto {
    /** W */
    pub power: PointsDto<i16>,
    /** rpm */
    pub cadence: PointsDto<f32>,
    /** km/h */
    pub speed: PointsDto<f32>,
    /** m, the trainer's total */
    pub distance: PointsDto<u32>,
    /** bpm, null: no skin contact */
    pub heart_rate: PointsDto<Option<u16>>,
    /** W, null: the target was free */
    pub target_power: PointsDto<Option<u16>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PointsDto<T> {
    pub t_ms: Vec<u64>,
    pub workout_ms: Vec<u64>,
    pub values: Vec<T>,
}

impl From<RecordingSnapshot> for LiveRecording {
    fn from(snapshot: RecordingSnapshot) -> LiveRecording {
        let recording = &snapshot.recording;
        LiveRecording {
            recording_id: snapshot.recording_id.as_str().to_owned(),
            last_seq: snapshot.last_seq,
            workout_name: recording.workout.name.clone(),
            started_at: recording.started_at,
            ftp: recording.ftp_w,
            pauses: PauseDto::all(recording),
            intensities: IntensityChangeDto::all(recording),
            skips: SkipDto::all(recording),
            series: SeriesDto::from(recording),
        }
    }
}

impl PauseDto {
    /** The recording's pauses, each with the workout time it paused at */
    pub fn all(recording: &Recording) -> Vec<PauseDto> {
        recording
            .pauses
            .iter()
            .map(|pause| PauseDto {
                start_ms: pause.start_ms,
                end_ms: pause.end_ms,
                workout_ms: recording.workout_ms(pause.start_ms),
            })
            .collect()
    }
}

impl IntensityChangeDto {
    /** The recording's intensity changes, each with its workout time */
    pub fn all(recording: &Recording) -> Vec<IntensityChangeDto> {
        recording
            .intensities
            .iter()
            .map(|change| IntensityChangeDto {
                at_ms: change.at_ms,
                workout_ms: recording.workout_ms(change.at_ms),
                intensity: change.intensity.into(),
            })
            .collect()
    }
}

impl SkipDto {
    /** The recording's skips, each with its workout time */
    pub fn all(recording: &Recording) -> Vec<SkipDto> {
        recording
            .skips
            .iter()
            .map(|skip| SkipDto {
                at_ms: skip.at_ms,
                workout_ms: recording.workout_ms(skip.at_ms),
                to_ms: skip.to_ms,
            })
            .collect()
    }
}

impl StepChangeDto {
    /** The recording's step changes, each with its workout time */
    pub fn all(recording: &Recording) -> Vec<StepChangeDto> {
        recording
            .step_changes
            .iter()
            .map(|&StepChange { at_ms, step, action }| StepChangeDto {
                workout_ms: recording.workout_ms(at_ms),
                step: step.planned,
                step_start_ms: step.start_ms,
                action: action.into(),
            })
            .collect()
    }
}

impl From<StepAction> for StepActionDto {
    fn from(action: StepAction) -> StepActionDto {
        match action {
            StepAction::Extended { by_ms } => StepActionDto::Extended { by_ms },
            StepAction::Held => StepActionDto::Held,
            StepAction::LetGo => StepActionDto::LetGo,
            StepAction::Repeated { by_ms } => StepActionDto::Repeated { by_ms },
            StepAction::Skipped { left_ms } => StepActionDto::Skipped { left_ms },
            StepAction::OffsetChanged(StepOffset::Power(watts)) => {
                StepActionDto::PowerOffset { watts }
            }
            StepAction::OffsetChanged(StepOffset::Resistance(percent)) => {
                StepActionDto::ResistanceOffset { percent }
            }
            StepAction::ErgOff { resistance } => StepActionDto::ErgOff { resistance },
            StepAction::ErgOn => StepActionDto::ErgOn,
        }
    }
}

impl From<&Recording> for SeriesDto {
    fn from(recording: &Recording) -> SeriesDto {
        let series = &recording.series;
        SeriesDto {
            power: points(recording, &series.power_w),
            cadence: points(recording, &series.cadence_rpm),
            speed: points(recording, &series.speed_kmh),
            distance: points(recording, &series.distance_m),
            heart_rate: points(recording, &series.heart_rate_bpm),
            target_power: points(recording, &series.target_power_w),
        }
    }
}

impl From<LiveUpdate> for RecordingUpdate {
    fn from(update: LiveUpdate) -> RecordingUpdate {
        RecordingUpdate {
            recording_id: update.recording_id.as_str().to_owned(),
            seq: update.seq,
            t_ms: update.t_ms,
            workout_ms: update.workout_ms,
            event: update.event.into(),
        }
    }
}

impl From<RecordingEvent> for RecordingUpdateEvent {
    fn from(event: RecordingEvent) -> RecordingUpdateEvent {
        match event {
            RecordingEvent::Started(_) => RecordingUpdateEvent::Started,
            RecordingEvent::Measurement(Measurement::Trainer(trainer)) => {
                RecordingUpdateEvent::Trainer {
                    power: trainer.power_w,
                    cadence: trainer.cadence_rpm,
                    speed: trainer.speed_kmh,
                    distance: trainer.distance_m,
                }
            }
            RecordingEvent::Measurement(Measurement::HeartRate(bpm)) => {
                RecordingUpdateEvent::HeartRate { bpm }
            }
            RecordingEvent::Workout(event) => match event {
                WorkoutEvent::Paused => RecordingUpdateEvent::Paused,
                WorkoutEvent::Resumed => RecordingUpdateEvent::Resumed,
                WorkoutEvent::IntensityChanged(intensity) => {
                    RecordingUpdateEvent::IntensityChanged {
                        intensity: intensity.into(),
                    }
                }
                WorkoutEvent::Skipped { to_ms } => RecordingUpdateEvent::Skipped { to_ms },
                WorkoutEvent::StepChanged { .. } => RecordingUpdateEvent::StepChanged,
                WorkoutEvent::TargetChanged(target) => RecordingUpdateEvent::TargetChanged {
                    power: match target {
                        Target::Power(watts) => Some(watts),
                        Target::Resistance(_) | Target::Free => None,
                    },
                },
                WorkoutEvent::Ended(phase) => RecordingUpdateEvent::Ended {
                    phase: phase.into(),
                },
            },
        }
    }
}

fn points<T: Clone>(recording: &Recording, series: &TimeSeries<T>) -> PointsDto<T> {
    PointsDto {
        t_ms: series.t_ms().to_vec(),
        workout_ms: series
            .t_ms()
            .iter()
            .map(|t_ms| recording.workout_ms(*t_ms))
            .collect(),
        values: series.values().to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use fiets_workout::{
        record::{RecordBuilder, RecordingStart, TrainerMeasurement},
        recorder::RecordingId,
        runner::Phase,
        workout_parser::{Block, Workout},
    };

    use super::*;

    #[test]
    fn every_point_has_its_workout_time() {
        let mut builder = RecordBuilder::new(start());
        builder.apply(1_000, &power(150));
        builder.apply(2_000, &workout(WorkoutEvent::Paused));
        builder.apply(2_500, &power(0));
        builder.apply(5_000, &workout(WorkoutEvent::Resumed));
        builder.apply(6_000, &power(160));
        builder.apply(7_000, &workout(WorkoutEvent::Paused));

        let live = LiveRecording::from(snapshot(builder));

        assert_eq!(live.series.power.t_ms, [1_000, 2_500, 6_000]);
        assert_eq!(live.series.power.workout_ms, [1_000, 2_000, 3_000]);
        assert_eq!(live.series.power.values, [150, 0, 160]);
        assert_eq!(
            live.pauses,
            [
                PauseDto {
                    start_ms: 2_000,
                    end_ms: Some(5_000),
                    workout_ms: 2_000
                },
                PauseDto {
                    start_ms: 7_000,
                    end_ms: None,
                    workout_ms: 4_000
                },
            ]
        );
    }

    #[test]
    fn a_live_recording_serializes_camel_case() {
        let mut builder = RecordBuilder::new(start());
        builder.apply(0, &workout(WorkoutEvent::TargetChanged(Target::Power(200))));

        let json = serde_json::to_value(LiveRecording::from(snapshot(builder))).unwrap();

        assert_eq!(json["recordingId"], "rec-1");
        assert_eq!(json["lastSeq"], 7);
        assert_eq!(json["workoutName"], "Steady");
        assert_eq!(json["ftp"], 200);
        assert_eq!(
            json["intensities"][0],
            serde_json::json!({ "atMs": 0, "workoutMs": 0, "intensity": { "kind": "percent", "value": 100 } })
        );
        assert_eq!(
            json["series"]["targetPower"],
            serde_json::json!({ "tMs": [0], "workoutMs": [0], "values": [200] })
        );
        assert_eq!(
            json["series"]["heartRate"],
            serde_json::json!({ "tMs": [], "workoutMs": [], "values": [] })
        );
    }

    #[test]
    fn updates_serialize_with_a_kind() {
        let update = |event| {
            serde_json::to_value(RecordingUpdate::from(LiveUpdate {
                recording_id: RecordingId::from_stored("rec-1".into()),
                seq: 4,
                t_ms: 1_500,
                workout_ms: 1_200,
                event,
            }))
            .unwrap()
        };

        assert_eq!(
            update(power(150)),
            serde_json::json!({
                "recordingId": "rec-1",
                "seq": 4,
                "tMs": 1_500,
                "workoutMs": 1_200,
                "event": { "kind": "trainer", "power": 150, "cadence": null, "speed": null, "distance": null },
            })
        );
        assert_eq!(
            update(RecordingEvent::Measurement(Measurement::HeartRate(None)))["event"],
            serde_json::json!({ "kind": "heartRate", "bpm": null })
        );
        assert_eq!(
            update(workout(WorkoutEvent::TargetChanged(Target::Free)))["event"],
            serde_json::json!({ "kind": "targetChanged", "power": null })
        );
        assert_eq!(
            update(workout(WorkoutEvent::Ended(Phase::Stopped)))["event"],
            serde_json::json!({ "kind": "ended", "phase": "stopped" })
        );
        assert_eq!(
            update(workout(WorkoutEvent::Paused))["event"],
            serde_json::json!({ "kind": "paused" })
        );
    }

    fn snapshot(builder: RecordBuilder) -> RecordingSnapshot {
        RecordingSnapshot {
            recording_id: RecordingId::from_stored("rec-1".into()),
            last_seq: 7,
            recording: builder.recording().clone(),
        }
    }

    fn start() -> RecordingStart {
        RecordingStart {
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
        }
    }

    fn power(watts: i16) -> RecordingEvent {
        RecordingEvent::Measurement(Measurement::Trainer(TrainerMeasurement {
            power_w: Some(watts),
            ..TrainerMeasurement::default()
        }))
    }

    fn workout(event: WorkoutEvent) -> RecordingEvent {
        RecordingEvent::Workout(event)
    }
}
