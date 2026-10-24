use serde::Serialize;
use thiserror::Error;

use crate::bluetooth::byte_utility::{is_flag_set_u16, ByteReader};

use super::units::{Cadence, Power, Resistance, Speed};

/**
 * Sentinels for "data not available" in the expended energy fields (§4.9.1.10-12).
 */
const ENERGY_NOT_AVAILABLE_U16: u16 = 0xFFFF;
const ENERGY_NOT_AVAILABLE_U8: u8 = 0xFF;

/**
 * One Indoor Bike Data record (§4.9). A field is None when the trainer didn't send it.
 */
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndoorBikeData {
    pub speed: Option<Speed>,
    pub average_speed: Option<Speed>,
    pub cadence: Option<Cadence>,
    pub average_cadence: Option<Cadence>,
    /** m */
    pub distance: Option<u32>,
    pub resistance: Option<Resistance>,
    pub power: Option<Power>,
    pub average_power: Option<Power>,
    /** kcal */
    pub total_energy: Option<u16>,
    /** kcal */
    pub energy_per_hour: Option<u16>,
    /** kcal */
    pub energy_per_minute: Option<u8>,
    /** bpm */
    pub heart_rate: Option<u8>,
    pub metabolic_equivalent: Option<f32>,
    /** s */
    pub elapsed_time: Option<u16>,
    /** s */
    pub remaining_time: Option<u16>,
}

/**
 * A single Indoor Bike Data notification. A record that doesn't fit into one notification is
 * split into several (§4.19). Use `IndoorBikeDataAssembler` to put them back together.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct IndoorBikeDataNotification {
    pub flags: u16,
    pub data: IndoorBikeData,
}

#[derive(Debug, Error)]
pub enum IndoorBikeDataError {
    #[error("Indoor bike data is {actual} bytes long, but its flags need {expected}.")]
    TooShort { expected: usize, actual: usize },
}

/**
 * Bit positions in the Indoor Bike Data flags (§4.9.1.1, Table 4.10). The fields follow the
 * flags in this order.
 */
#[repr(u8)]
#[derive(Debug, PartialEq, Copy, Clone)]
pub enum IndoorBikeDataFlags {
    /** Inverted: Instantaneous Speed is present when this bit is 0 */
    MoreData = 0,
    AverageSpeed = 1,
    /** The spec table says 0 = present, which contradicts GSS. 1 = present, like the others. */
    InstantaneousCadence = 2,
    AverageCadence = 3,
    TotalDistance = 4,
    ResistanceLevel = 5,
    InstantaneousPower = 6,
    AveragePower = 7,
    ExpendedEnergy = 8,
    HeartRate = 9,
    MetabolicEquivalent = 10,
    ElapsedTime = 11,
    RemainingTime = 12,
}

impl IndoorBikeDataNotification {
    pub fn has_more_data(&self) -> bool {
        is_flag_set_u16(&self.flags, IndoorBikeDataFlags::MoreData as u8)
    }

    fn with_more_data(mut self, more_data: bool) -> IndoorBikeDataNotification {
        let bit = 1 << IndoorBikeDataFlags::MoreData as u16;
        if more_data {
            self.flags |= bit;
        } else {
            self.flags &= !bit;
        }
        self
    }
}

/**
 * Parses one Indoor Bike Data notification. Field offsets follow from the flags. A notification
 * shorter than its flags claim is an error.
 */
