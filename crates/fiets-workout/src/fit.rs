//! Writes a finished ride as a FIT activity file, the format training platforms
//! (intervals.icu) import: the workout's steps with their targets, a record per second of
//! riding, the pauses as timer events, a lap per step ridden, one session (indoor cycling) and
//! the activity.
//!
//! Only what a FIT reader needs is written: little-endian messages, one local message type per
//! kind, each defined once before its first data message. Field numbers and enums are the FIT
//! SDK profile's.

use crate::laps::laps;
use crate::plan::WorkoutPlan;
use crate::record::{Recording, TimeSeries, WorkoutRecord};
use crate::target::Target;

/** A value is used for that long after its point, as the ride stats do */
const MAX_HOLD_MS: u64 = 3_000;
/** Unix s of the FIT epoch, 1989-12-31T00:00:00Z */
const FIT_EPOCH_UNIX_S: i64 = 631_065_600;
/** FIT protocol 1.0, which every reader takes */
const PROTOCOL_VERSION: u8 = 0x10;
/** Profile 21.32 */
const PROFILE_VERSION: u16 = 2_132;
/** "development": not a registered manufacturer */
const MANUFACTURER_DEVELOPMENT: u16 = 255;
/** The most a FIT `message_index` counts; its upper bits are flags */
const MAX_MESSAGE_INDEX: u16 = 0x0FFF;
/** Added to a power target in W; up to and including it, a target is a % of FTP */
const WATTS_OFFSET: u32 = 1_000;
/** The bytes of a string field at most, its NUL included */
const MAX_STRING_SIZE: usize = 255;

mod base {
    pub const ENUM: u8 = 0x00;
    pub const UINT8: u8 = 0x02;
    pub const STRING: u8 = 0x07;
    pub const UINT16: u8 = 0x84;
    pub const UINT32: u8 = 0x86;
}

mod mesg {
    pub const FILE_ID: u16 = 0;
    pub const SESSION: u16 = 18;
    pub const LAP: u16 = 19;
    pub const RECORD: u16 = 20;
    pub const EVENT: u16 = 21;
    pub const WORKOUT: u16 = 26;
    pub const WORKOUT_STEP: u16 = 27;
    pub const ACTIVITY: u16 = 34;
}

/** The FIT `event` enum */
mod event {
    pub const TIMER: u8 = 0;
    pub const SESSION: u8 = 8;
    pub const LAP: u8 = 9;
    pub const ACTIVITY: u8 = 26;
}

/** The FIT `event_type` enum */
mod event_type {
    pub const START: u8 = 0;
    pub const STOP: u8 = 1;
    pub const STOP_ALL: u8 = 4;
}

/** The FIT `wkt_step_target` enum */
mod step_target {
    pub const OPEN: u8 = 2;
    pub const CADENCE: u8 = 3;
    pub const POWER: u8 = 4;
}

const TIMESTAMP: u8 = 253;
const MESSAGE_INDEX: u8 = 254;

/**
 * The ride as a FIT activity file. Values the devices didn't send are left out of the
 * records, not written as 0. The distance is the sum of the trainer's increases, so a trainer
 * that starts again from 0 after a reconnect doesn't make it jump back.
 */
