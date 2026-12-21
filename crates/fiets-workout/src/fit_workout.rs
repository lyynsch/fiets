//! Reads a FIT workout file, the format Garmin, Wahoo and TrainingPeaks write structured
//! workouts in: a `workout` message with the name and a `workout_step` per step. A step lasts a
//! time and targets a power (in % of FTP or in watts), optionally a cadence beside it; a repeat
//! step runs the steps from an earlier one again. A step's name and notes are shown to the
//! rider as it starts. Field numbers and enums are the FIT SDK profile's.
//!
//! Only what a workout file needs is decoded, from the messages' definitions: either byte
//! order, developer fields skipped, compressed timestamp headers. The file's CRC is checked.

use thiserror::Error;

use crate::fit::crc;
use crate::workout_parser::{fitting_cues, Block, Cue, Workout};

static LOGGER_TARGET: &str = "FitWorkout";

mod mesg {
    pub const FILE_ID: u16 = 0;
    pub const WORKOUT: u16 = 26;
    pub const WORKOUT_STEP: u16 = 27;
}

/** The FIT `file` enum's workout */
const FILE_WORKOUT: u64 = 5;
/** A custom power target above this is watts + 1000, else % of FTP */
const WATTS_OFFSET: u64 = 1_000;
const MESSAGE_INDEX: u8 = 254;
/** The step number in a `message_index`; the top bits are flags */
const MESSAGE_INDEX_MASK: u64 = 0x0FFF;

/** The `workout_step` fields Fiets reads */
mod step_field {
    pub const NAME: u8 = 0;
    pub const DURATION_TYPE: u8 = 1;
    pub const DURATION_VALUE: u8 = 2;
    pub const TARGET_TYPE: u8 = 3;
    pub const TARGET_VALUE: u8 = 4;
    pub const CUSTOM_TARGET_LOW: u8 = 5;
    pub const CUSTOM_TARGET_HIGH: u8 = 6;
    pub const NOTES: u8 = 8;
    pub const SECONDARY_TARGET_TYPE: u8 = 19;
    pub const SECONDARY_CUSTOM_TARGET_LOW: u8 = 21;
    pub const SECONDARY_CUSTOM_TARGET_HIGH: u8 = 22;
}

/** The FIT `wkt_step_duration` enum, as far as Fiets runs it */
mod duration {
    pub const TIME: u64 = 0;
    pub const REPEAT_UNTIL_STEPS_COMPLETE: u64 = 6;
}

/** The FIT `wkt_step_target` enum */
mod target {
    pub const SPEED: u64 = 0;
    pub const HEART_RATE: u64 = 1;
    pub const OPEN: u64 = 2;
    pub const CADENCE: u64 = 3;
    pub const POWER: u64 = 4;
    pub const GRADE: u64 = 5;
    pub const RESISTANCE: u64 = 6;
    pub const POWER_3S: u64 = 7;
    pub const POWER_10S: u64 = 8;
    pub const POWER_30S: u64 = 9;
    pub const POWER_LAP: u64 = 10;
}

#[derive(Debug, Clone, Error, PartialEq)]
pub enum FitWorkoutError {
    #[error("The file isn't a FIT file.")]
    NotFit,
    #[error("The FIT file is damaged: {0}.")]
    Damaged(&'static str),
    #[error("The FIT file isn't a workout (its file type is {0}).")]
    NotAWorkout(u64),
    #[error("The FIT file has no workout steps.")]
    NoSteps,
    #[error("Step {step} lasts until {until}. Fiets runs steps that last a set time.")]
    UnsupportedDuration { step: u64, until: &'static str },
    #[error("Step {step} targets {target}. Fiets runs power targets.")]
    UnsupportedTarget { step: u64, target: &'static str },
    #[error(
        "Step {step} targets power zone {zone}. Fiets needs its power in % of FTP or in watts."
    )]
    PowerZone { step: u64, zone: u64 },
    #[error("Step {step} has a power target without a power.")]
    MissingPower { step: u64 },
    #[error("Step {step} repeats steps that don't come before it, or {count} times.")]
    InvalidRepeat { step: u64, count: u64 },
    #[error("The workout has powers in watts. Set your FTP in the profile first, so Fiets can turn them into % of FTP.")]
    NeedsFtp,
}

/**
 * Whether `bytes` start with a FIT file header.
 */
pub fn is_fit_file(bytes: &[u8]) -> bool {
    bytes.get(8..12) == Some(b".FIT")
}

/**
 * Decodes a FIT workout file. The name comes from its `workout` message, or is
 * `fallback_name`. A power range is ridden at its middle, watts as a fraction of `rider_ftp`.
 * A repeat inside a repeat is written out in the outer one, which Fiets' repeat groups can't
 * hold.
 */
pub fn decode_workout(
    bytes: &[u8],
    fallback_name: &str,
    rider_ftp: Option<u16>,
) -> Result<Workout, FitWorkoutError> {
    let messages = FitReader::messages(bytes)?;

    if let Some(file_type) = messages
        .iter()
        .find(|message| message.global == mesg::FILE_ID)
        .and_then(|file_id| file_id.number(0))
    {
        if file_type != FILE_WORKOUT {
            return Err(FitWorkoutError::NotAWorkout(file_type));
        }
    }
    let name = messages
        .iter()
        .find(|message| message.global == mesg::WORKOUT)
        .and_then(|workout| workout.text(8))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| fallback_name.to_owned());

