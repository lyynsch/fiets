use std::time::Duration;

use fiets_workout::{
    intensity::Intensity,
    live_plan::LiveStep,
    runner::{ErgOff, Phase, StepOffset},
    workout_parser::{Block, Cue},
};
use serde::{Deserialize, Serialize};

use crate::ride::workout::WorkoutProgress;

/**
 * A workout's progress (`get_workout_status`, WORKOUT_STATUS). `WorkoutProgress` in
 * src/workout/workoutProgress.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutProgressDto {
    pub phase: PhaseDto,
    /** Where in the workout: the time ridden plus what was skipped. Frozen while paused */
    pub elapsed_ms: u64,
    /** With what the rider added */
    pub total_ms: u64,
    /** W. None without a power target: a resistance, a free ride, a pause, or the workout ended */
    pub target_power: Option<u16>,
    /** % of the trainer's range, where it holds a resistance; None otherwise */
    pub target_resistance: Option<u8>,
    /** rpm, the rider's cadence target. None for none, while paused, or once ended */
    pub target_cadence: Option<u16>,
    /** The cue shown now. None for none, while paused, or once ended */
    pub cue: Option<String>,
    /** W, the FTP the workout was started with */
    pub ftp: u16,
    /** Applied to each power target, `target_power` included */
    pub intensity: IntensityDto,
    /**
     * Added to the current step's target, which includes it: W, or percentage points of
     * `target_resistance`; 0 from the next step on
     */
    pub step_offset: i16,
    /** Set while the rider has ERG off in a step with a power target */
    pub erg_off: Option<ErgOffDto>,
    /** The current step is held: it goes on, the time left standing still */
    pub held: bool,
    /** How much longer repeating the current step now makes the workout; 0 once it has ended */
    pub repeat_ms: u64,
    /** The steps as they are now; null while they are the workout's, nothing added */
    pub steps: Option<Vec<LiveStepDto>>,
    /** Paused until the rider pedals, not by them */
    pub waits_for_pedalling: bool,
    /** Paused until the rider pedals for the first time: the workout hasn't started */
    pub waits_to_start: bool,
}

/**
 * `Cue`, both ways (`create_workout` and `update_workout` take it): a message for the rider,
 * `offsetMs` into the block at index `block` of the workout's blocks. `Cue` in
 * src/workout/workoutLibrary.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CueDto {
    pub block: usize,
    pub offset_ms: u64,
    pub message: String,
    /** ms; None: shown until the next one, at most 10 s */
    pub duration_ms: Option<u64>,
}

impl From<&Cue> for CueDto {
    fn from(cue: &Cue) -> CueDto {
        CueDto {
            block: cue.block,
            offset_ms: cue.offset_ms,
            message: cue.message.clone(),
            duration_ms: cue.duration_ms,
        }
    }
}

impl From<CueDto> for Cue {
    fn from(cue: CueDto) -> Cue {
        Cue {
            block: cue.block,
            offset_ms: cue.offset_ms,
            message: cue.message,
            duration_ms: cue.duration_ms,
        }
    }
}

/** `Phase` */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PhaseDto {
    Running,
    Paused,
    Finished,
    Stopped,
}

/**
 * `Intensity`, both ways (`set_workout_intensity` takes it): `{ kind: "offset" | "percent",
 * value }`.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
pub enum IntensityDto {
    /** W added to each power target, negative makes the workout easier */
    Offset(i16),
    /** % of each power target, 100 is the workout as planned */
    Percent(u16),
}

/** `LiveStep`: a step (an interval as the rider sees it) with what the rider added to it */
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveStepDto {
    /** Index of the workout's step that this is, or repeats: those with a duration, in order */
    pub planned: usize,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub added: Vec<AddedTimeDto>,
}

/** `AddedTime`: `atMs` ridden into the step, its target stays as it was for `durationMs` */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedTimeDto {
    pub at_ms: u64,
    pub duration_ms: u64,
}

/** `ErgOff` */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErgOffDto {
    /** %, held instead of the power, before the step's offset */
    pub resistance: u8,
    /** W, what ERG would hold now */
    pub planned_power: u16,
}

/** `StepOffset`, as `set_workout_step_offset` takes it: `{ kind: "power" | "resistance", value }` */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
pub enum StepOffsetDto {
    /** W */
    Power(i16),
    /** Percentage points */
    Resistance(i16),
}

