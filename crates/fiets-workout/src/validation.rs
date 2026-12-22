use std::fmt;

use thiserror::Error;

use crate::workout_parser::{Block, Cue};

/** The highest power a block may ask for, as a fraction of FTP */
pub const MAX_POWER: f64 = 10.0;
/** % of the trainer's range, the highest resistance a block may ask for */
pub const MAX_RESISTANCE: u8 = 100;
/** rpm, the range a cadence target must be in */
pub const CADENCE_RANGE: std::ops::RangeInclusive<u16> = 20..=200;
/** ms, how long a whole workout may last: a day */
pub const MAX_DURATION_MS: u64 = 24 * 60 * 60 * 1_000;
/** How long a cue's message may be, in characters */
pub const MAX_CUE_CHARS: usize = 500;

/**
 * What is wrong with a workout's blocks. Imported files aren't held to these rules (a file may
 * have empty blocks, which the plan skips); a workout made or changed in the editor is.
 */
#[derive(Debug, Clone, PartialEq, Error)]
pub enum WorkoutValidationError {
    #[error("A workout needs at least one block.")]
    NoBlocks,
    #[error("Block {0} needs a duration.")]
    NoDuration(BlockPosition),
    #[error("Block {0} must repeat at least once.")]
    NoRepeats(BlockPosition),
    #[error("Block {0} has a power below 0 or above 1000 % of FTP.")]
    InvalidPower(BlockPosition),
    #[error("Block {0} has a resistance above {max} %.", max = MAX_RESISTANCE)]
    InvalidResistance(BlockPosition),
    #[error(
        "Block {position} has a cadence target outside {min} to {max} rpm.",
        min = CADENCE_RANGE.start(),
        max = CADENCE_RANGE.end()
    )]
    InvalidCadence { position: BlockPosition },
    #[error("Repeat group {0} has no blocks.")]
    EmptyGroup(BlockPosition),
    #[error("Repeat group {0} is inside another repeat group, which Fiets doesn't support.")]
    NestedGroup(BlockPosition),
    #[error("The workout lasts longer than 24 hours.")]
    TooLong,
    #[error("Cue {0} has no message.")]
    EmptyCue(usize),
    #[error("Cue {0} is longer than {max} characters.", max = MAX_CUE_CHARS)]
    LongCue(usize),
}

/**
 * Where a block is, counted from 1 as the editor shows it: "3", or "2.1" for the first block
 * of the repeat group at 2.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockPosition(Vec<usize>);

impl fmt::Display for BlockPosition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = self.0.iter().map(|index| (index + 1).to_string()).collect();
        f.write_str(&parts.join("."))
    }
}

/**
 * Checks that every block can be ridden as the editor means it: a duration, at least one
 * repeat, powers from 0 to `MAX_POWER`, a resistance up to
 * `MAX_RESISTANCE`, cadences in `CADENCE_RANGE`, repeat groups with blocks
 * and none inside another, and no more than `MAX_DURATION_MS` in all. The first problem found
 * is returned.
 */
pub fn validate_blocks(blocks: &[Block]) -> Result<(), WorkoutValidationError> {
    if blocks.is_empty() {
        return Err(WorkoutValidationError::NoBlocks);
    }
    check_blocks(blocks, &[])?;
    let total = blocks
        .iter()
        .map(Block::duration_ms)
        .fold(0, u64::saturating_add);
    if total > MAX_DURATION_MS {
        return Err(WorkoutValidationError::TooLong);
    }
    Ok(())
}

/**
 * Checks that every cue has a message of at most `MAX_CUE_CHARS`. The first problem found is
 * returned, the cue counted from 1. A cue past its block's end is no error: `fitting_cues`
 * drops it, as when the block was made shorter.
 */
pub fn validate_cues(cues: &[Cue]) -> Result<(), WorkoutValidationError> {
    for (index, cue) in cues.iter().enumerate() {
        if cue.message.trim().is_empty() {
            return Err(WorkoutValidationError::EmptyCue(index + 1));
        }
        if cue.message.chars().count() > MAX_CUE_CHARS {
            return Err(WorkoutValidationError::LongCue(index + 1));
        }
    }
    Ok(())
}

fn check_blocks(blocks: &[Block], group: &[usize]) -> Result<(), WorkoutValidationError> {
    for (index, block) in blocks.iter().enumerate() {
        let mut path = group.to_vec();
        path.push(index);
        check_block(block, BlockPosition(path))?;
    }
    Ok(())
}