    let mut steps: Vec<(u64, &Message)> = messages
        .iter()
        .filter(|message| message.global == mesg::WORKOUT_STEP)
        .enumerate()
        .map(|(position, step)| {
            let index = step
                .number(MESSAGE_INDEX)
                .map_or(position as u64, |index| index & MESSAGE_INDEX_MASK);
            (index, step)
        })
        .collect();
    if steps.is_empty() {
        return Err(FitWorkoutError::NoSteps);
    }
    steps.sort_by_key(|&(index, _)| index);

    let (blocks, cues) = StepBlocks::new(rider_ftp).blocks(&steps)?;
    log::debug!(target: &LOGGER_TARGET, "Found {} blocks in {} steps and {} cues", blocks.len(), steps.len(), cues.len());
    Ok(Workout { name, blocks, cues })
}

/**
 * Turns the steps into blocks, each with the index of the step it starts at, so a repeat can
 * find the steps it goes back to.
 */
struct StepBlocks {
    rider_ftp: Option<u16>,
    blocks: Vec<StepBlock>,
}

/** A block, the index of the step it starts at, and its steps' messages */
struct StepBlock {
    index: u64,
    block: Block,
    /** ms from the start of the block, and the message, in time order */
    cues: Vec<(u64, String)>,
}

/** A step's name and notes as one message, None if it has neither */
fn step_message(step: &Message) -> Option<String> {
    let name = step.text(step_field::NAME).filter(|text| !text.is_empty());
    let notes = step.text(step_field::NOTES).filter(|text| !text.is_empty());
    match (name, notes) {
        (Some(name), Some(notes)) => Some(format!("{name}: {notes}")),
        (name, notes) => name.or(notes),
    }
}

impl StepBlocks {
    fn new(rider_ftp: Option<u16>) -> StepBlocks {
        StepBlocks {
            rider_ftp,
            blocks: vec![],
        }
    }

    fn blocks(
        mut self,
        steps: &[(u64, &Message)],
    ) -> Result<(Vec<Block>, Vec<Cue>), FitWorkoutError> {
        for &(index, step) in steps {
            // Steps are numbered from 1 in what the rider reads.
            let number = index.saturating_add(1);
            match step.number(step_field::DURATION_TYPE) {
                Some(duration::TIME) => {
                    let duration_ms = step.number(step_field::DURATION_VALUE).ok_or(
                        FitWorkoutError::UnsupportedDuration {
                            step: number,
                            until: "a time it doesn't give",
                        },
                    )?;
                    let block = self.block(number, duration_ms, step)?;
                    let cues = step_message(step).map(|message| (0, message));
                    self.blocks.push(StepBlock {
                        index,
                        block,
                        cues: cues.into_iter().collect(),
                    });
                }
                Some(duration::REPEAT_UNTIL_STEPS_COMPLETE) => {
                    let from = step.number(step_field::DURATION_VALUE).unwrap_or(u64::MAX);
                    let count = step.number(step_field::TARGET_VALUE).unwrap_or(0);
                    self.repeat(index, from, count)?;
                }
                other => {
                    return Err(FitWorkoutError::UnsupportedDuration {
                        step: number,
                        until: duration_name(other),
                    })
                }
            }
        }
        let mut blocks = Vec::with_capacity(self.blocks.len());
        let mut cues = vec![];
        for (position, step_block) in self.blocks.into_iter().enumerate() {
            cues.extend(step_block.cues.into_iter().map(|(offset_ms, message)| Cue {
                block: position,
                offset_ms,
                message,
                duration_ms: None,
            }));
            blocks.push(step_block.block);
        }
        let cues = fitting_cues(&blocks, cues);
        Ok((blocks, cues))
    }

