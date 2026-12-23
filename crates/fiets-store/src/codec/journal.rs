use fiets_workout::{
    record::{Measurement, RecordingEvent, RecordingStart, TrainerMeasurement},
    runner::{Phase, StepAction, StepOffset, StepRef, WorkoutEvent},
    target::Target,
    workout_parser::Workout,
};

use crate::error::CodecError;

use super::{intensity, workout, Codec};

/**
 * One recording event with its time, as a `recording_journal.event` holds it. The `seq` is
 * the row's key, not part of the JSON.
 */
pub(crate) struct JournalCodec;

/** ms since the start, and the event */
pub(crate) type TimedEvent = (u64, RecordingEvent);

impl Codec for JournalCodec {
    type Model = TimedEvent;
    const CURRENT: u32 = 2;

    fn encode((t_ms, event): &TimedEvent) -> Result<String, CodecError> {
        let entry = v2::Entry {
            t_ms: *t_ms,
            event: v2::Event::try_from(event)?,
        };
        Ok(serde_json::to_string(&entry)?)
    }

    fn decode(version: u32, json: &str) -> Result<TimedEvent, CodecError> {
        match version {
            1 => {
                let entry: v1::Entry = serde_json::from_str(json)?;
                Ok((entry.t_ms, entry.event.into()))
            }
            2 => {
                let entry: v2::Entry = serde_json::from_str(json)?;
                Ok((entry.t_ms, entry.event.into()))
            }
            unknown => Err(CodecError::UnknownVersion(unknown)),
        }
    }
}

/**
 * Frozen from the first release on. Every name is spelled out, and
 * `tests/fixtures/journal.v1.json` must keep decoding. A change is a `v2`.
 */
pub(crate) mod v1 {
    use serde::{Deserialize, Serialize};

    use super::{intensity, workout};

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Entry {
        #[serde(rename = "t_ms")]
        pub t_ms: u64,
        #[serde(rename = "event")]
        pub event: Event,
    }

    /** A missing value is written as null. `W` is the workout's own version. */
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(tag = "type", deny_unknown_fields)]
    pub(crate) enum Event<W = workout::v1::Workout> {
        #[serde(rename = "started")]
        Started {
            #[serde(rename = "workout")]
            workout: W,
            #[serde(rename = "ftp_w")]
            ftp_w: u16,
            #[serde(rename = "started_at")]
            started_at: i64,
        },
        #[serde(rename = "trainer")]
        Trainer {
            #[serde(rename = "power_w")]
            power_w: Option<i16>,
            #[serde(rename = "cadence_rpm")]
            cadence_rpm: Option<f32>,
            #[serde(rename = "speed_kmh")]
            speed_kmh: Option<f32>,
            #[serde(rename = "distance_m")]
            distance_m: Option<u32>,
        },
        #[serde(rename = "heart_rate")]
        HeartRate {
            #[serde(rename = "bpm")]
            bpm: Option<u16>,
        },
        // Struct variants, not unit ones: serde ignores unknown fields next to the tag of a
        // unit variant, even with deny_unknown_fields.
        #[serde(rename = "paused")]
        Paused {},
        #[serde(rename = "resumed")]
        Resumed {},
        #[serde(rename = "intensity_changed")]
        IntensityChanged {
            #[serde(rename = "intensity")]
            intensity: intensity::v1::Intensity,
        },
        /** null while the target is free */
        #[serde(rename = "target_changed")]
        TargetChanged {
            #[serde(rename = "power_w")]
            power_w: Option<u16>,
        },
        #[serde(rename = "ended")]
        Ended {
            #[serde(rename = "phase")]
            phase: Phase,
        },
    }

    #[derive(Debug, Clone, Copy, Serialize, Deserialize)]
    pub(crate) enum Phase {
        #[serde(rename = "running")]
        Running,
        #[serde(rename = "paused")]
        Paused,
        #[serde(rename = "finished")]
        Finished,
        #[serde(rename = "stopped")]
        Stopped,
    }
}

/**
 * v1's events, the workout in v2 (with resistances), and the ones added since. Frozen, like v1, with `tests/fixtures/journal.v2.json`.
 * A change is a `v3`.
 */
pub(crate) mod v2 {
    use serde::{Deserialize, Serialize};