pub fn parse_indoor_bike_data(
    data: &[u8],
) -> Result<IndoorBikeDataNotification, IndoorBikeDataError> {
    let mut reader = ByteReader::new(data);
    let too_short = |reader: &ByteReader, size: usize| IndoorBikeDataError::TooShort {
        expected: reader.position() + size,
        actual: data.len(),
    };

    let flags = reader.u16().ok_or_else(|| too_short(&reader, 2))?;
    let has = |flag: IndoorBikeDataFlags| is_flag_set_u16(&flags, flag as u8);

    // Fields are read in spec order. Each read only happens if its flag is set.
    macro_rules! field {
        ($present:expr, $size:expr, $read:expr) => {
            if $present {
                Some($read(&mut reader).ok_or_else(|| too_short(&reader, $size))?)
            } else {
                None
            }
        };
    }

    let speed = field!(!has(IndoorBikeDataFlags::MoreData), 2, ByteReader::u16);
    let average_speed = field!(has(IndoorBikeDataFlags::AverageSpeed), 2, ByteReader::u16);
    let cadence = field!(
        has(IndoorBikeDataFlags::InstantaneousCadence),
        2,
        ByteReader::u16
    );
    let average_cadence = field!(has(IndoorBikeDataFlags::AverageCadence), 2, ByteReader::u16);
    let distance = field!(has(IndoorBikeDataFlags::TotalDistance), 3, ByteReader::u24);
    let resistance = field!(
        has(IndoorBikeDataFlags::ResistanceLevel),
        2,
        ByteReader::i16
    );
    let power = field!(
        has(IndoorBikeDataFlags::InstantaneousPower),
        2,
        ByteReader::i16
    );
    let average_power = field!(has(IndoorBikeDataFlags::AveragePower), 2, ByteReader::i16);
    let has_energy = has(IndoorBikeDataFlags::ExpendedEnergy);
    let total_energy = field!(has_energy, 5, ByteReader::u16);
    let energy_per_hour = field!(has_energy, 3, ByteReader::u16);
    let energy_per_minute = field!(has_energy, 1, ByteReader::u8);
    let heart_rate = field!(has(IndoorBikeDataFlags::HeartRate), 1, ByteReader::u8);
    let metabolic_equivalent = field!(
        has(IndoorBikeDataFlags::MetabolicEquivalent),
        1,
        ByteReader::u8
    );
    let elapsed_time = field!(has(IndoorBikeDataFlags::ElapsedTime), 2, ByteReader::u16);
    let remaining_time = field!(has(IndoorBikeDataFlags::RemainingTime), 2, ByteReader::u16);

    Ok(IndoorBikeDataNotification {
        flags,
        data: IndoorBikeData {
            speed: speed.map(|v| f32::from(v) / 100.0),
            average_speed: average_speed.map(|v| f32::from(v) / 100.0),
            cadence: cadence.map(|v| f32::from(v) * 0.5),
            average_cadence: average_cadence.map(|v| f32::from(v) * 0.5),
            distance,
            resistance,
            power,
            average_power,
            total_energy: total_energy.filter(|v| *v != ENERGY_NOT_AVAILABLE_U16),
            energy_per_hour: energy_per_hour.filter(|v| *v != ENERGY_NOT_AVAILABLE_U16),
            energy_per_minute: energy_per_minute.filter(|v| *v != ENERGY_NOT_AVAILABLE_U8),
            heart_rate,
            metabolic_equivalent: metabolic_equivalent.map(|v| f32::from(v) / 10.0),
            elapsed_time,
            remaining_time,
        },
    })
}

/**
 * Merges split Indoor Bike Data records (§4.19). Notifications with More Data = 1 are
 * collected. The one with More Data = 0 completes the record.
 */
#[derive(Debug, Default)]
pub struct IndoorBikeDataAssembler {
    partial: Option<IndoorBikeDataNotification>,
}

impl IndoorBikeDataAssembler {
    pub fn new() -> IndoorBikeDataAssembler {
        IndoorBikeDataAssembler::default()
    }

    /**
     * Adds a notification. Returns the record once it is complete.
     */
    pub fn push(&mut self, notification: IndoorBikeDataNotification) -> Option<IndoorBikeData> {
        let merged = match self.partial.take() {
            // A field can only be sent once per record. If it shows up again, the end of the
            // previous record was lost, so drop that part.
            Some(partial) if shares_fields(&partial, &notification) => {
                log::debug!("Dropping incomplete indoor bike data record");
                notification
            }
            Some(partial) => merge(partial, notification),
            None => notification,
        };

        if merged.has_more_data() {
            self.partial = Some(merged);
            None
        } else {
            Some(merged.data)
        }
    }
}

fn shares_fields(a: &IndoorBikeDataNotification, b: &IndoorBikeDataNotification) -> bool {
    let more_data = 1 << IndoorBikeDataFlags::MoreData as u16;
    (a.flags & b.flags) & !more_data != 0
}

/**
 * Takes the fields of `next` over `partial`. The More Data bit comes from `next`.
 */