    /** A timed step: a steady power, or a free ride for an open or cadence target */
    fn block(
        &self,
        step: u64,
        duration_ms: u64,
        message: &Message,
    ) -> Result<Block, FitWorkoutError> {
        let target = message.number(step_field::TARGET_TYPE);
        let cadence = match target {
            Some(target::CADENCE) => middle(
                message.number(step_field::CUSTOM_TARGET_LOW),
                message.number(step_field::CUSTOM_TARGET_HIGH),
            ),
            _ if message.number(step_field::SECONDARY_TARGET_TYPE) == Some(target::CADENCE) => {
                middle(
                    message.number(step_field::SECONDARY_CUSTOM_TARGET_LOW),
                    message.number(step_field::SECONDARY_CUSTOM_TARGET_HIGH),
                )
            }
            _ => None,
        }
        .and_then(|rpm| u16::try_from(rpm.round() as u64).ok())
        .filter(|&rpm| rpm > 0);

        match target {
            None | Some(target::OPEN | target::CADENCE) => Ok(Block::FreeRide {
                duration_ms,
                cadence,
            }),
            Some(
                target::POWER
                | target::POWER_3S
                | target::POWER_10S
                | target::POWER_30S
                | target::POWER_LAP,
            ) => Ok(Block::SteadyState {
                duration_ms,
                power: self.power(step, message)?,
                cadence,
            }),
            Some(other) => Err(FitWorkoutError::UnsupportedTarget {
                step,
                target: target_name(other),
            }),
        }
    }

    /** A power target as a fraction of FTP: the middle of its custom range */
    fn power(&self, step: u64, message: &Message) -> Result<f64, FitWorkoutError> {
        if let Some(zone) = message
            .number(step_field::TARGET_VALUE)
            .filter(|&zone| zone != 0)
        {
            return Err(FitWorkoutError::PowerZone { step, zone });
        }
        // In % of FTP until the end, so 55 to 65 % is 0.6, not 0.6000000000000001.
        let percent = |value: u64| -> Result<f64, FitWorkoutError> {
            if value > WATTS_OFFSET {
                let ftp = self.rider_ftp.ok_or(FitWorkoutError::NeedsFtp)?;
                Ok((value - WATTS_OFFSET) as f64 * 100.0 / f64::from(ftp))
            } else {
                Ok(value as f64)
            }
        };
        let low = message
            .number(step_field::CUSTOM_TARGET_LOW)
            .map(percent)
            .transpose()?;
        let high = message
            .number(step_field::CUSTOM_TARGET_HIGH)
            .map(percent)
            .transpose()?;
        match (low, high) {
            (Some(low), Some(high)) => Ok((low + high) / 2.0 / 100.0),
            (Some(power), None) | (None, Some(power)) => Ok(power / 100.0),
            (None, None) => Err(FitWorkoutError::MissingPower { step }),
        }
    }

    /**
     * Groups the blocks from step `from` on (an index, as the repeat step at `index` names
     * it) into a repeat group, run `count` times. A repeat
     * group among them is written out; a single run needs no group.
     */
    fn repeat(&mut self, index: u64, from: u64, count: u64) -> Result<(), FitWorkoutError> {
        let invalid = FitWorkoutError::InvalidRepeat {
            step: index.saturating_add(1),
            count,
        };
        let start = self
            .blocks
            .iter()
            .position(|block| block.index >= from)
            .filter(|_| from < index)
            .ok_or_else(|| invalid.clone())?;
        let repeat = u8::try_from(count)
            .ok()
            .filter(|&count| count > 0)
            .ok_or_else(|| invalid.clone())?;

        let group: Vec<StepBlock> = self.blocks.drain(start..).collect();
        let first_index = group.first().map_or(from, |block| block.index);
        if repeat == 1 {
            self.blocks.extend(group);
            return Ok(());
        }
        let mut blocks = vec![];
        // One run's messages, timed from the group's start
        let mut run_cues = vec![];
        let mut run_ms = 0u64;
        for step_block in group {
            run_cues.extend(
                step_block
                    .cues
                    .into_iter()
                    .map(|(offset_ms, message)| (run_ms.saturating_add(offset_ms), message)),
            );
            run_ms = run_ms.saturating_add(step_block.block.duration_ms());
            match step_block.block {
                Block::Repeat {
                    repeat: inner,
                    blocks: inner_blocks,
                } => {
                    for _ in 0..inner {
                        blocks.extend(inner_blocks.iter().cloned());
                    }
                }
                block => blocks.push(block),
            }
        }
        // Each run shows its messages again.
        let cues = (0..u64::from(repeat))
            .flat_map(|run| {
                let shift = run.saturating_mul(run_ms);
                run_cues.iter().map(move |(offset_ms, message)| {
                    (offset_ms.saturating_add(shift), message.clone())
                })
            })
            .collect();
        self.blocks.push(StepBlock {
            index: first_index,
            block: Block::Repeat { repeat, blocks },
            cues,
        });
        Ok(())
    }
}

