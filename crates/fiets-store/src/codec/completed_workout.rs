use fiets_workout::record::{
    IntensityChange, Pause, RecordEnd, Recording, Series, Skip, StepChange, TimeSeries,
    WorkoutRecord,
};
use fiets_workout::workout_parser::Workout;

use crate::error::CodecError;

use super::{
    intensity,
    journal::{self, finite},
    workout, Codec,
};

/**
 * A finished recording, as `completed_workouts.data` holds it.
 */
pub(crate) struct CompletedWorkoutCodec;

impl Codec for CompletedWorkoutCodec {
    type Model = WorkoutRecord;
    const CURRENT: u32 = 2;

    fn encode(record: &WorkoutRecord) -> Result<String, CodecError> {
        Ok(serde_json::to_string(&v2::CompletedWorkout::try_from(
            record,
        )?)?)
    }

    fn decode(version: u32, json: &str) -> Result<WorkoutRecord, CodecError> {
        match version {
            1 => serde_json::from_str::<v1::CompletedWorkout>(json)?.try_into(),
            2 => serde_json::from_str::<v2::CompletedWorkout>(json)?.try_into(),
            unknown => Err(CodecError::UnknownVersion(unknown)),
        }
    }
}

/**
 * Frozen from the first release on. Every name is spelled out, and
 * `tests/fixtures/completed_workout.v1.json` must keep decoding. A change is a `v2`.
 */
pub(crate) mod v1 {
    use serde::{Deserialize, Serialize};

    use super::{intensity, workout};

    /** All times are ms since the start, pauses included. `W` is the workout's own version. */
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct CompletedWorkout<W = workout::v1::Workout> {
        #[serde(rename = "workout")]
        pub workout: W,
        #[serde(rename = "ftp_w")]
        pub ftp_w: u16,
        #[serde(rename = "started_at")]
        pub started_at: i64,
        #[serde(rename = "ended_at")]
        pub ended_at: i64,
        #[serde(rename = "end")]
        pub end: End,
        #[serde(rename = "elapsed_ms")]
        pub elapsed_ms: u64,
        #[serde(rename = "paused_ms")]
        pub paused_ms: u64,
        /** elapsed minus paused, for readers of the file; derived again on decode */
        #[serde(rename = "workout_ms")]
        pub workout_ms: u64,
        #[serde(rename = "pauses")]
        pub pauses: Vec<Pause>,
        #[serde(rename = "intensities")]
        pub intensities: Vec<IntensityChange>,
        #[serde(rename = "series")]
        pub series: Series,
    }

    #[derive(Debug, Clone, Copy, Serialize, Deserialize)]
    pub(crate) enum End {
        #[serde(rename = "finished")]
        Finished,
        #[serde(rename = "stopped")]
        Stopped,
        #[serde(rename = "recovered")]
        Recovered,
    }

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Pause {
        #[serde(rename = "start_ms")]
        pub start_ms: u64,
        #[serde(rename = "end_ms")]
        pub end_ms: u64,
    }

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct IntensityChange {
        #[serde(rename = "at_ms")]
        pub at_ms: u64,
        #[serde(rename = "intensity")]
        pub intensity: intensity::v1::Intensity,
    }

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Series {
        #[serde(rename = "power_w")]
        pub power_w: TimeSeries<i16>,
        #[serde(rename = "cadence_rpm")]
        pub cadence_rpm: TimeSeries<f32>,
        #[serde(rename = "speed_kmh")]
        pub speed_kmh: TimeSeries<f32>,
        #[serde(rename = "distance_m")]
        pub distance_m: TimeSeries<u32>,
        /** null: no skin contact */
        #[serde(rename = "heart_rate_bpm")]
        pub heart_rate_bpm: TimeSeries<Option<u16>>,
        /** null: the target was free */
        #[serde(rename = "target_power_w")]
        pub target_power_w: TimeSeries<Option<u16>>,
    }

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct TimeSeries<T> {
        #[serde(rename = "t_ms")]
        pub t_ms: Vec<u64>,
        #[serde(rename = "values")]
        pub values: Vec<T>,
    }
}

