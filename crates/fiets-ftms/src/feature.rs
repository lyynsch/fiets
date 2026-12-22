use crate::byte_utility::{is_flag_set_u32, ByteReader};

const RESISTANCE_TARGET_SETTING_BIT: u8 = 2;
const POWER_TARGET_SETTING_BIT: u8 = 3;
const INDOOR_BIKE_SIMULATION_SETTING_BIT: u8 = 13;

/**
 * Fitness Machine Feature (§4.3): what the trainer measures and which targets it accepts.
 */
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FitnessMachineFeatures {
    pub machine_features: u32,
    pub target_setting_features: u32,
}

impl FitnessMachineFeatures {
    pub fn supports_power_target(&self) -> bool {
        is_flag_set_u32(&self.target_setting_features, POWER_TARGET_SETTING_BIT)
    }

    pub fn supports_resistance_target(&self) -> bool {
        is_flag_set_u32(&self.target_setting_features, RESISTANCE_TARGET_SETTING_BIT)
    }

    pub fn supports_simulation(&self) -> bool {
        is_flag_set_u32(
            &self.target_setting_features,
            INDOOR_BIKE_SIMULATION_SETTING_BIT,
        )
    }
}

/**
 * Supported Power Range (§4.14) [GSS]: min (s16), max (s16), minimum increment (u16), in W.
 * Min and max are the trainer's extremes, independent of the current speed.
 */
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SupportedPowerRange {
    pub min: i16,
    pub max: i16,
    pub increment: u16,
}

impl SupportedPowerRange {
    /**
     * The supported target closest to `watts`: clamped to min/max and rounded to a multiple
     * of the increment above min.
     */
    pub fn clamp(&self, watts: u16) -> i16 {
        let (min, max) = (i32::from(self.min), i32::from(self.max));
        let mut target = i32::from(watts).clamp(min, max);

        let increment = i32::from(self.increment);
        if increment > 1 {
            let steps = (target - min + increment / 2) / increment;
            target = min + steps * increment;
            if target > max {
                target -= increment;
            }
        }

        // Between min and max, so it fits.
        i16::try_from(target).unwrap_or(self.max)
    }
}

/**
 * Supported Resistance Level Range [GSS]: min (s16), max (s16), minimum increment (u16), each
 * in steps of 0.1.
 */
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SupportedResistanceRange {
    pub min: i16,
    pub max: i16,
    pub increment: u16,
}

impl SupportedResistanceRange {
    /**
     * The lowest level a Set Target Resistance Level parameter (u8, 0.1) can express that the
     * range supports: min, or the first step above it that isn't negative. None if no level
     * between 0 and 25.5 is on the range's steps.
     */
    pub fn lowest_settable(&self) -> Option<u8> {
        let (min, max) = (i32::from(self.min), i32::from(self.max));
        let increment = i32::from(self.increment.max(1));
        let steps = if min < 0 {
            (-min + increment - 1) / increment
        } else {
            0
        };
        let lowest = min + steps * increment;
        if lowest > max {
            return None;
        }
        u8::try_from(lowest).ok()
    }

    /**
     * The level `percent` (at most 100) of the way from `lowest_settable` to the highest level
     * the parameter can express (25.5) that the range supports, on the range's steps. None if
     * there is no settable level.
     */
    pub fn level_at(&self, percent: u8) -> Option<u8> {
        let lowest = i32::from(self.lowest_settable()?);
        let increment = i32::from(self.increment.max(1));
        let highest = i32::from(self.max).min(i32::from(u8::MAX));
        let steps = (highest - lowest) / increment;
        let step = (steps * i32::from(percent.min(100)) + 50) / 100;
        u8::try_from(lowest + step * increment).ok()
    }
}

/**
 * Parses the 8 byte Feature value: machine features (u32), target setting features (u32).
 */
pub fn parse_features(data: &[u8]) -> Option<FitnessMachineFeatures> {
    let mut reader = ByteReader::new(data);
    Some(FitnessMachineFeatures {
        machine_features: reader.u32()?,
        target_setting_features: reader.u32()?,
    })
}