/** The middle of a range, or the one end it has */
fn middle(low: Option<u64>, high: Option<u64>) -> Option<f64> {
    match (low, high) {
        (Some(low), Some(high)) => Some((low as f64 + high as f64) / 2.0),
        (Some(value), None) | (None, Some(value)) => Some(value as f64),
        (None, None) => None,
    }
}

/** What a step that doesn't last a time lasts until, for the rider */
fn duration_name(duration_type: Option<u64>) -> &'static str {
    match duration_type {
        Some(1) => "a distance",
        Some(2 | 3) => "a heart rate",
        Some(4) => "a number of calories",
        Some(5) => "the lap button is pressed",
        Some(7..=13 | 17 | 18 | 27) => "a condition is met, as a repeat",
        Some(14 | 15 | 19..=26) => "a power",
        Some(16) => "a TSS",
        Some(28 | 29) => "a number of repetitions",
        _ => "something Fiets doesn't know",
    }
}

/** What a step targets, for the rider */
fn target_name(target_type: u64) -> &'static str {
    match target_type {
        target::SPEED | 12 => "a speed",
        target::HEART_RATE | 13 => "a heart rate",
        target::GRADE => "a grade",
        target::RESISTANCE => "a resistance",
        11 => "a swim stroke",
        _ => "something Fiets doesn't know",
    }
}

/** A data message: its global number and its fields' raw bytes in the file's byte order */
#[derive(Debug)]
struct Message {
    global: u16,
    big_endian: bool,
    fields: Vec<RawField>,
}

#[derive(Debug)]
struct RawField {
    number: u8,
    base_type: u8,
    bytes: Vec<u8>,
}

impl Message {
    /**
     * An integer or enum field, None when it is missing or invalid (all bits set). An array
     * gives its first value.
     */
    fn number(&self, field: u8) -> Option<u64> {
        let field = self.field(field)?;
        let size = match field.base_type & 0x1F {
            // enum, sint8, uint8, uint8z, byte
            0 | 1 | 2 | 10 | 13 => 1,
            // sint16, uint16, uint16z
            3 | 4 | 11 => 2,
            // sint32, uint32, uint32z
            5 | 6 | 12 => 4,
            _ => return None,
        };
        let bytes = field.bytes.get(..size)?;
        let value = if self.big_endian {
            bytes
                .iter()
                .fold(0u64, |value, &b| (value << 8) | u64::from(b))
        } else {
            bytes
                .iter()
                .rev()
                .fold(0u64, |value, &b| (value << 8) | u64::from(b))
        };
        let invalid = (1u64 << (size * 8)) - 1;
        (value != invalid).then_some(value)
    }

    /** A string field up to its first NUL, trimmed */
    fn text(&self, field: u8) -> Option<String> {
        let bytes = &self.field(field)?.bytes;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        let text = String::from_utf8_lossy(bytes.get(..end)?);
        Some(text.trim().to_owned())
    }

    fn field(&self, number: u8) -> Option<&RawField> {
        self.fields.iter().find(|field| field.number == number)
    }
}

/** A local message type's definition */
#[derive(Debug, Clone)]
struct Definition {
    global: u16,
    big_endian: bool,
    /** Field number, size and base type */
    fields: Vec<(u8, usize, u8)>,
    /** The developer fields' bytes after them */
    developer_size: usize,
}

/**
 * Reads the data messages of a FIT file's first (or only) part.
 */
struct FitReader<'a> {
    data: &'a [u8],
    at: usize,
    definitions: [Option<Definition>; 16],
}

impl<'a> FitReader<'a> {
    fn messages(bytes: &'a [u8]) -> Result<Vec<Message>, FitWorkoutError> {
        if !is_fit_file(bytes) {
            return Err(FitWorkoutError::NotFit);
        }
        let header_size = usize::from(*bytes.first().ok_or(FitWorkoutError::NotFit)?);
        let data_size = bytes
            .get(4..8)
            .and_then(|size| size.try_into().ok())
            .map(u32::from_le_bytes)
            .ok_or(FitWorkoutError::NotFit)?;
        let data_end = usize::try_from(data_size)
            .ok()
            .and_then(|size| header_size.checked_add(size))
            .ok_or(FitWorkoutError::Damaged("it is cut short"))?;
        let (Some(file), Some(stored_crc)) = (
            bytes.get(..data_end),
            bytes.get(data_end..data_end.saturating_add(2)),
        ) else {
            return Err(FitWorkoutError::Damaged("it is cut short"));
        };
        if header_size < 12 || stored_crc.len() < 2 {
            return Err(FitWorkoutError::Damaged("it is cut short"));
        }
        if crc(file).to_le_bytes() != stored_crc {
            return Err(FitWorkoutError::Damaged("its checksum is wrong"));
        }

        let mut reader = FitReader {
            data: file.get(header_size..).unwrap_or_default(),
            at: 0,
            definitions: Default::default(),
        };
        let mut messages = vec![];
        while reader.at < reader.data.len() {
            if let Some(message) = reader.record()? {
                messages.push(message);
            }
        }
        Ok(messages)
    }