    use super::{v1, workout};

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Entry {
        #[serde(rename = "t_ms")]
        pub t_ms: u64,
        #[serde(rename = "event")]
        pub event: Event,
    }

    /** Told apart by their `type`, which v1's and the added ones don't share */
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(untagged)]
    pub(crate) enum Event {
        V1(v1::Event<workout::v2::Workout>),
        Added(Added),
    }

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(tag = "type", deny_unknown_fields)]
    pub(crate) enum Added {
        /** Where in the workout it went on, ms from its start with what the rider had added */
        #[serde(rename = "skipped")]
        Skipped {
            #[serde(rename = "to_ms")]
            to_ms: u64,
        },
        /** What the rider did to the step being ridden */
        #[serde(rename = "step_changed")]
        StepChanged {
            #[serde(rename = "step")]
            step: StepRef,
            #[serde(rename = "action")]
            action: StepAction,
        },
        /** The target became a resistance, % of the trainer's range */
        #[serde(rename = "resistance_target")]
        ResistanceTarget {
            #[serde(rename = "percent")]
            percent: u8,
        },
    }

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct StepRef {
        /** Index of the workout's step that it is, or repeats: those with a duration, in order */
        #[serde(rename = "planned")]
        pub planned: usize,
        /** Where it starts in the workout as ridden, ms */
        #[serde(rename = "start_ms")]
        pub start_ms: u64,
    }

    /** Also a completed workout's */
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(tag = "type", deny_unknown_fields)]
    pub(crate) enum StepAction {
        #[serde(rename = "extended")]
        Extended {
            #[serde(rename = "by_ms")]
            by_ms: u64,
        },
        #[serde(rename = "held")]
        Held {},
        #[serde(rename = "let_go")]
        LetGo {},
        #[serde(rename = "repeated")]
        Repeated {
            #[serde(rename = "by_ms")]
            by_ms: u64,
        },
        #[serde(rename = "skipped")]
        Skipped {
            #[serde(rename = "left_ms")]
            left_ms: u64,
        },
        #[serde(rename = "power_offset")]
        PowerOffset {
            #[serde(rename = "watts")]
            watts: i16,
        },
        /** Percentage points */
        #[serde(rename = "resistance_offset")]
        ResistanceOffset {
            #[serde(rename = "percent")]
            percent: i16,
        },
        #[serde(rename = "erg_off")]
        ErgOff {
            #[serde(rename = "resistance_percent")]
            resistance_percent: u8,
        },
        #[serde(rename = "erg_on")]
        ErgOn {},
    }
}

impl TryFrom<&RecordingEvent> for v2::Event {
    type Error = CodecError;

    fn try_from(event: &RecordingEvent) -> Result<v2::Event, CodecError> {
        let event = match event {
            RecordingEvent::Started(start) => v1::Event::Started {
                workout: workout::v2::Workout::try_from(&start.workout)?,
                ftp_w: start.ftp_w,
                started_at: start.started_at,
            },
            RecordingEvent::Measurement(Measurement::Trainer(trainer)) => v1::Event::Trainer {
                power_w: trainer.power_w,
                cadence_rpm: finite("cadence", trainer.cadence_rpm)?,
                speed_kmh: finite("speed", trainer.speed_kmh)?,
                distance_m: trainer.distance_m,
            },
            RecordingEvent::Measurement(Measurement::HeartRate(bpm)) => {
                v1::Event::HeartRate { bpm: *bpm }
            }
            RecordingEvent::Workout(event) => match *event {
                WorkoutEvent::Paused => v1::Event::Paused {},
                WorkoutEvent::Resumed => v1::Event::Resumed {},
                WorkoutEvent::IntensityChanged(intensity) => v1::Event::IntensityChanged {
                    intensity: intensity.into(),
                },
                WorkoutEvent::Skipped { to_ms } => {
                    return Ok(v2::Event::Added(v2::Added::Skipped { to_ms }))
                }
                WorkoutEvent::StepChanged { step, action } => {
                    return Ok(v2::Event::Added(v2::Added::StepChanged {
                        step: step.into(),
                        action: action.into(),
                    }))
                }
                WorkoutEvent::TargetChanged(Target::Resistance(percent)) => {
                    return Ok(v2::Event::Added(v2::Added::ResistanceTarget { percent }))
                }
                WorkoutEvent::TargetChanged(Target::Power(watts)) => v1::Event::TargetChanged {
                    power_w: Some(watts),
                },
                WorkoutEvent::TargetChanged(Target::Free) => {
                    v1::Event::TargetChanged { power_w: None }
                }
                WorkoutEvent::Ended(phase) => v1::Event::Ended {
                    phase: phase.into(),
                },
            },
        };
        Ok(v2::Event::V1(event))
    }
}

