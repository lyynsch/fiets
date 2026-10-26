use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use velo_ftms::{
    heart_rate::HeartRateMeasurement,
    indoor_bike_data::IndoorBikeData,
    units::{Cadence, HeartRate, Incline, Power, Resistance, Speed},
};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RideData {
    speed: Speed,
    power: Power,
    cadence: Cadence,
    resistance: Resistance,
    inclination: Incline,
    /** m */
    distance: u32,
    /** ms since the Unix epoch, when the record was received */
    timestamp: u64,
}

impl RideData {
    pub fn from_bike_data(bike_data: IndoorBikeData, timestamp: u64) -> RideData {
        RideData {
            distance: bike_data.distance.unwrap_or_default(),
            power: bike_data.power.unwrap_or_default(),
            speed: bike_data.speed.unwrap_or_default(),
            cadence: bike_data.cadence.unwrap_or_default(),
            resistance: bike_data.resistance.unwrap_or_default(),
            inclination: 0,
            timestamp,
        }
    }
}

/**
 * The heart rate monitor's latest measurement (IPC payload of HEART_RATE).
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartRateData {
    /** None while the monitor has no skin contact */
    heart_rate: Option<HeartRate>,
    /** ms since the Unix epoch, when the measurement was received */
    timestamp: u64,
}

impl HeartRateData {
    pub fn from_measurement(measurement: &HeartRateMeasurement, timestamp: u64) -> HeartRateData {
        HeartRateData {
            heart_rate: measurement.current_heart_rate(),
            timestamp,
        }
    }

    #[cfg(test)]
    pub fn heart_rate(&self) -> Option<HeartRate> {
        self.heart_rate
    }
}

/**
 * Current time in ms since the Unix epoch. 0 if the system clock is before the epoch.
 */
pub fn unix_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_distance_and_timestamp() {
        let bike_data = IndoorBikeData {
            distance: Some(1234),
            power: Some(200),
            speed: Some(30.5),
            ..IndoorBikeData::default()
        };

        let ride_data = RideData::from_bike_data(bike_data, 1_700_000_000_000);

        assert_eq!(ride_data.distance, 1234);
        assert_eq!(ride_data.timestamp, 1_700_000_000_000);
        assert_eq!(ride_data.power, 200);
        assert_eq!(ride_data.speed, 30.5);
    }

    #[test]
    fn serializes_camel_case_with_all_fields() {
        let ride_data = RideData::from_bike_data(IndoorBikeData::default(), 5);

        let json = serde_json::to_value(&ride_data).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "speed": 0.0,
                "power": 0,
                "cadence": 0.0,
                "resistance": 0,
                "inclination": 0,
                "distance": 0,
                "timestamp": 5,
            })
        );
    }

    #[test]
    fn heart_rate_data_serializes_camel_case_without_a_rate_while_there_is_no_contact() {
        let measurement = HeartRateMeasurement {
            heart_rate: 72,
            sensor_contact: Some(false),
            ..HeartRateMeasurement::default()
        };

        let json = serde_json::to_value(HeartRateData::from_measurement(&measurement, 5)).unwrap();

        assert_eq!(
            json,
            serde_json::json!({ "heartRate": null, "timestamp": 5 })
        );
    }

    #[test]
    fn unix_time_is_after_2020() {
        assert!(unix_time_ms() > 1_577_836_800_000);
    }
}