pub fn encode_activity(record: &WorkoutRecord) -> Vec<u8> {
    let start = fit_time(record.recording.started_at);
    let mut file = FitWriter::default();
    let at = |ms: u64| start.saturating_add(u32::try_from(ms / 1_000).unwrap_or(u32::MAX));
    let end = at(record.elapsed_ms);
    let timer_ms = u32_or_max(record.workout_ms());
    let plan = WorkoutPlan::new(&record.recording.workout.blocks, record.recording.ftp_w);

    file.message(
        LocalType::FileId,
        &[
            Field::enumeration(0, 4), // type: activity
            Field::u16(1, MANUFACTURER_DEVELOPMENT),
            Field::u16(2, 0),     // product
            Field::u32(4, start), // time_created
        ],
    );

    write_workout(&mut file, &record.recording.workout.name, &plan);

    file.message(LocalType::Event, &timer_event(start, event_type::START));
    for pause in &record.recording.pauses {
        file.message(
            LocalType::Event,
            &timer_event(at(pause.start_ms), event_type::STOP_ALL),
        );
        if let Some(end_ms) = pause.end_ms {
            file.message(
                LocalType::Event,
                &timer_event(at(end_ms), event_type::START),
            );
        }
    }

    let samples = Samples::of(&record.recording);
    let mut distance_cm: u32 = 0;
    for second in 0..=record.elapsed_ms / 1_000 {
        let t_ms = second * 1_000;
        if is_paused(&record.recording, t_ms) {
            continue;
        }
        let sample = samples.at(t_ms);
        if let Some(total) = sample.distance_cm {
            distance_cm = total;
        }
        let mut fields = vec![Field::u32(TIMESTAMP, at(t_ms))];
        if let Some(bpm) = sample.heart_rate {
            fields.push(Field::u8(3, bpm));
        }
        if let Some(rpm) = sample.cadence {
            fields.push(Field::u8(4, rpm));
        }
        if sample.distance_cm.is_some() {
            fields.push(Field::u32(5, distance_cm));
        }
        if let Some(speed) = sample.speed_mm_s {
            fields.push(Field::u16(6, speed));
        }
        if let Some(watts) = sample.power {
            fields.push(Field::u16(7, watts));
        }
        file.record(&fields);
    }

    file.message(LocalType::Event, &timer_event(end, event_type::STOP_ALL));
    let laps = laps(record, &plan);
    for (index, lap) in laps.iter().enumerate() {
        let ridden = |t_ms| record.recording.workout_ms(t_ms);
        let distance = |t_ms| latest(&samples.distance_cm, t_ms).unwrap_or(0);
        let mut fields = vec![
            Field::u32(TIMESTAMP, at(lap.end_ms)),
            Field::enumeration(0, event::LAP),
            Field::enumeration(1, event_type::STOP),
            Field::u32(2, at(lap.start_ms)), // start_time
            // total_elapsed_time and total_timer_time, s * 1000
            Field::u32(7, u32_or_max(lap.end_ms.saturating_sub(lap.start_ms))),
            Field::u32(
                8,
                u32_or_max(ridden(lap.end_ms).saturating_sub(ridden(lap.start_ms))),
            ),
            Field::u32(
                9,
                distance(lap.end_ms).saturating_sub(distance(lap.start_ms)),
            ),
        ];
        if let Some(index) = message_index(index) {
            fields.push(Field::u16(MESSAGE_INDEX, index));
        }
        if let Some(step) = lap.step.and_then(message_index) {
            fields.push(Field::u16(71, step)); // wkt_step_index
        }
        file.message(LocalType::Lap, &fields);
    }
    let elapsed_ms = u32_or_max(record.elapsed_ms);
    file.message(
        LocalType::Session,
        &[
            Field::u32(TIMESTAMP, end),
            Field::enumeration(0, event::SESSION),
            Field::enumeration(1, event_type::STOP),
            Field::u32(2, start),
            Field::enumeration(5, 2), // sport: cycling
            Field::enumeration(6, 6), // sub_sport: indoor_cycling
            Field::u32(7, elapsed_ms),
            Field::u32(8, timer_ms),
            Field::u32(9, samples.total_distance_cm()),
            Field::u16(25, 0), // first_lap_index
            Field::u16(26, u16::try_from(laps.len()).unwrap_or(u16::MAX)), // num_laps
        ],
    );
    file.message(
        LocalType::Activity,
        &[
            Field::u32(TIMESTAMP, end),
            Field::u32(0, timer_ms),
            Field::u16(1, 1),         // num_sessions
            Field::enumeration(2, 0), // type: manual
            Field::enumeration(3, event::ACTIVITY),
            Field::enumeration(4, event_type::STOP),
        ],
    );

    file.finish()
}

/**
 * The workout as planned, a step for each step of the plan, repeats written out, so a lap can
 * name the one it was. Nothing for a workout without steps.
 */
