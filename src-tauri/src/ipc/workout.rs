use serde::{Deserialize, Serialize};
use velo_workout::{intensity::Intensity, runner::Phase, workout_parser::Block};

use crate::ride::workout::WorkoutProgress;

/**
 * A workout's progress (`get_workout_status`, WORKOUT_STATUS). `WorkoutProgress` in
 * src/workout/workoutProgress.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutProgressDto {
    pub phase: PhaseDto,
    /** Workout time, frozen while paused */
    pub elapsed_ms: u64,
    pub total_ms: u64,
    /** W. None while the trainer rides freely: a free ride, a pause, or the workout ended */
    pub target_power: Option<u16>,
    /** W, the FTP the workout was started with */
    pub ftp: u16,
    /** Applied to each power target, `target_power` included */
    pub intensity: IntensityDto,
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
 * A workout block, tagged by `type`. The fields keep their snake_case names.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum BlockDto {
    SteadyState {
        duration_ms: u64,
        power: f64,
    },
    Ramp {
        duration_ms: u64,
        power_low: f64,
        power_high: f64,
    },
    Interval {
        repeat: u8,
        on_power: f64,
        on_duration_ms: u64,
        off_power: f64,
        off_duration_ms: u64,
    },
    FreeRide {
        duration_ms: u64,
    },
}

impl From<&WorkoutProgress> for WorkoutProgressDto {
    fn from(progress: &WorkoutProgress) -> WorkoutProgressDto {
        WorkoutProgressDto {
            phase: progress.phase.into(),
            elapsed_ms: progress.elapsed_ms,
            total_ms: progress.total_ms,
            target_power: progress.target_power,
            ftp: progress.ftp,
            intensity: progress.intensity.into(),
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
        match *block {
            Block::SteadyState { duration_ms, power } => {
                BlockDto::SteadyState { duration_ms, power }
            }
            Block::Ramp {
                duration_ms,
                power_low,
                power_high,
            } => BlockDto::Ramp {
                duration_ms,
                power_low,
                power_high,
            },
            Block::Interval {
                repeat,
                on_power,
                on_duration_ms,
                off_power,
                off_duration_ms,
            } => BlockDto::Interval {
                repeat,
                on_power,
                on_duration_ms,
                off_power,
                off_duration_ms,
            },
            Block::FreeRide { duration_ms } => BlockDto::FreeRide { duration_ms },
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
            ftp: 250,
            intensity: Intensity::Offset(-10),
        };

        assert_eq!(
            serde_json::to_value(WorkoutProgressDto::from(&progress)).unwrap(),
            serde_json::json!({
                "phase": "paused",
                "elapsedMs": 1_000,
                "totalMs": 60_000,
                "targetPower": null,
                "ftp": 250,
                "intensity": { "kind": "offset", "value": -10 },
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
        };

        assert_eq!(
            serde_json::to_value(BlockDto::from(&ramp)).unwrap(),
            serde_json::json!({
                "type": "ramp",
                "duration_ms": 60_000,
                "power_low": 0.5,
                "power_high": 0.75,
            })
        );
    }
}
