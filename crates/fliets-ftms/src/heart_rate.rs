use thiserror::Error;

use crate::byte_utility::{is_flag_set_u8, ByteReader};
use crate::units::{HeartRate, RrInterval};

/**
 * Flag bits of the Heart Rate Measurement [GSS].
 */
const VALUE_FORMAT_U16_BIT: u8 = 0;
const SENSOR_CONTACT_DETECTED_BIT: u8 = 1;
const SENSOR_CONTACT_SUPPORTED_BIT: u8 = 2;
const ENERGY_EXPENDED_BIT: u8 = 3;
const RR_INTERVALS_BIT: u8 = 4;

/**
 * One Heart Rate Measurement notification of the Heart Rate Service.
 */
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeartRateMeasurement {
    pub heart_rate: HeartRate,
    /** Whether the sensor has skin contact. None if it can't tell. */
    pub sensor_contact: Option<bool>,
    /** kJ since the sensor was reset */
    pub energy_expended: Option<u16>,
    /** Oldest first */
    pub rr_intervals: Vec<RrInterval>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum HeartRateMeasurementError {
    #[error("Heart rate measurement is {actual} bytes long, but its flags need {expected}.")]
    TooShort { expected: usize, actual: usize },
}

impl HeartRateMeasurement {
    /**
     * The heart rate, None while the sensor reports it has no skin contact or sends 0 bpm (as
     * chest straps do until they detect a beat).
     */
    pub fn current_heart_rate(&self) -> Option<HeartRate> {
        let no_contact = self.sensor_contact == Some(false);
        (!no_contact && self.heart_rate > 0).then_some(self.heart_rate)
    }
}

/**
 * Parses one Heart Rate Measurement: flags (u8), the heart rate (u8, or u16 if flag bit 0 is
 * set), Energy Expended (u16) if bit 3 is set, and RR-Intervals (u16 each) in the rest if bit 4
 * is set. A measurement shorter than its flags claim, or with half an RR-Interval, is an error.
 */
pub fn parse_heart_rate_measurement(
    data: &[u8],
) -> Result<HeartRateMeasurement, HeartRateMeasurementError> {
    let mut reader = ByteReader::new(data);
    let too_short = |reader: &ByteReader, size: usize| HeartRateMeasurementError::TooShort {
        expected: reader.position() + size,
        actual: data.len(),
    };

    let flags = reader.u8().ok_or_else(|| too_short(&reader, 1))?;
    let has = |bit: u8| is_flag_set_u8(&flags, bit);

    let heart_rate = if has(VALUE_FORMAT_U16_BIT) {
        reader.u16().ok_or_else(|| too_short(&reader, 2))?
    } else {
        u16::from(reader.u8().ok_or_else(|| too_short(&reader, 1))?)
    };
    let sensor_contact =
        has(SENSOR_CONTACT_SUPPORTED_BIT).then(|| has(SENSOR_CONTACT_DETECTED_BIT));
    let energy_expended = if has(ENERGY_EXPENDED_BIT) {
        Some(reader.u16().ok_or_else(|| too_short(&reader, 2))?)
    } else {
        None
    };

    let mut rr_intervals = Vec::new();
    if has(RR_INTERVALS_BIT) {
        let rest = reader.rest();
        if !rest.len().is_multiple_of(2) {
            return Err(HeartRateMeasurementError::TooShort {
                expected: data.len() + 1,
                actual: data.len(),
            });
        }
        let mut intervals = ByteReader::new(rest);
        while let Some(interval) = intervals.u16() {
            rr_intervals.push(interval);
        }
    }

    Ok(HeartRateMeasurement {
        heart_rate,
        sensor_contact,
        energy_expended,
        rr_intervals,
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn parses_a_u8_heart_rate() {
        let measurement = parse_heart_rate_measurement(&[0x00, 0x48]).unwrap();

        assert_eq!(
            measurement,
            HeartRateMeasurement {
                heart_rate: 72,
                ..HeartRateMeasurement::default()
            }
        );
    }

    #[test]
    fn parses_a_u16_heart_rate_little_endian() {
        let measurement = parse_heart_rate_measurement(&[0x01, 0x2C, 0x01]).unwrap();

        assert_eq!(measurement.heart_rate, 300);
    }

    #[test]
    fn parses_sensor_contact() {
        // Bits 1-2: 0b00 and 0b01 not supported, 0b10 not detected, 0b11 detected.
        let contact = |flags: u8| {
            parse_heart_rate_measurement(&[flags, 0x48])
                .unwrap()
                .sensor_contact
        };

        assert_eq!(contact(0b000), None);
        assert_eq!(contact(0b010), None);
        assert_eq!(contact(0b100), Some(false));
        assert_eq!(contact(0b110), Some(true));
    }

    #[test]
    fn parses_energy_expended_and_rr_intervals_in_order() {
        // Flags: u8 heart rate, energy expended, RR-Intervals.
        let data = [0x18, 0x8C, 0x10, 0x00, 0x00, 0x04, 0x20, 0x03];

        let measurement = parse_heart_rate_measurement(&data).unwrap();

        assert_eq!(
            measurement,
            HeartRateMeasurement {
                heart_rate: 140,
                sensor_contact: None,
                energy_expended: Some(16),
                rr_intervals: vec![1024, 800],
            }
        );
    }

    #[test]
    fn rr_intervals_may_be_missing_although_flagged() {
        let measurement = parse_heart_rate_measurement(&[0x10, 0x48]).unwrap();

        assert_eq!(measurement.rr_intervals, Vec::<u16>::new());
    }

    #[test]
    fn a_measurement_shorter_than_its_flags_is_an_error() {
        assert_eq!(
            parse_heart_rate_measurement(&[]),
            Err(HeartRateMeasurementError::TooShort {
                expected: 1,
                actual: 0
            })
        );
        assert_eq!(
            parse_heart_rate_measurement(&[0x01, 0x48]),
            Err(HeartRateMeasurementError::TooShort {
                expected: 3,
                actual: 2
            })
        );
        assert_eq!(
            parse_heart_rate_measurement(&[0x08, 0x48, 0x10]),
            Err(HeartRateMeasurementError::TooShort {
                expected: 4,
                actual: 3
            })
        );
    }

    #[test]
    fn half_an_rr_interval_is_an_error() {
        assert_eq!(
            parse_heart_rate_measurement(&[0x10, 0x48, 0x00, 0x04, 0x20]),
            Err(HeartRateMeasurementError::TooShort {
                expected: 6,
                actual: 5
            })
        );
    }

    #[test]
    fn no_contact_and_zero_bpm_are_no_current_heart_rate() {
        let measurement = |heart_rate, sensor_contact| HeartRateMeasurement {
            heart_rate,
            sensor_contact,
            ..HeartRateMeasurement::default()
        };

        assert_eq!(measurement(72, None).current_heart_rate(), Some(72));
        assert_eq!(measurement(72, Some(true)).current_heart_rate(), Some(72));
        assert_eq!(measurement(72, Some(false)).current_heart_rate(), None);
        assert_eq!(measurement(0, Some(true)).current_heart_rate(), None);
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(data in prop::collection::vec(any::<u8>(), 0..24)) {
            let _ = parse_heart_rate_measurement(&data);
        }

        #[test]
        fn parses_exactly_when_long_enough_for_its_flags(
            flags in any::<u8>(),
            body in prop::collection::vec(any::<u8>(), 0..24),
        ) {
            let mut data = vec![flags];
            data.extend(&body);
            let fixed = 1 + usize::from(flags & 0x01 != 0) + if flags & 0x08 != 0 { 2 } else { 0 };
            let rr_bytes = body.len().saturating_sub(fixed);
            let complete = body.len() >= fixed && (flags & 0x10 == 0 || rr_bytes % 2 == 0);

            let parsed = parse_heart_rate_measurement(&data);

            prop_assert_eq!(parsed.is_ok(), complete);
            if let Ok(measurement) = parsed {
                let expected_intervals = if flags & 0x10 != 0 { rr_bytes / 2 } else { 0 };
                prop_assert_eq!(measurement.rr_intervals.len(), expected_intervals);
            }
        }
    }
}