impl From<v2::Event> for RecordingEvent {
    fn from(event: v2::Event) -> RecordingEvent {
        match event {
            v2::Event::V1(event) => event.into(),
            v2::Event::Added(v2::Added::Skipped { to_ms }) => {
                RecordingEvent::Workout(WorkoutEvent::Skipped { to_ms })
            }
            v2::Event::Added(v2::Added::StepChanged { step, action }) => {
                RecordingEvent::Workout(WorkoutEvent::StepChanged {
                    step: step.into(),
                    action: action.into(),
                })
            }
            v2::Event::Added(v2::Added::ResistanceTarget { percent }) => {
                RecordingEvent::Workout(WorkoutEvent::TargetChanged(Target::Resistance(percent)))
            }
        }
    }
}

impl<W: Into<Workout>> From<v1::Event<W>> for RecordingEvent {
    fn from(event: v1::Event<W>) -> RecordingEvent {
        match event {
            v1::Event::Started {
                workout,
                ftp_w,
                started_at,
            } => RecordingEvent::Started(RecordingStart {
                workout: workout.into(),
                ftp_w,
                started_at,
            }),
            v1::Event::Trainer {
                power_w,
                cadence_rpm,
                speed_kmh,
                distance_m,
            } => RecordingEvent::Measurement(Measurement::Trainer(TrainerMeasurement {
                power_w,
                cadence_rpm,
                speed_kmh,
                distance_m,
            })),
            v1::Event::HeartRate { bpm } => {
                RecordingEvent::Measurement(Measurement::HeartRate(bpm))
            }
            v1::Event::Paused {} => RecordingEvent::Workout(WorkoutEvent::Paused),
            v1::Event::Resumed {} => RecordingEvent::Workout(WorkoutEvent::Resumed),
            v1::Event::IntensityChanged { intensity } => {
                RecordingEvent::Workout(WorkoutEvent::IntensityChanged(intensity.into()))
            }
            v1::Event::TargetChanged { power_w } => {
                let target = power_w.map_or(Target::Free, Target::Power);
                RecordingEvent::Workout(WorkoutEvent::TargetChanged(target))
            }
            v1::Event::Ended { phase } => {
                RecordingEvent::Workout(WorkoutEvent::Ended(phase.into()))
            }
        }
    }
}

impl From<StepRef> for v2::StepRef {
    fn from(step: StepRef) -> v2::StepRef {
        v2::StepRef {
            planned: step.planned,
            start_ms: step.start_ms,
        }
    }
}

impl From<v2::StepRef> for StepRef {
    fn from(step: v2::StepRef) -> StepRef {
        StepRef {
            planned: step.planned,
            start_ms: step.start_ms,
        }
    }
}

impl From<StepAction> for v2::StepAction {
    fn from(action: StepAction) -> v2::StepAction {
        match action {
            StepAction::Extended { by_ms } => v2::StepAction::Extended { by_ms },
            StepAction::Held => v2::StepAction::Held {},
            StepAction::LetGo => v2::StepAction::LetGo {},
            StepAction::Repeated { by_ms } => v2::StepAction::Repeated { by_ms },
            StepAction::Skipped { left_ms } => v2::StepAction::Skipped { left_ms },
            StepAction::OffsetChanged(StepOffset::Power(watts)) => {
                v2::StepAction::PowerOffset { watts }
            }
            StepAction::OffsetChanged(StepOffset::Resistance(percent)) => {
                v2::StepAction::ResistanceOffset { percent }
            }
            StepAction::ErgOff { resistance } => v2::StepAction::ErgOff {
                resistance_percent: resistance,
            },
            StepAction::ErgOn => v2::StepAction::ErgOn {},
        }
    }
}

