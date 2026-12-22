use fiets_workout::{
    intensity::Intensity,
    runner::Phase,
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
    pub total_ms: u64,
    /** W. None while the trainer rides freely: a free ride, a pause, or the workout ended */
    pub target_power: Option<u16>,
    /** rpm, the rider's cadence target. None for none, while paused, or once ended */
    pub target_cadence: Option<u16>,
    /** The cue shown now. None for none, while paused, or once ended */
    pub cue: Option<String>,
    /** W, the FTP the workout was started with */
    pub ftp: u16,
    /** Applied to each power target, `target_power` included */
    pub intensity: IntensityDto,
    /** W added to the current step's targets, `target_power` included; 0 from the next step on */
    pub step_offset: i16,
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
            target_cadence: progress.target_cadence,
            cue: progress.cue.clone(),
            ftp: progress.ftp,
            intensity: progress.intensity.into(),
            step_offset: progress.step_offset,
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
            BlockDto::Repeat { repeat, blocks } => Block::Repeat {
                repeat,
                blocks: blocks.into_iter().map(Block::from).collect(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_camel_case() {
        let progress = WorkoutProgress {
            phase: Phase::Paused,
            elapsed_ms: 1_000,
            total_ms: 60_000,
            target_power: None,
            target_cadence: Some(90),
            cue: Some("Stay seated".into()),
            ftp: 250,
            intensity: Intensity::Offset(-10),
            step_offset: 5,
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
                "targetCadence": 90,
                "cue": "Stay seated",
                "ftp": 250,
                "intensity": { "kind": "offset", "value": -10 },
                "stepOffset": 5,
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