/**
 * Parses the Supported Power Range. Returns None if it's too short or min is above max.
 */
pub fn parse_supported_power_range(data: &[u8]) -> Option<SupportedPowerRange> {
    let mut reader = ByteReader::new(data);
    let range = SupportedPowerRange {
        min: reader.i16()?,
        max: reader.i16()?,
        increment: reader.u16()?,
    };
    (range.min <= range.max).then_some(range)
}

/**
 * Parses the Supported Resistance Level Range. Returns None if it's too short or min is above
 * max. A Thinkrider trainer sends 3 bytes, min, max and increment as a u8 each (1, 200, 1):
 * they are taken in the unit of the Set Target Resistance Level parameter, a u8 too.
 */
pub fn parse_supported_resistance_range(data: &[u8]) -> Option<SupportedResistanceRange> {
    let range = if let [min, max, increment] = *data {
        SupportedResistanceRange {
            min: min.into(),
            max: max.into(),
            increment: increment.into(),
        }
    } else {
        let mut reader = ByteReader::new(data);
        SupportedResistanceRange {
            min: reader.i16()?,
            max: reader.i16()?,
            increment: reader.u16()?,
        }
    };
    (range.min <= range.max).then_some(range)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn parses_the_supported_resistance_range() {
        // -10.0 to 100.0, in steps of 0.5
        let range = parse_supported_resistance_range(&[0x9C, 0xFF, 0xE8, 0x03, 0x05, 0x00]);

        assert_eq!(
            range,
            Some(SupportedResistanceRange {
                min: -100,
                max: 1000,
                increment: 5
            })
        );
        assert_eq!(parse_supported_resistance_range(&[0x00, 0x00]), None);
        assert_eq!(
            parse_supported_resistance_range(&[0x00, 0x00, 0x01, 0x00]),
            None
        );
        assert_eq!(
            parse_supported_resistance_range(&[0x0A, 0x00, 0x05, 0x00, 0x01, 0x00]),
            None,
            "min above max"
        );
    }

    #[test]
    fn parses_the_one_byte_values_of_a_thinkrider() {
        assert_eq!(
            parse_supported_resistance_range(&[0x01, 0xC8, 0x01]),
            Some(SupportedResistanceRange {
                min: 1,
                max: 200,
                increment: 1
            })
        );
        assert_eq!(parse_supported_resistance_range(&[5, 4, 1]), None);
    }

    #[test]
    fn a_resistance_level_is_a_share_of_the_settable_range() {
        let range = |min, max, increment| SupportedResistanceRange {
            min,
            max,
            increment,
        };

        let thinkrider = range(1, 200, 1);
        assert_eq!(thinkrider.level_at(0), Some(1));
        assert_eq!(thinkrider.level_at(50), Some(101));
        assert_eq!(thinkrider.level_at(100), Some(200));
        assert_eq!(thinkrider.level_at(255), Some(200));
        assert_eq!(range(-25, 200, 10).level_at(0), Some(5));
        assert_eq!(range(-25, 200, 10).level_at(100), Some(195));
        assert_eq!(range(0, 1_000, 10).level_at(100), Some(250), "up to 25.5");
        assert_eq!(range(50, 50, 0).level_at(70), Some(50));
        assert_eq!(range(300, 400, 1).level_at(50), None);
    }

    #[test]
    fn the_lowest_settable_resistance_is_on_the_range_s_steps() {
        let range = |min, max, increment| SupportedResistanceRange {
            min,
            max,
            increment,
        };

        assert_eq!(range(10, 200, 10).lowest_settable(), Some(10));
        assert_eq!(range(0, 200, 10).lowest_settable(), Some(0));
        assert_eq!(range(-25, 200, 10).lowest_settable(), Some(5));
        assert_eq!(range(-25, 200, 0).lowest_settable(), Some(0));
        assert_eq!(range(-25, -5, 10).lowest_settable(), None, "all negative");
        assert_eq!(range(300, 400, 1).lowest_settable(), None, "above 25.5");
    }

    #[test]
    fn parses_features() {
        // Cadence + power measurement, power target + indoor bike simulation
        let features = parse_features(&[0x02, 0x40, 0x00, 0x00, 0x08, 0x20, 0x00, 0x00]).unwrap();

        assert_eq!(features.machine_features, 0x0000_4002);
        assert_eq!(features.target_setting_features, 0x0000_2008);
        assert!(features.supports_power_target());
        assert!(features.supports_simulation());
        assert!(!features.supports_resistance_target());
    }

    #[test]
    fn power_target_bit_is_bit_3() {
        let features = parse_features(&[0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00]).unwrap();

        assert!(!features.supports_power_target());
    }

    #[test]
    fn resistance_target_bit_is_bit_2() {
        let features = parse_features(&[0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00]).unwrap();

        assert!(features.supports_resistance_target());
        assert!(!features.supports_simulation());
    }

    #[test]
    fn short_features_are_rejected() {
        assert_eq!(parse_features(&[0x02, 0x40, 0x00, 0x00, 0x08]), None);
    }

    #[test]
    fn parses_supported_power_range() {
        // 0 W .. 2000 W in 1 W steps
        let range = parse_supported_power_range(&[0x00, 0x00, 0xD0, 0x07, 0x01, 0x00]).unwrap();

        assert_eq!(
            range,
            SupportedPowerRange {
                min: 0,
                max: 2000,
                increment: 1
            }
        );
    }

    #[test]
    fn rejects_invalid_power_ranges() {
        assert_eq!(parse_supported_power_range(&[0x00, 0x00, 0xD0, 0x07]), None);
        // min 2000, max 0
        assert_eq!(
            parse_supported_power_range(&[0xD0, 0x07, 0x00, 0x00, 0x01, 0x00]),
            None
        );
    }

    #[test]
    fn clamps_to_min_and_max() {
        let range = SupportedPowerRange {
            min: 25,
            max: 1500,
            increment: 1,
        };

        assert_eq!(range.clamp(0), 25);
        assert_eq!(range.clamp(200), 200);
        assert_eq!(range.clamp(4000), 1500);
        assert_eq!(range.clamp(u16::MAX), 1500);
    }

    #[test]
    fn rounds_to_the_increment() {
        let range = SupportedPowerRange {
            min: 0,
            max: 1000,
            increment: 5,
        };

        assert_eq!(range.clamp(202), 200);
        assert_eq!(range.clamp(203), 205);
        assert_eq!(range.clamp(1000), 1000);
    }

    #[test]
    fn rounding_stays_below_max() {
        // Steps from min: 10, 20, ..., 1000. 1005 isn't one, 1003 rounds up past max.
        let range = SupportedPowerRange {
            min: 10,
            max: 1005,
            increment: 10,
        };

        assert_eq!(range.clamp(1003), 1000);
    }

    #[test]
    fn zero_increment_does_not_round() {
        let range = SupportedPowerRange {
            min: 0,
            max: 1000,
            increment: 0,
        };

        assert_eq!(range.clamp(203), 203);
    }

    proptest! {
        #[test]
        fn features_parse_exactly_from_8_bytes(
            data in prop::collection::vec(any::<u8>(), 0..16),
        ) {
            prop_assert_eq!(parse_features(&data).is_some(), data.len() >= 8);
        }

        #[test]
        fn parsed_power_range_is_ordered(
            data in prop::collection::vec(any::<u8>(), 0..16),
            watts in any::<u16>(),
        ) {
            if let Some(range) = parse_supported_power_range(&data) {
                prop_assert!(range.min <= range.max);
                let clamped = range.clamp(watts);
                prop_assert!(range.min <= clamped && clamped <= range.max);
                if range.increment > 1 {
                    let above_min = i32::from(clamped) - i32::from(range.min);
                    prop_assert_eq!(above_min % i32::from(range.increment), 0);
                }
            }
        }
    }
}