impl From<v2::StepAction> for StepAction {
    fn from(action: v2::StepAction) -> StepAction {
        match action {
            v2::StepAction::Extended { by_ms } => StepAction::Extended { by_ms },
            v2::StepAction::Held {} => StepAction::Held,
            v2::StepAction::LetGo {} => StepAction::LetGo,
            v2::StepAction::Repeated { by_ms } => StepAction::Repeated { by_ms },
            v2::StepAction::Skipped { left_ms } => StepAction::Skipped { left_ms },
            v2::StepAction::PowerOffset { watts } => {
                StepAction::OffsetChanged(StepOffset::Power(watts))
            }
            v2::StepAction::ResistanceOffset { percent } => {
                StepAction::OffsetChanged(StepOffset::Resistance(percent))
            }
            v2::StepAction::ErgOff { resistance_percent } => StepAction::ErgOff {
                resistance: resistance_percent,
            },
            v2::StepAction::ErgOn {} => StepAction::ErgOn,
        }
    }
}

impl From<Phase> for v1::Phase {
    fn from(phase: Phase) -> v1::Phase {
        match phase {
            Phase::Running => v1::Phase::Running,
            Phase::Paused => v1::Phase::Paused,
            Phase::Finished => v1::Phase::Finished,
            Phase::Stopped => v1::Phase::Stopped,
        }
    }
}

impl From<v1::Phase> for Phase {
    fn from(phase: v1::Phase) -> Phase {
        match phase {
            v1::Phase::Running => Phase::Running,
            v1::Phase::Paused => Phase::Paused,
            v1::Phase::Finished => Phase::Finished,
            v1::Phase::Stopped => Phase::Stopped,
        }
    }
}