/**
 * v1's ride, its workout in v2 (with resistances), what was skipped of it and what the rider did
 * to single steps. Frozen, like v1, with
 * `tests/fixtures/completed_workout.v2.json`. A change is a `v3`.
 */
pub(crate) mod v2 {
    use serde::{Deserialize, Serialize};

    use super::{journal, v1, workout};

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct CompletedWorkout {
        #[serde(rename = "ride")]
        pub ride: v1::CompletedWorkout<workout::v2::Workout>,
        #[serde(rename = "skips")]
        pub skips: Vec<Skip>,
        /** Missing in rides from before it was kept (development builds only) */
        #[serde(rename = "step_changes", default)]
        pub step_changes: Vec<StepChange>,
    }

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct StepChange {
        /** ms since the start, pauses included */
        #[serde(rename = "at_ms")]
        pub at_ms: u64,
        #[serde(rename = "step")]
        pub step: journal::v2::StepRef,
        #[serde(rename = "action")]
        pub action: journal::v2::StepAction,
    }

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Skip {
        /** ms since the start, pauses included */
        #[serde(rename = "at_ms")]
        pub at_ms: u64,
        /** Where in the workout it went on, ms from its start with what the rider had added */
        #[serde(rename = "to_ms")]
        pub to_ms: u64,
    }
}

impl TryFrom<&WorkoutRecord> for v2::CompletedWorkout {
    type Error = CodecError;

    fn try_from(record: &WorkoutRecord) -> Result<v2::CompletedWorkout, CodecError> {
        Ok(v2::CompletedWorkout {
            ride: v1::CompletedWorkout::try_from(record)?,
            skips: record
                .recording
                .skips
                .iter()
                .map(|skip| v2::Skip {
                    at_ms: skip.at_ms,
                    to_ms: skip.to_ms,
                })
                .collect(),
            step_changes: record
                .recording
                .step_changes
                .iter()
                .map(|change| v2::StepChange {
                    at_ms: change.at_ms,
                    step: change.step.into(),
                    action: change.action.into(),
                })
                .collect(),
        })
    }
}

impl TryFrom<v2::CompletedWorkout> for WorkoutRecord {
    type Error = CodecError;

    fn try_from(stored: v2::CompletedWorkout) -> Result<WorkoutRecord, CodecError> {
        let mut record = WorkoutRecord::try_from(stored.ride)?;
        record.recording.skips = stored
            .skips
            .into_iter()
            .map(|skip| Skip {
                at_ms: skip.at_ms,
                to_ms: skip.to_ms,
            })
            .collect();
        record.recording.step_changes = stored
            .step_changes
            .into_iter()
            .map(|change| StepChange {
                at_ms: change.at_ms,
                step: change.step.into(),
                action: change.action.into(),
            })
            .collect();
        Ok(record)
    }
}

/** Without the skips and step changes, which v1 can't hold: only v2 writes it, and adds them */
impl TryFrom<&WorkoutRecord> for v1::CompletedWorkout<workout::v2::Workout> {
    type Error = CodecError;

    fn try_from(record: &WorkoutRecord) -> Result<Self, CodecError> {
        let recording = &record.recording;
        let series = &recording.series;
        Ok(v1::CompletedWorkout {
            workout: workout::v2::Workout::try_from(&recording.workout)?,
            ftp_w: recording.ftp_w,
            started_at: recording.started_at,
            ended_at: record.ended_at,
            end: record.end.into(),
            elapsed_ms: record.elapsed_ms,
            paused_ms: record.paused_ms,
            workout_ms: record.workout_ms(),
            pauses: recording
                .pauses
                .iter()
                .map(|pause| v1::Pause {
                    start_ms: pause.start_ms,
                    // A record's pauses are closed; one that isn't ended with the record.
                    end_ms: pause.end_ms.unwrap_or(record.elapsed_ms),
                })
                .collect(),
            intensities: recording
                .intensities
                .iter()
                .map(|change| v1::IntensityChange {
                    at_ms: change.at_ms,
                    intensity: change.intensity.into(),
                })
                .collect(),
            series: v1::Series {
                power_w: stored(&series.power_w),
                cadence_rpm: stored_finite("cadence", &series.cadence_rpm)?,
                speed_kmh: stored_finite("speed", &series.speed_kmh)?,
                distance_m: stored(&series.distance_m),
                heart_rate_bpm: stored(&series.heart_rate_bpm),
                target_power_w: stored(&series.target_power_w),
            },
        })
    }
}