fn merge(
    partial: IndoorBikeDataNotification,
    next: IndoorBikeDataNotification,
) -> IndoorBikeDataNotification {
    let more_data = next.has_more_data();
    let (a, b) = (partial.data, next.data);
    IndoorBikeDataNotification {
        flags: partial.flags | next.flags,
        data: IndoorBikeData {
            speed: b.speed.or(a.speed),
            average_speed: b.average_speed.or(a.average_speed),
            cadence: b.cadence.or(a.cadence),
            average_cadence: b.average_cadence.or(a.average_cadence),
            distance: b.distance.or(a.distance),
            resistance: b.resistance.or(a.resistance),
            power: b.power.or(a.power),
            average_power: b.average_power.or(a.average_power),
            total_energy: b.total_energy.or(a.total_energy),
            energy_per_hour: b.energy_per_hour.or(a.energy_per_hour),
            energy_per_minute: b.energy_per_minute.or(a.energy_per_minute),
            heart_rate: b.heart_rate.or(a.heart_rate),
            metabolic_equivalent: b.metabolic_equivalent.or(a.metabolic_equivalent),
            elapsed_time: b.elapsed_time.or(a.elapsed_time),
            remaining_time: b.remaining_time.or(a.remaining_time),
        },
    }
    .with_more_data(more_data)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    // Flags 0x0044: Instantaneous Speed (bit 0 = 0), Instantaneous Cadence, Instantaneous Power
    const SPEED_CADENCE_POWER: [u8; 8] = [
        0x44, 0x00, // flags
        0x10, 0x27, // speed 10000 * 0.01 km/h
        0xB4, 0x00, // cadence 180 * 0.5 rpm
        0xC8, 0x00, // power 200 W
    ];

    // Every field the parser knows. Flags 0x1FFE: bits 1-12 set, More Data = 0.
    const ALL_FIELDS: [u8; 30] = [
        0xFE, 0x1F, // flags
        0xD2, 0x04, // speed 1234 * 0.01 km/h
        0xE8, 0x03, // average speed 1000 * 0.01 km/h
        0xA1, 0x00, // cadence 161 * 0.5 rpm
        0xA0, 0x00, // average cadence 160 * 0.5 rpm
        0x40, 0xE2, 0x01, // distance 123456 m (u24)
        0xFB, 0xFF, // resistance -5 (s16)
        0x2C, 0x01, // power 300 W
        0xFA, 0x00, // average power 250 W
        0x64, 0x00, // total energy 100 kcal
        0xFF, 0xFF, // energy per hour: not available
        0x0A, // energy per minute 10 kcal
        0x8C, // heart rate 140 bpm
        0x2D, // MET 45 * 0.1
        0x10, 0x0E, // elapsed time 3600 s
        0x2C, 0x01, // remaining time 300 s
    ];

    #[test]
    fn parses_speed_cadence_and_power() {
        let notification = parse_indoor_bike_data(&SPEED_CADENCE_POWER).unwrap();

        assert!(!notification.has_more_data());
        assert_eq!(notification.data.speed, Some(100.0));
        assert_eq!(notification.data.cadence, Some(90.0));
        assert_eq!(notification.data.power, Some(200));
        assert_eq!(notification.data.distance, None);
    }

    #[test]
    fn parses_every_field() {
        let data = parse_indoor_bike_data(&ALL_FIELDS).unwrap().data;

        assert_eq!(
            data,
            IndoorBikeData {
                speed: Some(12.34),
                average_speed: Some(10.0),
                cadence: Some(80.5),
                average_cadence: Some(80.0),
                distance: Some(123_456),
                resistance: Some(-5),
                power: Some(300),
                average_power: Some(250),
                total_energy: Some(100),
                energy_per_hour: None,
                energy_per_minute: Some(10),
                heart_rate: Some(140),
                metabolic_equivalent: Some(4.5),
                elapsed_time: Some(3600),
                remaining_time: Some(300),
            }
        );
    }

    #[test]
    fn speed_keeps_fractions() {
        // 2550 * 0.01 km/h
        let data = parse_indoor_bike_data(&[0x00, 0x00, 0xF6, 0x09])
            .unwrap()
            .data;

        assert_eq!(data.speed, Some(25.5));
    }

    #[test]
    fn average_power_is_not_mistaken_for_more_data() {
        // Bit 7 (Average Power) set, bit 0 clear: speed is present.
        let data = parse_indoor_bike_data(&[0x80, 0x00, 0x10, 0x27, 0x96, 0x00])
            .unwrap()
            .data;

        assert_eq!(data.speed, Some(100.0));
        assert_eq!(data.average_power, Some(150));
    }

    #[test]
    fn resistance_is_two_bytes_and_shifts_power() {
        // Flags 0x0060: speed, resistance (s16), power
        let data = parse_indoor_bike_data(&[0x60, 0x00, 0x10, 0x27, 0x0A, 0x00, 0xC8, 0x00])
            .unwrap()
            .data;

        assert_eq!(data.resistance, Some(10));
        assert_eq!(data.power, Some(200));
    }

    #[test]
    fn distance_is_little_endian() {
        // Flags 0x0010: speed, total distance 1000 m
        let data = parse_indoor_bike_data(&[0x10, 0x00, 0x00, 0x00, 0xE8, 0x03, 0x00])
            .unwrap()
            .data;

        assert_eq!(data.distance, Some(1000));
    }

    #[test]
    fn reads_flags_from_second_byte() {
        // Flags 0x0200: speed, heart rate
        let data = parse_indoor_bike_data(&[0x00, 0x02, 0x00, 0x00, 0x78])
            .unwrap()
            .data;

        assert_eq!(data.heart_rate, Some(120));
    }

    #[test]
    fn negative_power_is_signed() {
        // Flags 0x0040: speed, power -20 W
        let data = parse_indoor_bike_data(&[0x40, 0x00, 0x00, 0x00, 0xEC, 0xFF])
            .unwrap()
            .data;

        assert_eq!(data.power, Some(-20));
    }

    #[test]
    fn truncated_field_is_an_error() {
        let result = parse_indoor_bike_data(&SPEED_CADENCE_POWER[..7]);

        assert!(matches!(
            result,
            Err(IndoorBikeDataError::TooShort {
                expected: 8,
                actual: 7
            })
        ));
    }

    #[test]
    fn missing_flags_is_an_error() {
        assert!(parse_indoor_bike_data(&[]).is_err());
        assert!(parse_indoor_bike_data(&[0x44]).is_err());
    }

    #[test]
    fn single_notification_record_is_complete() {
        let mut assembler = IndoorBikeDataAssembler::new();

        let data = assembler.push(parse_indoor_bike_data(&SPEED_CADENCE_POWER).unwrap());

        assert_eq!(data.map(|d| d.power), Some(Some(200)));
    }

    #[test]
    fn split_record_is_merged_until_more_data_is_0() {
        let mut assembler = IndoorBikeDataAssembler::new();
        // More Data = 1, power 200 W
        let first = parse_indoor_bike_data(&[0x41, 0x00, 0xC8, 0x00]).unwrap();
        // More Data = 1, heart rate 130 bpm
        let second = parse_indoor_bike_data(&[0x01, 0x02, 0x82]).unwrap();
        // More Data = 0, speed 30 km/h, cadence 90 rpm
        let last = parse_indoor_bike_data(&[0x04, 0x00, 0xB8, 0x0B, 0xB4, 0x00]).unwrap();

        assert_eq!(assembler.push(first), None);
        assert_eq!(assembler.push(second), None);
        let data = assembler.push(last).unwrap();

        assert_eq!(data.power, Some(200));
        assert_eq!(data.heart_rate, Some(130));
        assert_eq!(data.speed, Some(30.0));
        assert_eq!(data.cadence, Some(90.0));
    }

    #[test]
    fn repeated_field_drops_the_incomplete_record() {
        let mut assembler = IndoorBikeDataAssembler::new();
        // More Data = 1, power 200 W. The rest of this record is lost.
        assembler.push(parse_indoor_bike_data(&[0x41, 0x00, 0xC8, 0x00]).unwrap());
        // A new record starts: More Data = 1, power 210 W, then More Data = 0 with speed only.
        assembler.push(parse_indoor_bike_data(&[0x41, 0x00, 0xD2, 0x00]).unwrap());
        let data = assembler
            .push(parse_indoor_bike_data(&[0x00, 0x00, 0x10, 0x27]).unwrap())
            .unwrap();

        assert_eq!(data.power, Some(210));
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(
            data in prop::collection::vec(any::<u8>(), 0..40),
        ) {
            let _ = parse_indoor_bike_data(&data);
        }

        #[test]
        fn parses_exactly_when_long_enough_for_its_flags(
            flags in any::<u16>(),
            body in prop::collection::vec(any::<u8>(), 0..40),
        ) {
            let mut data = flags.to_le_bytes().to_vec();
            data.extend(&body);

            let parsed = parse_indoor_bike_data(&data);

            prop_assert_eq!(parsed.is_ok(), body.len() >= field_bytes(flags));
            if let Ok(notification) = parsed {
                prop_assert_eq!(notification.flags, flags);
            }
        }

        #[test]
        fn assembler_never_panics(
            notifications in prop::collection::vec(
                prop::collection::vec(any::<u8>(), 0..40),
                0..10,
            ),
        ) {
            let mut assembler = IndoorBikeDataAssembler::new();
            for data in notifications {
                if let Ok(notification) = parse_indoor_bike_data(&data) {
                    assembler.push(notification);
                }
            }
        }
    }

    /** Bytes after the flags that `flags` asks for, from the table in §4.9.1. */
    fn field_bytes(flags: u16) -> usize {
        // (bit, size). Bit 0 (More Data) is inverted: speed is present when it is 0.
        const SIZES: [(u16, usize); 12] = [
            (1, 2),
            (2, 2),
            (3, 2),
            (4, 3),
            (5, 2),
            (6, 2),
            (7, 2),
            (8, 5),
            (9, 1),
            (10, 1),
            (11, 2),
            (12, 2),
        ];
        let speed = if flags & 1 == 0 { 2 } else { 0 };
        speed
            + SIZES
                .iter()
                .filter(|(bit, _)| flags & (1 << bit) != 0)
                .map(|(_, size)| size)
                .sum::<usize>()
    }
}