    /** The next record: a data message, or None for a definition */
    fn record(&mut self) -> Result<Option<Message>, FitWorkoutError> {
        let header = self.byte()?;
        let local = if header & 0x80 != 0 {
            // A compressed timestamp header: a data message of local type 0 to 3.
            (header >> 5) & 0x03
        } else if header & 0x40 != 0 {
            self.definition(header)?;
            return Ok(None);
        } else {
            header & 0x0F
        };
        let definition = self
            .definitions
            .get(usize::from(local))
            .cloned()
            .flatten()
            .ok_or(FitWorkoutError::Damaged(
                "a message comes before its definition",
            ))?;

        let mut fields = Vec::with_capacity(definition.fields.len());
        for &(number, size, base_type) in &definition.fields {
            fields.push(RawField {
                number,
                base_type,
                bytes: self.take(size)?.to_vec(),
            });
        }
        self.take(definition.developer_size)?;
        Ok(Some(Message {
            global: definition.global,
            big_endian: definition.big_endian,
            fields,
        }))
    }

    fn definition(&mut self, header: u8) -> Result<(), FitWorkoutError> {
        let local = usize::from(header & 0x0F);
        self.byte()?; // reserved
        let big_endian = self.byte()? == 1;
        let global = self.take(2)?;
        let global = match *global {
            [a, b] if big_endian => u16::from_be_bytes([a, b]),
            [a, b] => u16::from_le_bytes([a, b]),
            _ => return Err(FitWorkoutError::Damaged("it is cut short")),
        };
        let count = self.byte()?;
        let mut fields = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let field = self.take(3)?;
            let &[number, size, base_type] = field else {
                return Err(FitWorkoutError::Damaged("it is cut short"));
            };
            fields.push((number, usize::from(size), base_type));
        }
        let mut developer_size = 0;
        if header & 0x20 != 0 {
            for _ in 0..self.byte()? {
                let field = self.take(3)?;
                developer_size += usize::from(field.get(1).copied().unwrap_or(0));
            }
        }
        if let Some(slot) = self.definitions.get_mut(local) {
            *slot = Some(Definition {
                global,
                big_endian,
                fields,
                developer_size,
            });
        }
        Ok(())
    }

    fn byte(&mut self) -> Result<u8, FitWorkoutError> {
        self.take(1)?
            .first()
            .copied()
            .ok_or(FitWorkoutError::Damaged("it is cut short"))
    }

    fn take(&mut self, size: usize) -> Result<&'a [u8], FitWorkoutError> {
        let end = self.at.saturating_add(size);
        let bytes = self
            .data
            .get(self.at..end)
            .ok_or(FitWorkoutError::Damaged("it is cut short"))?;
        self.at = end;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use fitparser::profile::MesgNum;

    use super::*;

    #[test]
    fn reads_steps_with_power_in_percent_and_watts_and_cadence() {
        let file = workout_file(
            Some("Over-unders"),
            &[
                timed(600_000, &[power(55, 65)]),
                timed(300_000, &[power(1_250, 1_250), secondary_cadence(90, 100)]),
                timed(60_000, &[open()]),
                timed(30_000, &[cadence(110, 110)]),
            ],
        );

        let workout = decode_workout(&file, "file", Some(250)).unwrap();

        assert_eq!(workout.name, "Over-unders");
        assert_eq!(
            workout.blocks,
            vec![
                Block::SteadyState {
                    duration_ms: 600_000,
                    power: 0.6,
                    cadence: None
                },
                Block::SteadyState {
                    duration_ms: 300_000,
                    power: 1.0,
                    cadence: Some(95)
                },
                Block::FreeRide {
                    duration_ms: 60_000,
                    cadence: None
                },
                Block::FreeRide {
                    duration_ms: 30_000,
                    cadence: Some(110)
                },
            ]
        );
    }

    #[test]
    fn the_test_files_are_fit_files_another_reader_takes() {
        let file = workout_file(
            Some("Check"),
            &[timed(60_000, &[power(80, 90)]), repeat(0, 3)],
        );

        let messages = fitparser::from_bytes(&file).unwrap();

        let steps = messages
            .iter()
            .filter(|m| m.kind() == MesgNum::WorkoutStep)
            .count();
        assert_eq!(steps, 2);
    }

    #[test]
    fn a_repeat_step_makes_a_repeat_group_of_the_steps_from_the_one_it_names() {
        let file = workout_file(
            None,
            &[
                timed(600_000, &[power(50, 50)]),
                timed(120_000, &[power(120, 120)]),
                timed(60_000, &[power(50, 50)]),
                repeat(1, 4),
                timed(300_000, &[open()]),
            ],
        );

        let workout = decode_workout(&file, "Intervals", None).unwrap();

        assert_eq!(
            workout.name, "Intervals",
            "no workout message: the fallback"
        );
        assert_eq!(
            workout.blocks,
            vec![
                steady(600_000, 0.5),
                Block::Repeat {
                    repeat: 4,
                    blocks: vec![steady(120_000, 1.2), steady(60_000, 0.5)]
                },
                Block::FreeRide {
                    duration_ms: 300_000,
                    cadence: None
                },
            ]
        );
    }

    #[test]
    fn a_repeat_inside_a_repeat_is_written_out_and_a_single_run_is_no_group() {
        let file = workout_file(
            None,
            &[
                timed(30_000, &[power(150, 150)]),
                timed(30_000, &[power(50, 50)]),
                repeat(0, 2),
                timed(60_000, &[power(60, 60)]),
                repeat(0, 3),
                timed(10_000, &[power(70, 70)]),
                repeat(5, 1),
            ],
        );

        let blocks = decode_workout(&file, "x", None).unwrap().blocks;

        let on_off = [steady(30_000, 1.5), steady(30_000, 0.5)];
        assert_eq!(
            blocks,
            vec![
                Block::Repeat {
                    repeat: 3,
                    blocks: [&on_off[..], &on_off[..], &[steady(60_000, 0.6)]].concat()
                },
                steady(10_000, 0.7),
            ]
        );
    }

    #[test]
    fn a_steps_name_and_notes_are_shown_as_it_starts_in_each_run() {
        let file = workout_file(
            None,
            &[
                timed(
                    600_000,
                    &[power(50, 50), Field::text(step_field::NAME, "Warm up")],
                ),
                timed(
                    120_000,
                    &[
                        power(120, 120),
                        Field::text(step_field::NAME, "On"),
                        Field::text(step_field::NOTES, "Stay seated"),
                    ],
                ),
                timed(60_000, &[power(50, 50)]),
                repeat(1, 2),
                timed(
                    300_000,
                    &[open(), Field::text(step_field::NOTES, " Spin easy ")],
                ),
            ],
        );

        let workout = decode_workout(&file, "x", None).unwrap();

        let cues: Vec<_> = workout
            .cues
            .iter()
            .map(|cue| (cue.block, cue.offset_ms, cue.message.as_str()))
            .collect();
        assert_eq!(
            cues,
            vec![
                (0, 0, "Warm up"),
                (1, 0, "On: Stay seated"),
                (1, 180_000, "On: Stay seated"),
                (2, 0, "Spin easy"),
            ]
        );
    }

    #[test]
    fn a_repeat_of_no_earlier_step_or_no_times_is_an_error() {
        for (from, count) in [(1, 2), (5, 2), (0, 0), (0, 300)] {
            let file = workout_file(None, &[timed(60_000, &[open()]), repeat(from, count)]);

            assert_eq!(
                decode_workout(&file, "x", None),
                Err(FitWorkoutError::InvalidRepeat {
                    step: 2,
                    count: u64::from(count)
                }),
                "from {from}, {count} times"
            );
        }
    }

    #[test]
    fn watts_need_the_riders_ftp() {
        let file = workout_file(None, &[timed(60_000, &[power(1_200, 1_200)])]);

        assert_eq!(
            decode_workout(&file, "x", None),
            Err(FitWorkoutError::NeedsFtp)
        );
    }

    #[test]
    fn steps_fiets_cant_run_are_errors_naming_them() {
        for (step, error) in [
            (
                TestStep(vec![
                    Field::enumeration(step_field::DURATION_TYPE, 5),
                    Field::enumeration(step_field::TARGET_TYPE, target::OPEN as u8),
                ]),
                "Step 1 lasts until the lap button is pressed. Fiets runs steps that last a set time.",
            ),
            (
                timed(60_000, &[Field::enumeration(step_field::TARGET_TYPE, target::HEART_RATE as u8)]),
                "Step 1 targets a heart rate. Fiets runs power targets.",
            ),
            (
                timed(
                    60_000,
                    &[
                        Field::enumeration(step_field::TARGET_TYPE, target::POWER as u8),
                        Field::u32(step_field::TARGET_VALUE, 4),
                    ],
                ),
                "Step 1 targets power zone 4. Fiets needs its power in % of FTP or in watts.",
            ),
            (
                timed(60_000, &[Field::enumeration(step_field::TARGET_TYPE, target::POWER as u8)]),
                "Step 1 has a power target without a power.",
            ),
        ] {
            let file = workout_file(None, &[step]);

            assert_eq!(
                decode_workout(&file, "x", Some(250)).unwrap_err().to_string(),
                error
            );
        }
    }

    #[test]
    fn an_activity_or_a_file_without_steps_is_not_a_workout() {
        let mut activity = FitTestWriter::default();
        activity.message(mesg::FILE_ID, &[Field::enumeration(0, 4)]);

        assert_eq!(
            decode_workout(&activity.finish(), "x", None),
            Err(FitWorkoutError::NotAWorkout(4))
        );
        assert_eq!(
            decode_workout(&workout_file(Some("Empty"), &[]), "x", None),
            Err(FitWorkoutError::NoSteps)
        );
    }

    #[test]
    fn a_damaged_file_is_an_error() {
        let file = workout_file(None, &[timed(60_000, &[open()])]);
        let mut flipped = file.clone();
        if let Some(byte) = flipped.get_mut(20) {
            *byte ^= 0xFF;
        }

        assert_eq!(
            decode_workout(&flipped, "x", None),
            Err(FitWorkoutError::Damaged("its checksum is wrong"))
        );
        assert_eq!(
            decode_workout(&file[..file.len() - 5], "x", None),
            Err(FitWorkoutError::Damaged("it is cut short"))
        );
        assert_eq!(
            decode_workout(b"<workout_file/>", "x", None),
            Err(FitWorkoutError::NotFit)
        );
    }

    #[test]
    fn steps_are_ordered_by_their_index_and_big_endian_messages_are_read() {
        let mut writer = FitTestWriter {
            big_endian: true,
            ..FitTestWriter::default()
        };
        writer.message(mesg::FILE_ID, &[Field::enumeration(0, FILE_WORKOUT as u8)]);
        for (index, percent) in [(1u16, 80u32), (0, 40)] {
            let mut fields = vec![Field::u16(MESSAGE_INDEX, index)];
            fields.extend(timed(60_000, &[power(percent, percent)]).0);
            writer.message(mesg::WORKOUT_STEP, &fields);
        }

        let blocks = decode_workout(&writer.finish(), "x", None).unwrap().blocks;

        assert_eq!(blocks, vec![steady(60_000, 0.4), steady(60_000, 0.8)]);
    }

    proptest::proptest! {
        #[test]
        fn any_records_after_a_fit_header_are_read_or_an_error_never_a_panic(
            data in proptest::collection::vec(proptest::num::u8::ANY, 0..300)
        ) {
            let writer = FitTestWriter { big_endian: false, data };

            let _ = decode_workout(&writer.finish(), "x", Some(250));
        }
    }

    fn steady(duration_ms: u64, power: f64) -> Block {
        Block::SteadyState {
            duration_ms,
            power,
            cadence: None,
        }
    }

    /** A workout file: file_id, the workout message (if named) and the steps, indexed */
    fn workout_file(name: Option<&str>, steps: &[TestStep]) -> Vec<u8> {
        let mut writer = FitTestWriter::default();
        writer.message(mesg::FILE_ID, &[Field::enumeration(0, FILE_WORKOUT as u8)]);
        if let Some(name) = name {
            writer.message(mesg::WORKOUT, &[Field::text(8, name)]);
        }
        for (index, step) in steps.iter().enumerate() {
            let mut fields = vec![Field::u16(MESSAGE_INDEX, index as u16)];
            fields.extend(step.0.iter().cloned());
            writer.message(mesg::WORKOUT_STEP, &fields);
        }
        writer.finish()
    }

    struct TestStep(Vec<Field>);

    fn timed(duration_ms: u32, target: &[Field]) -> TestStep {
        let mut fields = vec![
            Field::enumeration(step_field::DURATION_TYPE, duration::TIME as u8),
            Field::u32(step_field::DURATION_VALUE, duration_ms),
        ];
        fields.extend(target.iter().cloned());
        TestStep(fields)
    }

    fn repeat(from: u32, count: u32) -> TestStep {
        TestStep(vec![
            Field::enumeration(
                step_field::DURATION_TYPE,
                duration::REPEAT_UNTIL_STEPS_COMPLETE as u8,
            ),
            Field::u32(step_field::DURATION_VALUE, from),
            Field::u32(step_field::TARGET_VALUE, count),
        ])
    }

    fn power(low: u32, high: u32) -> Field {
        Field::Range {
            target_type: target::POWER as u8,
            low,
            high,
            secondary: false,
        }
    }

    fn cadence(low: u32, high: u32) -> Field {
        Field::Range {
            target_type: target::CADENCE as u8,
            low,
            high,
            secondary: false,
        }
    }

    fn secondary_cadence(low: u32, high: u32) -> Field {
        Field::Range {
            target_type: target::CADENCE as u8,
            low,
            high,
            secondary: true,
        }
    }

    fn open() -> Field {
        Field::enumeration(step_field::TARGET_TYPE, target::OPEN as u8)
    }

    /** A field as the test writer writes it */
    #[derive(Debug, Clone)]
    enum Field {
        Number {
            number: u8,
            size: u8,
            base: u8,
            value: u32,
        },
        Text {
            number: u8,
            text: String,
        },
        /** A target type with its custom range: three fields */
        Range {
            target_type: u8,
            low: u32,
            high: u32,
            secondary: bool,
        },
    }

    impl Field {
        fn enumeration(number: u8, value: u8) -> Field {
            Field::Number {
                number,
                size: 1,
                base: 0x00,
                value: u32::from(value),
            }
        }

        fn u16(number: u8, value: u16) -> Field {
            Field::Number {
                number,
                size: 2,
                base: 0x84,
                value: u32::from(value),
            }
        }

        fn u32(number: u8, value: u32) -> Field {
            Field::Number {
                number,
                size: 4,
                base: 0x86,
                value,
            }
        }

        fn text(number: u8, text: &str) -> Field {
            Field::Text {
                number,
                text: text.to_owned(),
            }
        }

        /** The plain fields this one stands for */
        fn expand(&self) -> Vec<Field> {
            match self {
                Field::Range {
                    target_type,
                    low,
                    high,
                    secondary: false,
                } => vec![
                    Field::enumeration(step_field::TARGET_TYPE, *target_type),
                    Field::u32(step_field::TARGET_VALUE, 0),
                    Field::u32(step_field::CUSTOM_TARGET_LOW, *low),
                    Field::u32(step_field::CUSTOM_TARGET_HIGH, *high),
                ],
                Field::Range {
                    target_type,
                    low,
                    high,
                    secondary: true,
                } => vec![
                    Field::enumeration(step_field::SECONDARY_TARGET_TYPE, *target_type),
                    Field::u32(step_field::SECONDARY_CUSTOM_TARGET_LOW, *low),
                    Field::u32(step_field::SECONDARY_CUSTOM_TARGET_HIGH, *high),
                ],
                other => vec![other.clone()],
            }
        }
    }

    /** Writes each message with its own definition, local type 0 */
    #[derive(Default)]
    struct FitTestWriter {
        big_endian: bool,
        data: Vec<u8>,
    }

    impl FitTestWriter {
        fn message(&mut self, global: u16, fields: &[Field]) {
            let fields: Vec<Field> = fields.iter().flat_map(Field::expand).collect();
            self.data.extend([0x40, 0, u8::from(self.big_endian)]);
            if self.big_endian {
                self.data.extend(global.to_be_bytes());
            } else {
                self.data.extend(global.to_le_bytes());
            }
            self.data.push(fields.len() as u8);
            for field in &fields {
                match field {
                    Field::Number {
                        number, size, base, ..
                    } => self.data.extend([*number, *size, *base]),
                    Field::Text { number, text } => {
                        self.data.extend([*number, text.len() as u8 + 1, 0x07])
                    }
                    Field::Range { .. } => unreachable!("expanded"),
                }
            }
            self.data.push(0);
            for field in &fields {
                match field {
                    Field::Number { size, value, .. } => {
                        let size = usize::from(*size);
                        if self.big_endian {
                            self.data.extend(&value.to_be_bytes()[4 - size..]);
                        } else {
                            self.data.extend(&value.to_le_bytes()[..size]);
                        }
                    }
                    Field::Text { text, .. } => {
                        self.data.extend(text.as_bytes());
                        self.data.push(0);
                    }
                    Field::Range { .. } => unreachable!("expanded"),
                }
            }
        }

        fn finish(self) -> Vec<u8> {
            let mut file = vec![14, 0x10];
            file.extend(2_132u16.to_le_bytes());
            file.extend((self.data.len() as u32).to_le_bytes());
            file.extend(b".FIT");
            let header_crc = crc(&file);
            file.extend(header_crc.to_le_bytes());
            file.extend(&self.data);
            let file_crc = crc(&file);
            file.extend(file_crc.to_le_bytes());
            file
        }
    }
}