fn check_block(block: &Block, position: BlockPosition) -> Result<(), WorkoutValidationError> {
    use WorkoutValidationError as E;

    let power_ok = |power: f64| (0.0..=MAX_POWER).contains(&power);
    let cadence_ok = |cadence: Option<u16>| cadence.is_none_or(|rpm| CADENCE_RANGE.contains(&rpm));
    let (durations, powers, cadences): (Vec<u64>, Vec<f64>, Vec<Option<u16>>) = match block {
        Block::SteadyState {
            duration_ms,
            power,
            cadence,
        } => (vec![*duration_ms], vec![*power], vec![*cadence]),
        Block::Ramp {
            duration_ms,
            power_low,
            power_high,
            cadence,
        } => (
            vec![*duration_ms],
            vec![*power_low, *power_high],
            vec![*cadence],
        ),
        Block::Interval {
            repeat,
            on_power,
            on_duration_ms,
            on_cadence,
            off_power,
            off_duration_ms,
            off_cadence,
        } => {
            if *repeat == 0 {
                return Err(E::NoRepeats(position));
            }
            (
                vec![*on_duration_ms, *off_duration_ms],
                vec![*on_power, *off_power],
                vec![*on_cadence, *off_cadence],
            )
        }
        Block::FreeRide {
            duration_ms,
            cadence,
        } => (vec![*duration_ms], vec![], vec![*cadence]),
        Block::Resistance {
            duration_ms,
            percent,
            cadence,
        } => {
            if *percent > MAX_RESISTANCE {
                return Err(E::InvalidResistance(position));
            }
            (vec![*duration_ms], vec![], vec![*cadence])
        }
        Block::Repeat { repeat, blocks } => {
            if position.0.len() > 1 {
                return Err(E::NestedGroup(position));
            }
            if *repeat == 0 {
                return Err(E::NoRepeats(position));
            }
            if blocks.is_empty() {
                return Err(E::EmptyGroup(position));
            }
            return check_blocks(blocks, &position.0);
        }
    };

    if durations.contains(&0) {
        return Err(E::NoDuration(position));
    }
    // NaN fails the range check too.
    if !powers.into_iter().all(power_ok) {
        return Err(E::InvalidPower(position));
    }
    if !cadences.into_iter().all(cadence_ok) {
        return Err(E::InvalidCadence { position });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resistance_is_at_most_100_percent() {
        let resistance = |percent| Block::Resistance {
            duration_ms: 1_000,
            percent,
            cadence: None,
        };

        assert_eq!(validate_blocks(&[resistance(0), resistance(100)]), Ok(()));
        let error = validate_blocks(&[resistance(0), resistance(101)]).unwrap_err();
        assert_eq!(error.to_string(), "Block 2 has a resistance above 100 %.");
    }

    #[test]
    fn a_cue_needs_a_message_of_at_most_500_characters() {
        let cue = |message: String| Cue {
            block: 0,
            offset_ms: 0,
            message,
            duration_ms: None,
        };

        assert_eq!(
            validate_cues(&[cue("Go".into()), cue("x".repeat(500))]),
            Ok(())
        );
        assert_eq!(
            validate_cues(&[cue("Go".into()), cue(" \t".into())]),
            Err(WorkoutValidationError::EmptyCue(2))
        );
        assert_eq!(
            validate_cues(&[cue("é".repeat(501))]),
            Err(WorkoutValidationError::LongCue(1))
        );
    }

    #[test]
    fn a_workout_made_in_the_editor_is_valid() {
        let blocks = vec![
            steady(600_000, 0.6),
            Block::Repeat {
                repeat: 4,
                blocks: vec![
                    Block::SteadyState {
                        duration_ms: 240_000,
                        power: 1.05,
                        cadence: Some(95),
                    },
                    Block::FreeRide {
                        duration_ms: 120_000,
                        cadence: None,
                    },
                ],
            },
            Block::Ramp {
                duration_ms: 300_000,
                power_low: 0.7,
                power_high: 0.3,
                cadence: Some(85),
            },
        ];

        assert_eq!(validate_blocks(&blocks), Ok(()));
    }

    #[test]
    fn a_workout_needs_a_block() {
        assert_eq!(validate_blocks(&[]), Err(WorkoutValidationError::NoBlocks));
    }

    #[test]
    fn each_problem_names_the_block_counted_from_one() {
        for (blocks, message) in [
            (
                vec![steady(60_000, 1.0), steady(0, 1.0)],
                "Block 2 needs a duration.",
            ),
            (
                vec![steady(60_000, -0.1)],
                "Block 1 has a power below 0 or above 1000 % of FTP.",
            ),
            (
                vec![steady(60_000, 10.5)],
                "Block 1 has a power below 0 or above 1000 % of FTP.",
            ),
            (
                vec![steady(60_000, f64::NAN)],
                "Block 1 has a power below 0 or above 1000 % of FTP.",
            ),
            (
                vec![Block::FreeRide {
                    duration_ms: 1_000,
                    cadence: Some(10),
                }],
                "Block 1 has a cadence target outside 20 to 200 rpm.",
            ),
            (
                vec![interval(0, 30_000, 30_000)],
                "Block 1 must repeat at least once.",
            ),
            (vec![interval(3, 30_000, 0)], "Block 1 needs a duration."),
            (
                vec![group(2, vec![steady(1_000, 1.0), steady(0, 1.0)])],
                "Block 1.2 needs a duration.",
            ),
            (
                vec![group(0, vec![steady(1_000, 1.0)])],
                "Block 1 must repeat at least once.",
            ),
            (
                vec![steady(1_000, 1.0), group(2, vec![])],
                "Repeat group 2 has no blocks.",
            ),
            (
                vec![group(2, vec![group(2, vec![steady(1_000, 1.0)])])],
                "Repeat group 1.1 is inside another repeat group, which Fiets doesn't support.",
            ),
        ] {
            let error = validate_blocks(&blocks).unwrap_err();

            assert_eq!(error.to_string(), message, "{blocks:?}");
        }
    }

    #[test]
    fn a_workout_may_last_a_day_but_not_longer() {
        let day = vec![group(24, vec![steady(3_600_000, 0.5)])];
        let longer = vec![steady(MAX_DURATION_MS, 0.5), steady(1, 0.5)];

        assert_eq!(validate_blocks(&day), Ok(()));
        assert_eq!(
            validate_blocks(&longer),
            Err(WorkoutValidationError::TooLong)
        );
    }

    fn steady(duration_ms: u64, power: f64) -> Block {
        Block::SteadyState {
            duration_ms,
            power,
            cadence: None,
        }
    }

    fn interval(repeat: u8, on_duration_ms: u64, off_duration_ms: u64) -> Block {
        Block::Interval {
            repeat,
            on_power: 1.2,
            on_duration_ms,
            on_cadence: Some(100),
            off_power: 0.5,
            off_duration_ms,
            off_cadence: None,
        }
    }

    fn group(repeat: u8, blocks: Vec<Block>) -> Block {
        Block::Repeat { repeat, blocks }
    }
}