fn write_workout(file: &mut FitWriter, name: &str, plan: &WorkoutPlan) {
    let steps: Vec<(u16, Vec<Field>)> = (0..plan.step_count())
        .map_while(|index| Some((message_index(index)?, step_fields(plan, index)?)))
        .collect();
    let Ok(count @ 1..) = u16::try_from(steps.len()) else {
        return;
    };
    file.message(
        LocalType::Workout,
        &[
            Field::enumeration(4, 2), // sport: cycling
            Field::u16(6, count),     // num_valid_steps
            Field::string(8, name),   // wkt_name
        ],
    );
    for (index, mut fields) in steps {
        fields.push(Field::u16(MESSAGE_INDEX, index));
        file.message(LocalType::WorkoutStep, &fields);
    }
}

/**
 * A step's duration and targets. FIT has no ramp: it is the range of its powers. Nor does it
 * say what a resistance is in, so that is the step's name and its target is open. 0 W can't be
 * said in W either (1000 is 1000 % of FTP), so it is written as 1 W, which keeps a ramp's range
 * in one unit.
 */
fn step_fields(plan: &WorkoutPlan, index: usize) -> Option<Vec<Field>> {
    let step = plan.step(index)?;
    let segments = plan.segments_of(index);
    let first = segments.first()?;
    let powers = segments.iter().filter_map(|segment| match segment.target {
        Target::Power(watts) => Some(u32::from(watts.max(1)) + WATTS_OFFSET),
        Target::Resistance(_) | Target::Free => None,
    });
    let power = powers.clone().min().zip(powers.max());
    let cadence = first.cadence.map(u32::from);

    let mut fields = vec![
        Field::enumeration(1, 0), // duration_type: time
        Field::u32(
            2, // duration_value, ms
            u32::try_from(step.end.saturating_sub(step.start).as_millis()).unwrap_or(u32::MAX),
        ),
    ];
    if let Target::Resistance(percent) = first.target {
        fields.push(Field::string(0, &format!("Resistance {percent} %"))); // wkt_step_name
    }
    // target_type, target_value (0: the custom range), the custom range's low and high
    let target = |[kind, value, low, high]: [u8; 4], target: u8, range: (u32, u32)| {
        [
            Field::enumeration(kind, target),
            Field::u32(value, 0),
            Field::u32(low, range.0),
            Field::u32(high, range.1),
        ]
    };
    const PRIMARY: [u8; 4] = [3, 4, 5, 6];
    const SECONDARY: [u8; 4] = [19, 20, 21, 22];
    match (power, cadence) {
        (Some(watts), cadence) => {
            fields.extend(target(PRIMARY, step_target::POWER, watts));
            if let Some(rpm) = cadence {
                fields.extend(target(SECONDARY, step_target::CADENCE, (rpm, rpm)));
            }
        }
        (None, Some(rpm)) => fields.extend(target(PRIMARY, step_target::CADENCE, (rpm, rpm))),
        (None, None) => fields.push(Field::enumeration(3, step_target::OPEN)),
    }
    Some(fields)
}

/** `index` as a FIT `message_index`, None for one it can't count to */
fn message_index(index: usize) -> Option<u16> {
    u16::try_from(index)
        .ok()
        .filter(|&index| index <= MAX_MESSAGE_INDEX)
}

fn u32_or_max(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn timer_event(timestamp: u32, kind: u8) -> [Field; 3] {
    [
        Field::u32(TIMESTAMP, timestamp),
        Field::enumeration(0, event::TIMER),
        Field::enumeration(1, kind),
    ]
}

/** Whether `t_ms` falls in a pause, its end excluded */
fn is_paused(recording: &Recording, t_ms: u64) -> bool {
    recording
        .pauses
        .iter()
        .any(|pause| pause.start_ms <= t_ms && pause.end_ms.is_none_or(|end| t_ms < end))
}

/** Unix ms in FIT time, s since the FIT epoch; 0 for a time before it */
fn fit_time(unix_ms: i64) -> u32 {
    let seconds = unix_ms.div_euclid(1_000).saturating_sub(FIT_EPOCH_UNIX_S);
    u32::try_from(seconds.max(0)).unwrap_or(u32::MAX)
}

/**
 * The series as they are written: the latest value at a time, held for `MAX_HOLD_MS`.
 */
struct Samples<'a> {
    recording: &'a Recording,
    /** The trainer's increases summed up, at each distance point */
    distance_cm: Vec<(u64, u32)>,
}