impl<W: Into<Workout>> TryFrom<v1::CompletedWorkout<W>> for WorkoutRecord {
    type Error = CodecError;

    fn try_from(stored: v1::CompletedWorkout<W>) -> Result<WorkoutRecord, CodecError> {
        let series = stored.series;
        Ok(WorkoutRecord {
            recording: Recording {
                workout: stored.workout.into(),
                ftp_w: stored.ftp_w,
                started_at: stored.started_at,
                pauses: stored
                    .pauses
                    .into_iter()
                    .map(|pause| Pause {
                        start_ms: pause.start_ms,
                        end_ms: Some(pause.end_ms),
                    })
                    .collect(),
                intensities: stored
                    .intensities
                    .into_iter()
                    .map(|change| IntensityChange {
                        at_ms: change.at_ms,
                        intensity: change.intensity.into(),
                    })
                    .collect(),
                skips: vec![],
                step_changes: vec![],
                series: Series {
                    power_w: domain("power series", series.power_w)?,
                    cadence_rpm: domain("cadence series", series.cadence_rpm)?,
                    speed_kmh: domain("speed series", series.speed_kmh)?,
                    distance_m: domain("distance series", series.distance_m)?,
                    heart_rate_bpm: domain("heart rate series", series.heart_rate_bpm)?,
                    target_power_w: domain("target power series", series.target_power_w)?,
                },
            },
            end: stored.end.into(),
            ended_at: stored.ended_at,
            elapsed_ms: stored.elapsed_ms,
            paused_ms: stored.paused_ms,
        })
    }
}

impl From<RecordEnd> for v1::End {
    fn from(end: RecordEnd) -> v1::End {
        match end {
            RecordEnd::Finished => v1::End::Finished,
            RecordEnd::Stopped => v1::End::Stopped,
            RecordEnd::Recovered => v1::End::Recovered,
        }
    }
}

impl From<v1::End> for RecordEnd {
    fn from(end: v1::End) -> RecordEnd {
        match end {
            v1::End::Finished => RecordEnd::Finished,
            v1::End::Stopped => RecordEnd::Stopped,
            v1::End::Recovered => RecordEnd::Recovered,
        }
    }
}

fn stored<T: Clone>(series: &TimeSeries<T>) -> v1::TimeSeries<T> {
    v1::TimeSeries {
        t_ms: series.t_ms().to_vec(),
        values: series.values().to_vec(),
    }
}

fn stored_finite(
    what: &'static str,
    series: &TimeSeries<f32>,
) -> Result<v1::TimeSeries<f32>, CodecError> {
    for value in series.values() {
        finite(what, Some(*value))?;
    }
    Ok(stored(series))
}

fn domain<T>(what: &'static str, series: v1::TimeSeries<T>) -> Result<TimeSeries<T>, CodecError> {
    TimeSeries::from_parts(series.t_ms, series.values).ok_or(CodecError::Inconsistent(what))
}

#[cfg(test)]
mod tests {
    use fiets_workout::{
        intensity::Intensity,
        runner::{StepAction, StepRef},
        workout_parser::Block,
    };

    use super::*;

    const GOLDEN_V1: &str = include_str!("../../tests/fixtures/completed_workout.v1.json");
    const GOLDEN_V2: &str = include_str!("../../tests/fixtures/completed_workout.v2.json");

    #[test]
    fn the_v1_golden_file_decodes() {
        assert_eq!(
            CompletedWorkoutCodec::decode(1, GOLDEN_V1).unwrap(),
            golden_record()
        );
    }

    #[test]
    fn the_v2_golden_file_decodes() {
        assert_eq!(
            CompletedWorkoutCodec::decode(2, GOLDEN_V2).unwrap(),
            golden_record_v2()
        );
    }