/** A measured value that JSON can hold */
pub(crate) fn finite(what: &'static str, value: Option<f32>) -> Result<Option<f32>, CodecError> {
    match value {
        Some(value) if !value.is_finite() => Err(CodecError::NotFinite(what)),
        value => Ok(value),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use fiets_workout::{intensity::Intensity, workout_parser::Block};

    use super::*;

    const GOLDEN_V1: &str = include_str!("../../tests/fixtures/journal.v1.json");
    const GOLDEN_V2: &str = include_str!("../../tests/fixtures/journal.v2.json");

    #[test]
    fn the_v1_golden_file_decodes() {
        let decoded: Vec<TimedEvent> = golden_entries(GOLDEN_V1)
            .iter()
            .map(|entry| JournalCodec::decode(1, &entry.to_string()).unwrap())
            .collect();

        assert_eq!(decoded, golden_events());
    }

    #[test]
    fn the_v2_golden_file_decodes() {
        let decoded: Vec<TimedEvent> = golden_entries(GOLDEN_V2)
            .iter()
            .map(|entry| JournalCodec::decode(2, &entry.to_string()).unwrap())
            .collect();

        assert_eq!(decoded, golden_events_v2());
    }

    #[test]
    fn encodes_as_the_golden_file() {
        assert_eq!(
            JournalCodec::CURRENT,
            2,
            "compare with the current version's golden file"
        );
        for (event, golden) in golden_events_v2().iter().zip(golden_entries(GOLDEN_V2)) {
            let encoded = JournalCodec::encode(event).unwrap();

            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&encoded).unwrap(),
                golden
            );
        }
    }

    #[test]
    fn an_unknown_version_or_field_is_refused() {
        let paused = r#"{ "t_ms": 1, "event": { "type": "paused" } }"#;
        let extra = r#"{ "t_ms": 1, "event": { "type": "paused", "why": "coffee" } }"#;

        assert!(matches!(
            JournalCodec::decode(3, paused),
            Err(CodecError::UnknownVersion(3))
        ));
        for version in [1, 2] {
            assert!(matches!(
                JournalCodec::decode(version, extra),
                Err(CodecError::Json(_))
            ));
        }
    }

    #[test]
    fn a_value_that_is_not_finite_is_not_stored() {
        let event = RecordingEvent::Measurement(Measurement::Trainer(TrainerMeasurement {
            cadence_rpm: Some(f32::NAN),
            ..TrainerMeasurement::default()
        }));

        assert!(matches!(
            JournalCodec::encode(&(0, event)),
            Err(CodecError::NotFinite("cadence"))
        ));
    }

    proptest! {
        #[test]
        fn every_measurement_survives_encode_and_decode(
            t_ms in any::<u64>(),
            power_w in any::<Option<i16>>(),
            cadence_rpm in proptest::option::of(finite_f32()),
            speed_kmh in proptest::option::of(finite_f32()),
            distance_m in any::<Option<u32>>(),
            bpm in any::<Option<u16>>(),
        ) {
            let trainer = RecordingEvent::Measurement(Measurement::Trainer(TrainerMeasurement {
                power_w,
                cadence_rpm,
                speed_kmh,
                distance_m,
            }));
            let heart_rate = RecordingEvent::Measurement(Measurement::HeartRate(bpm));

            for event in [trainer, heart_rate] {
                let encoded = JournalCodec::encode(&(t_ms, event.clone())).unwrap();
                prop_assert_eq!(JournalCodec::decode(2, &encoded).unwrap(), (t_ms, event));
            }
        }

        #[test]
        fn decoding_arbitrary_text_never_panics(json in ".*") {
            let _ = JournalCodec::decode(1, &json);
            let _ = JournalCodec::decode(2, &json);
        }
    }

    fn finite_f32() -> impl Strategy<Value = f32> {
        any::<f32>().prop_filter("finite", |value| value.is_finite())
    }

    fn golden_entries(golden: &str) -> Vec<serde_json::Value> {
        serde_json::from_str(golden).unwrap()
    }

    fn golden_events_v2() -> Vec<TimedEvent> {
        let mut events = golden_events();
        let skipped = WorkoutEvent::Skipped { to_ms: 300_000 };
        events.push((150_000, RecordingEvent::Workout(skipped)));
        let resistance = WorkoutEvent::TargetChanged(Target::Resistance(60));
        events.push((160_000, RecordingEvent::Workout(resistance)));
        events.push((
            170_000,
            RecordingEvent::Started(RecordingStart {
                workout: Workout::new(
                    "Sprints",
                    vec![Block::Resistance {
                        duration_ms: 15_000,
                        percent: 60,
                        cadence: None,
                    }],
                ),
                ftp_w: 250,
                started_at: 1_761_475_200_000,
            }),
        ));
        let actions = [
            StepAction::Extended { by_ms: 30_000 },
            StepAction::Held,
            StepAction::LetGo,
            StepAction::Repeated { by_ms: 660_000 },
            StepAction::Skipped { left_ms: 45_500 },
            StepAction::OffsetChanged(StepOffset::Power(-10)),
            StepAction::OffsetChanged(StepOffset::Resistance(5)),
            StepAction::ErgOff { resistance: 40 },
            StepAction::ErgOn,
        ];
        events.extend(actions.map(|action| {
            let step = StepRef {
                planned: 3,
                start_ms: 960_000,
            };
            (
                180_000,
                RecordingEvent::Workout(WorkoutEvent::StepChanged { step, action }),
            )
        }));
        events
    }

    fn golden_events() -> Vec<TimedEvent> {
        let workout = |event| RecordingEvent::Workout(event);
        vec![
            (
                0,
                RecordingEvent::Started(RecordingStart {
                    workout: Workout {
                        name: "Sweet spot".into(),
                        blocks: vec![Block::FreeRide {
                            duration_ms: 600_000,
                            cadence: None,
                        }],
                        cues: vec![],
                    },
                    ftp_w: 250,
                    started_at: 1_761_475_200_000,
                }),
            ),
            (
                980,
                RecordingEvent::Measurement(Measurement::Trainer(TrainerMeasurement {
                    power_w: Some(201),
                    cadence_rpm: Some(88.5),
                    speed_kmh: None,
                    distance_m: Some(7),
                })),
            ),
            (
                1_010,
                RecordingEvent::Measurement(Measurement::HeartRate(Some(142))),
            ),
            (
                1_990,
                RecordingEvent::Measurement(Measurement::HeartRate(None)),
            ),
            (61_000, workout(WorkoutEvent::Paused)),
            (95_000, workout(WorkoutEvent::Resumed)),
            (
                100_000,
                workout(WorkoutEvent::IntensityChanged(Intensity::Offset(-10))),
            ),
            (
                100_000,
                workout(WorkoutEvent::IntensityChanged(Intensity::Percent(105))),
            ),
            (
                120_000,
                workout(WorkoutEvent::TargetChanged(Target::Power(262))),
            ),
            (130_000, workout(WorkoutEvent::TargetChanged(Target::Free))),
            (140_000, workout(WorkoutEvent::Ended(Phase::Finished))),
            (140_000, workout(WorkoutEvent::Ended(Phase::Stopped))),
        ]
    }
}