#[derive(Debug, Default, PartialEq)]
struct Sample {
    power: Option<u16>,
    cadence: Option<u8>,
    heart_rate: Option<u8>,
    speed_mm_s: Option<u16>,
    distance_cm: Option<u32>,
}

impl<'a> Samples<'a> {
    fn of(recording: &'a Recording) -> Samples<'a> {
        let mut total_m: u64 = 0;
        let mut previous: Option<u32> = None;
        let distance_cm = recording
            .series
            .distance_m
            .points()
            .map(|(t_ms, &meters)| {
                if let Some(previous) = previous {
                    total_m = total_m.saturating_add(u64::from(meters.saturating_sub(previous)));
                }
                previous = Some(meters);
                let cm = u32::try_from(total_m.saturating_mul(100)).unwrap_or(u32::MAX);
                (t_ms, cm)
            })
            .collect();
        Samples {
            recording,
            distance_cm,
        }
    }

    fn at(&self, t_ms: u64) -> Sample {
        let series = &self.recording.series;
        Sample {
            power: held(&series.power_w, t_ms).and_then(|&watts| u16::try_from(watts.max(0)).ok()),
            cadence: held(&series.cadence_rpm, t_ms).and_then(|&rpm| round_to_u8(rpm)),
            heart_rate: held(&series.heart_rate_bpm, t_ms)
                .and_then(|bpm| bpm.and_then(|bpm| u8::try_from(bpm).ok())),
            speed_mm_s: held(&series.speed_kmh, t_ms).and_then(|&kmh| speed_mm_s(kmh)),
            // The total keeps growing over gaps, so it is held for as long as the ride goes.
            distance_cm: latest(&self.distance_cm, t_ms),
        }
    }

    fn total_distance_cm(&self) -> u32 {
        self.distance_cm.last().map_or(0, |&(_, cm)| cm)
    }
}

/** The value of the latest point at or before `t_ms`, if it is at most `MAX_HOLD_MS` old */
fn held<T>(series: &TimeSeries<T>, t_ms: u64) -> Option<&T> {
    let index = series.t_ms().partition_point(|&at| at <= t_ms);
    let last = index.checked_sub(1)?;
    let at = *series.t_ms().get(last)?;
    (t_ms - at <= MAX_HOLD_MS)
        .then(|| series.values().get(last))
        .flatten()
}

fn latest(points: &[(u64, u32)], t_ms: u64) -> Option<u32> {
    let index = points.partition_point(|&(at, _)| at <= t_ms);
    index
        .checked_sub(1)
        .and_then(|last| points.get(last))
        .map(|&(_, cm)| cm)
}

fn round_to_u8(value: f32) -> Option<u8> {
    let rounded = value.round();
    (rounded.is_finite() && (0.0..=254.0).contains(&rounded)).then_some(rounded as u8)
}

/** km/h in mm/s, FIT's speed unit (m/s, scale 1000) */
fn speed_mm_s(kmh: f32) -> Option<u16> {
    let mm_s = (f64::from(kmh) / 3.6 * 1_000.0).round();
    (mm_s.is_finite() && (0.0..65_535.0).contains(&mm_s)).then_some(mm_s as u16)
}

/** The local message types this file uses, one per kind of message */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LocalType {
    FileId = 0,
    Event = 1,
    Record = 2,
    Lap = 3,
    Session = 4,
    Activity = 5,
    Workout = 6,
    WorkoutStep = 7,
}

impl LocalType {
    fn global(self) -> u16 {
        match self {
            LocalType::FileId => mesg::FILE_ID,
            LocalType::Event => mesg::EVENT,
            LocalType::Record => mesg::RECORD,
            LocalType::Lap => mesg::LAP,
            LocalType::Session => mesg::SESSION,
            LocalType::Activity => mesg::ACTIVITY,
            LocalType::Workout => mesg::WORKOUT,
            LocalType::WorkoutStep => mesg::WORKOUT_STEP,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Field {
    number: u8,
    base_type: u8,
    /** Little-endian, at most 255 */
    bytes: Vec<u8>,
}

impl Field {
    fn enumeration(number: u8, value: u8) -> Field {
        Field::new(number, base::ENUM, &[value])
    }

    fn u8(number: u8, value: u8) -> Field {
        Field::new(number, base::UINT8, &[value])
    }

    fn u16(number: u8, value: u16) -> Field {
        Field::new(number, base::UINT16, &value.to_le_bytes())
    }

    fn u32(number: u8, value: u32) -> Field {
        Field::new(number, base::UINT32, &value.to_le_bytes())
    }

    /** `text` up to the last character that fits, and a NUL */
    fn string(number: u8, text: &str) -> Field {
        let mut bytes = Vec::new();
        for c in text.chars().filter(|&c| c != '\0') {
            if bytes.len() + c.len_utf8() >= MAX_STRING_SIZE {
                break;
            }
            bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
        bytes.push(0);
        Field::new(number, base::STRING, &bytes)
    }

    fn new(number: u8, base_type: u8, bytes: &[u8]) -> Field {
        Field {
            number,
            base_type,
            bytes: bytes.to_vec(),
        }
    }

    fn size(&self) -> u8 {
        u8::try_from(self.bytes.len()).unwrap_or(u8::MAX)
    }
}

/**
 * The file's data messages. A local type is (re)defined whenever its fields differ from the
 * last definition, as a record's do when a device sends nothing for a while.
 */
#[derive(Default)]
struct FitWriter {
    data: Vec<u8>,
    /** The field numbers, sizes and types each local type was last defined with */
    defined: [Option<Vec<(u8, u8, u8)>>; 8],
}

impl FitWriter {
    fn record(&mut self, fields: &[Field]) {
        self.message(LocalType::Record, fields);
    }

    fn message(&mut self, local: LocalType, fields: &[Field]) {
        let layout: Vec<(u8, u8, u8)> = fields
            .iter()
            .map(|f| (f.number, f.size(), f.base_type))
            .collect();
        let slot = local as usize;
        if self.defined.get(slot).and_then(Option::as_ref) != Some(&layout) {
            self.define(local, fields);
            if let Some(defined) = self.defined.get_mut(slot) {
                *defined = Some(layout);
            }
        }
        self.data.push(local as u8);
        for field in fields {
            self.data.extend_from_slice(&field.bytes);
        }
    }

    fn define(&mut self, local: LocalType, fields: &[Field]) {
        self.data.push(0x40 | local as u8);
        self.data.push(0); // reserved
        self.data.push(0); // little endian
        self.data.extend_from_slice(&local.global().to_le_bytes());
        self.data
            .push(u8::try_from(fields.len()).unwrap_or(u8::MAX));
        for field in fields {
            self.data
                .extend_from_slice(&[field.number, field.size(), field.base_type]);
        }
    }

    /** The header, the messages and the file's CRC */
    fn finish(self) -> Vec<u8> {
        let mut file = Vec::with_capacity(self.data.len() + 16);
        file.push(14); // header size
        file.push(PROTOCOL_VERSION);
        file.extend_from_slice(&PROFILE_VERSION.to_le_bytes());
        let size = u32::try_from(self.data.len()).unwrap_or(u32::MAX);
        file.extend_from_slice(&size.to_le_bytes());
        file.extend_from_slice(b".FIT");
        let header_crc = crc(&file);
        file.extend_from_slice(&header_crc.to_le_bytes());
        file.extend_from_slice(&self.data);
        let file_crc = crc(&file);
        file.extend_from_slice(&file_crc.to_le_bytes());
        file
    }
}

/** The FIT CRC-16 of `bytes` */
pub(crate) fn crc(bytes: &[u8]) -> u16 {
    const TABLE: [u16; 16] = [
        0x0000, 0xCC01, 0xD801, 0x1400, 0xF001, 0x3C00, 0x2800, 0xE401, 0xA001, 0x6C00, 0x7800,
        0xB401, 0x5000, 0x9C01, 0x8801, 0x4400,
    ];
    let nibble = |crc: u16, value: u8| {
        let low = TABLE[usize::from(crc & 0xF)];
        let crc = (crc >> 4) & 0x0FFF;
        crc ^ low ^ TABLE[usize::from(value & 0xF)]
    };
    bytes
        .iter()
        .fold(0, |crc, &byte| nibble(nibble(crc, byte), byte >> 4))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use fitparser::profile::MesgNum;
    use fitparser::{FitDataRecord, Value};

    use super::*;
    use crate::record::{
        Measurement, RecordBuilder, RecordEnd, RecordingEvent, RecordingStart, TrainerMeasurement,
    };
    use crate::runner::WorkoutEvent;
    use crate::workout_parser::{Block, Workout};

    /** 2026-11-01T10:00:00Z */
    const STARTED_AT: i64 = 1_793_527_200_000;

    #[test]
    fn a_ride_is_a_valid_activity_with_a_record_per_second() {
        let record = ride(|builder| {
            for second in 0..=10 {
                trainer(
                    builder,
                    second * 1_000,
                    200 + second as i16,
                    second as u32 * 8,
                );
                heart_rate(builder, second * 1_000, Some(120));
            }
        });

        let messages = fitparser::from_bytes(&encode_activity(&record)).unwrap();

        let records = of_kind(&messages, MesgNum::Record);
        assert_eq!(records.len(), 11);
        assert_eq!(field(records[0], "power"), Some(Value::UInt16(200)));
        assert_eq!(field(records[10], "power"), Some(Value::UInt16(210)));
        assert_eq!(field(records[10], "heart_rate"), Some(Value::UInt8(120)));
        assert_eq!(field(records[10], "cadence"), Some(Value::UInt8(90)));
        assert_eq!(field(records[10], "distance"), Some(Value::Float64(80.0)));
        let session = of_kind(&messages, MesgNum::Session)[0];
        assert_eq!(
            field(session, "sub_sport"),
            Some(Value::String("indoor_cycling".into()))
        );
        assert_eq!(
            field(session, "total_timer_time"),
            Some(Value::Float64(10.0))
        );
        assert_eq!(of_kind(&messages, MesgNum::Activity).len(), 1);
    }

    #[test]
    fn a_missing_value_is_left_out_and_a_pause_has_no_records() {
        let record = ride(|builder| {
            trainer(builder, 0, 150, 0);
            builder.apply(2_000, &RecordingEvent::Workout(WorkoutEvent::Paused));
            builder.apply(6_000, &RecordingEvent::Workout(WorkoutEvent::Resumed));
            trainer(builder, 10_000, 160, 50);
        });

        let messages = fitparser::from_bytes(&encode_activity(&record)).unwrap();

        let records = of_kind(&messages, MesgNum::Record);
        // 0..=1 s, then 6..=10 s
        assert_eq!(records.len(), 7);
        assert_eq!(field(records[0], "heart_rate"), None, "no strap");
        assert_eq!(
            field(records[4], "power"),
            None,
            "8 s: more than 3 s after the last power"
        );
        let timer_stops = of_kind(&messages, MesgNum::Event)
            .into_iter()
            .filter(|event| field(event, "event_type") == Some(Value::String("stop_all".into())))
            .count();
        assert_eq!(timer_stops, 2, "the pause and the end");
    }

    #[test]
    fn the_distance_keeps_growing_when_the_trainer_starts_again_from_0() {
        let record = ride(|builder| {
            trainer(builder, 0, 150, 100);
            trainer(builder, 1_000, 150, 110);
            trainer(builder, 2_000, 150, 0);
            trainer(builder, 3_000, 150, 5);
        });

        let messages = fitparser::from_bytes(&encode_activity(&record)).unwrap();

        let records = of_kind(&messages, MesgNum::Record);
        let distances: Vec<_> = records.iter().map(|r| field(r, "distance")).collect();
        assert_eq!(
            distances,
            [0.0, 10.0, 10.0, 15.0].map(|m| Some(Value::Float64(m)))
        );
    }

    #[test]
    fn the_workouts_steps_have_their_targets() {
        let blocks = vec![
            Block::Ramp {
                duration_ms: 60_000,
                power_low: 0.6,
                power_high: 0.4,
                cadence: None,
            },
            Block::SteadyState {
                duration_ms: 30_000,
                power: 1.0,
                cadence: Some(95),
            },
            Block::Resistance {
                duration_ms: 20_000,
                percent: 40,
                cadence: None,
            },
            Block::FreeRide {
                duration_ms: 10_000,
                cadence: Some(80),
            },
        ];
        let name = "é".repeat(200);
        let record = ride_of(&name, blocks, |builder| trainer(builder, 5_000, 150, 0));

        let messages = fitparser::from_bytes(&encode_activity(&record)).unwrap();

        let workout = of_kind(&messages, MesgNum::Workout)[0];
        assert_eq!(field(workout, "num_valid_steps"), Some(Value::UInt16(4)));
        assert_eq!(
            field(workout, "wkt_name"),
            Some(Value::String("é".repeat(127))),
            "cut at a whole character"
        );
        // The raw fields: fitparser names a target's after its type.
        let plan = WorkoutPlan::new(&record.recording.workout.blocks, 250);
        let steps: Vec<HashMap<u8, u32>> = (0..4)
            .map(|index| {
                let fields = step_fields(&plan, index).unwrap();
                fields.iter().map(|f| (f.number, number(f))).collect()
            })
            .collect();
        let range =
            |step: usize, low: u8, high: u8| (steps[step].get(&low), steps[step].get(&high));
        assert_eq!(steps.len(), 4);
        assert_eq!(steps[0][&2], 60_000);
        assert_eq!(steps[0][&3], u32::from(step_target::POWER));
        assert_eq!(range(0, 5, 6), (Some(&1_100), Some(&1_150)));
        assert_eq!(range(1, 5, 6), (Some(&1_250), Some(&1_250)));
        assert_eq!(steps[1][&19], u32::from(step_target::CADENCE));
        assert_eq!(range(1, 21, 22), (Some(&95), Some(&95)));
        assert_eq!(steps[2][&3], u32::from(step_target::OPEN));
        assert_eq!(steps[3][&3], u32::from(step_target::CADENCE));
        assert_eq!(range(3, 5, 6), (Some(&80), Some(&80)));
        assert_eq!(
            field(of_kind(&messages, MesgNum::WorkoutStep)[2], "wkt_step_name"),
            Some(Value::String("Resistance 40 %".into()))
        );
    }

    #[test]
    fn a_target_of_0_w_is_not_a_percentage_of_ftp() {
        let blocks = [
            Block::SteadyState {
                duration_ms: 30_000,
                power: 0.0,
                cadence: None,
            },
            Block::Ramp {
                duration_ms: 60_000,
                power_low: 0.6,
                power_high: 0.0,
                cadence: None,
            },
        ];
        let plan = WorkoutPlan::new(&blocks, 250);
        let range = |index| {
            let fields = step_fields(&plan, index).unwrap();
            [5, 6].map(|n| fields.iter().find(|f| f.number == n).map(number))
        };

        assert_eq!(range(0), [Some(1_001), Some(1_001)]);
        assert_eq!(range(1), [Some(1_001), Some(1_150)]);
    }

    #[test]
    fn each_step_ridden_is_a_lap_that_names_it() {
        let steady = |seconds: u64| Block::SteadyState {
            duration_ms: seconds * 1_000,
            power: 0.8,
            cadence: None,
        };
        let record = ride_of("W", vec![steady(10), steady(20), steady(30)], |builder| {
            for second in 0..=20 {
                trainer(builder, second * 1_000, 200, second as u32 * 10);
                match second {
                    4 => builder.apply(4_000, &RecordingEvent::Workout(WorkoutEvent::Paused)),
                    6 => builder.apply(6_000, &RecordingEvent::Workout(WorkoutEvent::Resumed)),
                    // 3 s into the second step
                    15 => builder.apply(
                        15_000,
                        &RecordingEvent::Workout(WorkoutEvent::Skipped { to_ms: 30_000 }),
                    ),
                    _ => {}
                }
            }
        });

        let messages = fitparser::from_bytes(&encode_activity(&record)).unwrap();

        let laps = of_kind(&messages, MesgNum::Lap);
        let of_laps = |name| -> Vec<_> { laps.iter().map(|lap| field(lap, name)).collect() };
        let floats = |values: [f64; 3]| values.map(|value| Some(Value::Float64(value)));
        let indexes = [0, 1, 2].map(|index| Some(Value::SInt64(index)));
        assert_eq!(of_laps("message_index"), indexes);
        assert_eq!(of_laps("wkt_step_index"), indexes);
        assert_eq!(of_laps("total_elapsed_time"), floats([12.0, 3.0, 5.0]));
        assert_eq!(of_laps("total_timer_time"), floats([10.0, 3.0, 5.0]));
        assert_eq!(of_laps("total_distance"), floats([120.0, 30.0, 50.0]));
        assert_eq!(of_laps("start_time")[1], of_laps("timestamp")[0]);
        let session = of_kind(&messages, MesgNum::Session)[0];
        assert_eq!(field(session, "num_laps"), Some(Value::UInt16(3)));
    }

    #[test]
    fn the_crc_is_the_fit_one() {
        // The FIT SDK's example: the CRC of a header without its CRC
        assert_eq!(crc(b""), 0);
        let header = [14, 0x10, 0x2C, 0x08, 0, 0, 0, 0, b'.', b'F', b'I', b'T'];
        let mut file = header.to_vec();
        file.extend_from_slice(&crc(&header).to_le_bytes());
        assert_eq!(crc(&file), 0, "a CRC over the data and its CRC is 0");
    }

    fn ride(events: impl FnOnce(&mut RecordBuilder)) -> WorkoutRecord {
        ride_of("W", vec![], events)
    }

    fn ride_of(
        name: &str,
        blocks: Vec<Block>,
        events: impl FnOnce(&mut RecordBuilder),
    ) -> WorkoutRecord {
        let mut builder = RecordBuilder::new(RecordingStart {
            workout: Workout {
                name: name.into(),
                blocks,
                cues: vec![],
            },
            ftp_w: 250,
            started_at: STARTED_AT,
        });
        events(&mut builder);
        let elapsed = builder.last_t_ms();
        builder.finish(RecordEnd::Finished, elapsed)
    }

    fn trainer(builder: &mut RecordBuilder, t_ms: u64, power: i16, distance: u32) {
        builder.apply(
            t_ms,
            &RecordingEvent::Measurement(Measurement::Trainer(TrainerMeasurement {
                power_w: Some(power),
                cadence_rpm: Some(90.0),
                speed_kmh: Some(30.0),
                distance_m: Some(distance),
            })),
        );
    }

    fn heart_rate(builder: &mut RecordBuilder, t_ms: u64, bpm: Option<u16>) {
        builder.apply(
            t_ms,
            &RecordingEvent::Measurement(Measurement::HeartRate(bpm)),
        );
    }

    fn number(field: &Field) -> u32 {
        let bytes = field.bytes.iter().take(4).rev();
        bytes.fold(0, |value, &byte| (value << 8) | u32::from(byte))
    }

    fn of_kind(messages: &[FitDataRecord], kind: MesgNum) -> Vec<&FitDataRecord> {
        messages.iter().filter(|m| m.kind() == kind).collect()
    }

    fn field(message: &FitDataRecord, name: &str) -> Option<Value> {
        message
            .fields()
            .iter()
            .find(|f| f.name() == name)
            .map(|f| f.value().clone())
    }
}