    #[test]
    fn a_ride_from_before_step_changes_were_kept_has_none() {
        let mut stored = json(GOLDEN_V2);
        stored.as_object_mut().unwrap().remove("step_changes");

        let record = CompletedWorkoutCodec::decode(2, &stored.to_string()).unwrap();

        assert_eq!(record.recording.step_changes, []);
        assert_eq!(record.recording.skips.len(), 1);
    }

    #[test]
    fn encodes_as_the_golden_file() {
        let encoded = CompletedWorkoutCodec::encode(&golden_record_v2()).unwrap();

        assert_eq!(
            CompletedWorkoutCodec::CURRENT,
            2,
            "compare with the current version's golden file"
        );
        assert_eq!(json(&encoded), json(GOLDEN_V2));
    }

    #[test]
    fn a_series_with_more_times_than_values_is_refused() {
        let mut stored = json(GOLDEN_V1);
        stored["series"]["power_w"]["t_ms"] = serde_json::json!([1, 2, 3]);

        let error = CompletedWorkoutCodec::decode(1, &stored.to_string()).unwrap_err();

        assert!(
            matches!(error, CodecError::Inconsistent("power series")),
            "{error}"
        );
    }

    #[test]
    fn an_unknown_version_is_refused() {
        assert!(matches!(
            CompletedWorkoutCodec::decode(3, GOLDEN_V2),
            Err(CodecError::UnknownVersion(3))
        ));
    }

    #[test]
    fn a_cadence_that_is_not_finite_is_not_stored() {
        let mut record = golden_record();
        record.recording.series.cadence_rpm.push(1, f32::INFINITY);

        assert!(matches!(
            CompletedWorkoutCodec::encode(&record),
            Err(CodecError::NotFinite("cadence"))
        ));
    }

    fn golden_record_v2() -> WorkoutRecord {
        let mut record = golden_record();
        record.recording.workout.blocks.push(Block::Resistance {
            duration_ms: 15_000,
            percent: 60,
            cadence: None,
        });
        record.recording.skips = vec![Skip {
            at_ms: 200_000,
            to_ms: 240_000,
        }];
        record.recording.step_changes = vec![StepChange {
            at_ms: 200_000,
            step: StepRef {
                planned: 0,
                start_ms: 0,
            },
            action: StepAction::Skipped { left_ms: 74_000 },
        }];
        record
    }

    fn golden_record() -> WorkoutRecord {
        WorkoutRecord {
            recording: Recording {
                workout: Workout {
                    name: "Sweet spot".into(),
                    blocks: vec![Block::SteadyState {
                        duration_ms: 300_000,
                        power: 0.605,
                        cadence: None,
                    }],
                    cues: vec![],
                },
                ftp_w: 250,
                started_at: 1_761_475_200_000,
                pauses: vec![Pause {
                    start_ms: 61_000,
                    end_ms: Some(95_000),
                }],
                intensities: vec![
                    IntensityChange {
                        at_ms: 0,
                        intensity: Intensity::Percent(100),
                    },
                    IntensityChange {
                        at_ms: 120_000,
                        intensity: Intensity::Offset(-10),
                    },
                ],
                skips: vec![],
                step_changes: vec![],
                series: Series {
                    power_w: series(vec![1_000, 2_000], vec![150, 152]),
                    cadence_rpm: series(vec![1_000], vec![88.5]),
                    speed_kmh: series(vec![1_000, 2_000], vec![30.25, 30.5]),
                    distance_m: series(vec![1_000, 2_000], vec![8, 17]),
                    heart_rate_bpm: series(vec![1_500, 2_500], vec![Some(120), None]),
                    target_power_w: series(
                        vec![0, 61_000, 95_000],
                        vec![Some(151), None, Some(151)],
                    ),
                },
            },
            end: RecordEnd::Finished,
            ended_at: 1_761_475_534_000,
            elapsed_ms: 334_000,
            paused_ms: 34_000,
        }
    }

    fn series<T>(t_ms: Vec<u64>, values: Vec<T>) -> TimeSeries<T> {
        TimeSeries::from_parts(t_ms, values).unwrap()
    }

    fn json(text: &str) -> serde_json::Value {
        serde_json::from_str(text).unwrap()
    }
}