/**
 * A workout block, tagged by `type`, both ways (`create_workout` and `update_workout` take
 * them). The fields keep their snake_case names. Powers are fractions of FTP; a cadence is rpm,
 * null for none. `asWorkoutBlock` and `toBlockDto` in src/workout/workoutBlocks.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type", deny_unknown_fields)]
pub enum BlockDto {
    SteadyState {
        duration_ms: u64,
        power: f64,
        cadence: Option<u16>,
    },
    Ramp {
        duration_ms: u64,
        power_low: f64,
        power_high: f64,
        cadence: Option<u16>,
    },
    Interval {
        repeat: u8,
        on_power: f64,
        on_duration_ms: u64,
        on_cadence: Option<u16>,
        off_power: f64,
        off_duration_ms: u64,
        off_cadence: Option<u16>,
    },
    FreeRide {
        duration_ms: u64,
        cadence: Option<u16>,
    },
    /** ERG off, the trainer at `percent` of its resistance range */
    Resistance {
        duration_ms: u64,
        percent: u8,
        cadence: Option<u16>,
    },
    /** A repeat group: `blocks` back to back, `repeat` times */
    Repeat { repeat: u8, blocks: Vec<BlockDto> },
}

impl From<&WorkoutProgress> for WorkoutProgressDto {
    fn from(progress: &WorkoutProgress) -> WorkoutProgressDto {
        WorkoutProgressDto {
            phase: progress.phase.into(),
            elapsed_ms: progress.elapsed_ms,
            total_ms: progress.total_ms,
            target_power: progress.target_power,
            target_resistance: progress.target_resistance,
            target_cadence: progress.target_cadence,
            cue: progress.cue.clone(),
            ftp: progress.ftp,
            intensity: progress.intensity.into(),
            step_offset: progress.step_offset,
            erg_off: progress.erg_off.map(ErgOffDto::from),
            held: progress.held,
            repeat_ms: progress.repeat_ms,
            steps: progress
                .steps
                .as_ref()
                .map(|steps| steps.iter().map(LiveStepDto::from).collect()),
            waits_for_pedalling: progress.waits_for_pedalling,
            waits_to_start: progress.waits_to_start,
        }
    }
}

impl From<Phase> for PhaseDto {
    fn from(phase: Phase) -> PhaseDto {
        match phase {
            Phase::Running => PhaseDto::Running,
            Phase::Paused => PhaseDto::Paused,
            Phase::Finished => PhaseDto::Finished,
            Phase::Stopped => PhaseDto::Stopped,
        }
    }
}

impl From<ErgOff> for ErgOffDto {
    fn from(erg_off: ErgOff) -> ErgOffDto {
        ErgOffDto {
            resistance: erg_off.resistance,
            planned_power: erg_off.planned_power,
        }
    }
}

impl From<&LiveStep> for LiveStepDto {
    fn from(step: &LiveStep) -> LiveStepDto {
        LiveStepDto {
            planned: step.planned,
            start_ms: millis(step.start),
            duration_ms: millis(step.end.saturating_sub(step.start)),
            added: step
                .added
                .iter()
                .map(|added| AddedTimeDto {
                    at_ms: millis(added.at),
                    duration_ms: millis(added.length),
                })
                .collect(),
        }
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

impl From<StepOffsetDto> for StepOffset {
    fn from(offset: StepOffsetDto) -> StepOffset {
        match offset {
            StepOffsetDto::Power(watts) => StepOffset::Power(watts),
            StepOffsetDto::Resistance(points) => StepOffset::Resistance(points),
        }
    }
}

impl From<Intensity> for IntensityDto {
    fn from(intensity: Intensity) -> IntensityDto {
        match intensity {
            Intensity::Offset(watts) => IntensityDto::Offset(watts),
            Intensity::Percent(percent) => IntensityDto::Percent(percent),
        }
    }
}

impl From<IntensityDto> for Intensity {
    fn from(intensity: IntensityDto) -> Intensity {
        match intensity {
            IntensityDto::Offset(watts) => Intensity::Offset(watts),
            IntensityDto::Percent(percent) => Intensity::Percent(percent),
        }
    }
}

impl From<&Block> for BlockDto {
    fn from(block: &Block) -> BlockDto {
        match block {
            Block::SteadyState {
                duration_ms,
                power,
                cadence,
            } => BlockDto::SteadyState {
                duration_ms: *duration_ms,
                power: *power,
                cadence: *cadence,
            },
            Block::Ramp {
                duration_ms,
                power_low,
                power_high,
                cadence,
            } => BlockDto::Ramp {
                duration_ms: *duration_ms,
                power_low: *power_low,
                power_high: *power_high,
                cadence: *cadence,
            },
            Block::Interval {
                repeat,
                on_power,
                on_duration_ms,
                on_cadence,
                off_power,
                off_duration_ms,
                off_cadence,
            } => BlockDto::Interval {
                repeat: *repeat,
                on_power: *on_power,
                on_duration_ms: *on_duration_ms,
                on_cadence: *on_cadence,
                off_power: *off_power,
                off_duration_ms: *off_duration_ms,
                off_cadence: *off_cadence,
            },
            Block::FreeRide {
                duration_ms,
                cadence,
            } => BlockDto::FreeRide {
                duration_ms: *duration_ms,
                cadence: *cadence,
            },
            Block::Resistance {
                duration_ms,
                percent,
                cadence,
            } => BlockDto::Resistance {
                duration_ms: *duration_ms,
                percent: *percent,
                cadence: *cadence,
            },
            Block::Repeat { repeat, blocks } => BlockDto::Repeat {
                repeat: *repeat,
                blocks: blocks.iter().map(BlockDto::from).collect(),
            },
        }
    }
}

impl From<BlockDto> for Block {
    fn from(block: BlockDto) -> Block {
        match block {
            BlockDto::SteadyState {
                duration_ms,
                power,
                cadence,
            } => Block::SteadyState {
                duration_ms,
                power,
                cadence,
            },
            BlockDto::Ramp {
                duration_ms,
                power_low,
                power_high,
                cadence,
            } => Block::Ramp {
                duration_ms,
                power_low,
                power_high,
                cadence,
            },
            BlockDto::Interval {
                repeat,
                on_power,
                on_duration_ms,
                on_cadence,
                off_power,
                off_duration_ms,
                off_cadence,
            } => Block::Interval {
                repeat,
                on_power,
                on_duration_ms,
                on_cadence,
                off_power,
                off_duration_ms,
                off_cadence,
            },
            BlockDto::FreeRide {
                duration_ms,
                cadence,
            } => Block::FreeRide {
                duration_ms,
                cadence,
            },
            BlockDto::Resistance {
                duration_ms,
                percent,
                cadence,
            } => Block::Resistance {
                duration_ms,
                percent,
                cadence,
            },
            BlockDto::Repeat { repeat, blocks } => Block::Repeat {
                repeat,
                blocks: blocks.into_iter().map(Block::from).collect(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use fiets_workout::live_plan::AddedTime;

    use super::*;

    #[test]
    fn progress_is_camel_case() {
        let progress = WorkoutProgress {
            phase: Phase::Paused,
            elapsed_ms: 1_000,
            total_ms: 60_000,
            target_power: None,
            target_resistance: Some(60),
            target_cadence: Some(90),
            cue: Some("Stay seated".into()),
            ftp: 250,
            intensity: Intensity::Offset(-10),
            step_offset: 5,
            erg_off: Some(ErgOff {
                resistance: 55,
                planned_power: 240,
            }),
            held: true,
            repeat_ms: 30_000,
            steps: Some(Arc::new([LiveStep {
                start: Duration::from_secs(5),
                end: Duration::from_secs(60),
                planned: 1,
                added: vec![AddedTime {
                    at: Duration::from_secs(10),
                    length: Duration::from_secs(30),
                }],
            }])),
            waits_for_pedalling: true,
            waits_to_start: false,
        };

        assert_eq!(
            serde_json::to_value(WorkoutProgressDto::from(&progress)).unwrap(),
            serde_json::json!({
                "phase": "paused",
                "elapsedMs": 1_000,
                "totalMs": 60_000,
                "targetPower": null,
                "targetResistance": 60,
                "targetCadence": 90,
                "cue": "Stay seated",
                "ftp": 250,
                "intensity": { "kind": "offset", "value": -10 },
                "stepOffset": 5,
                "ergOff": { "resistance": 55, "plannedPower": 240 },
                "held": true,
                "repeatMs": 30_000,
                "steps": [{
                    "planned": 1,
                    "startMs": 5_000,
                    "durationMs": 55_000,
                    "added": [{ "atMs": 10_000, "durationMs": 30_000 }],
                }],
                "waitsForPedalling": true,
                "waitsToStart": false,
            })
        );
    }

    #[test]
    fn an_intensity_comes_from_the_frontend_tagged_by_kind() {
        let json = serde_json::json!({ "kind": "percent", "value": 105 });

        let intensity: IntensityDto = serde_json::from_value(json).unwrap();

        assert_eq!(Intensity::from(intensity), Intensity::Percent(105));
    }

    #[test]
    fn a_step_offset_comes_from_the_frontend_tagged_by_what_it_is_for() {
        let json = serde_json::json!({ "kind": "resistance", "value": -5 });

        let offset: StepOffsetDto = serde_json::from_value(json).unwrap();

        assert_eq!(StepOffset::from(offset), StepOffset::Resistance(-5));
    }

    #[test]
    fn blocks_are_tagged_by_type_with_snake_case_fields() {
        let ramp = Block::Ramp {
            duration_ms: 60_000,
            power_low: 0.5,
            power_high: 0.75,
            cadence: None,
        };

        assert_eq!(
            serde_json::to_value(BlockDto::from(&ramp)).unwrap(),
            serde_json::json!({
                "type": "ramp",
                "duration_ms": 60_000,
                "power_low": 0.5,
                "power_high": 0.75,
                "cadence": null,
            })
        );
    }

    #[test]
    fn a_resistance_block_goes_both_ways() {
        let json = serde_json::json!({
            "type": "resistance", "duration_ms": 15_000, "percent": 60, "cadence": null
        });

        let dto: BlockDto = serde_json::from_value(json.clone()).unwrap();
        let block = Block::from(dto);

        assert_eq!(
            block,
            Block::Resistance {
                duration_ms: 15_000,
                percent: 60,
                cadence: None
            }
        );
        assert_eq!(serde_json::to_value(BlockDto::from(&block)).unwrap(), json);
    }

    #[test]
    fn blocks_come_from_the_editor_with_repeat_groups_and_cadences() {
        let json = serde_json::json!([
            { "type": "steadyState", "duration_ms": 600_000, "power": 0.6, "cadence": null },
            {
                "type": "repeat",
                "repeat": 3,
                "blocks": [
                    {
                        "type": "interval",
                        "repeat": 2,
                        "on_power": 1.2,
                        "on_duration_ms": 30_000,
                        "on_cadence": 110,
                        "off_power": 0.5,
                        "off_duration_ms": 30_000,
                        "off_cadence": null
                    },
                    { "type": "freeRide", "duration_ms": 60_000, "cadence": 85 }
                ]
            }
        ]);

        let blocks: Vec<BlockDto> = serde_json::from_value(json.clone()).unwrap();
        let blocks: Vec<Block> = blocks.into_iter().map(Block::from).collect();

        assert_eq!(
            blocks,
            vec![
                Block::SteadyState {
                    duration_ms: 600_000,
                    power: 0.6,
                    cadence: None,
                },
                Block::Repeat {
                    repeat: 3,
                    blocks: vec![
                        Block::Interval {
                            repeat: 2,
                            on_power: 1.2,
                            on_duration_ms: 30_000,
                            on_cadence: Some(110),
                            off_power: 0.5,
                            off_duration_ms: 30_000,
                            off_cadence: None,
                        },
                        Block::FreeRide {
                            duration_ms: 60_000,
                            cadence: Some(85),
                        },
                    ],
                },
            ]
        );
        let sent: Vec<BlockDto> = blocks.iter().map(BlockDto::from).collect();
        assert_eq!(
            serde_json::to_value(sent).unwrap(),
            json,
            "and back as they came"
        );
    }

    #[test]
    fn a_block_with_an_unknown_type_or_field_is_refused() {
        for json in [
            serde_json::json!({ "type": "warmup", "duration_ms": 1 }),
            serde_json::json!({ "type": "freeRide", "duration_ms": 1, "rpm": 90 }),
            serde_json::json!({ "type": "freeRide", "durationMs": 1 }),
        ] {
            assert!(
                serde_json::from_value::<BlockDto>(json.clone()).is_err(),
                "{json}"
            );
        }
    }
}
