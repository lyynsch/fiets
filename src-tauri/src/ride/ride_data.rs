use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use velo_ftms::{
    heart_rate::HeartRateMeasurement,
    indoor_bike_data::IndoorBikeData,
    units::{Cadence, HeartRate, Power, Resistance, Speed},
};
use velo_workout::record::{Measurement, TrainerMeasurement};

/**
 * One Indoor Bike Data record (IPC payload of RIDE_DATA). A value the trainer didn't send is
 * None, not 0: a recorded 0 W or 0 rpm would be wrong data.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RideData {
    /** km/h */
    speed: Option<Speed>,
    /** W */
    power: Option<Power>,
    /** rpm */
    cadence: Option<Cadence>,
    resistance: Option<Resistance>,
    /** m, the trainer's total */
    distance: Option<u32>,
    /** ms since the Unix epoch, when the record was received */
    timestamp: u64,
}

impl RideData {
    pub fn from_bike_data(bike_data: IndoorBikeData, timestamp: u64) -> RideData {
        RideData {
            distance: bike_data.distance,
            power: bike_data.power,
            speed: bike_data.speed,
            cadence: bike_data.cadence,
            resistance: bike_data.resistance,
            timestamp,
        }
    }
}

/** What the recorder keeps of a trainer record */
impl From<&RideData> for Measurement {
    fn from(data: &RideData) -> Measurement {
        Measurement::Trainer(TrainerMeasurement {
            power_w: data.power,
            cadence_rpm: data.cadence,
            speed_kmh: data.speed,
            distance_m: data.distance,
        })
    }
}

impl From<&HeartRateData> for Measurement {
    fn from(data: &HeartRateData) -> Measurement {
        Measurement::HeartRate(data.heart_rate)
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

        assert_eq!(ride_data.distance, Some(1234));
        assert_eq!(ride_data.timestamp, 1_700_000_000_000);
        assert_eq!(ride_data.power, Some(200));
        assert_eq!(ride_data.speed, Some(30.5));
    }

    #[test]
    fn a_value_the_trainer_did_not_send_is_null_not_zero() {
        let ride_data = RideData::from_bike_data(IndoorBikeData::default(), 5);

        let json = serde_json::to_value(&ride_data).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "speed": null,
                "power": null,
                "cadence": null,
                "resistance": null,
                "distance": null,
                "timestamp": 5,
            })
        );
    }

    #[test]
    fn a_measurement_keeps_what_the_trainer_sent() {
        let bike_data = IndoorBikeData {
            power: Some(210),
            cadence: Some(91.5),
            ..IndoorBikeData::default()
        };

        let measurement = Measurement::from(&RideData::from_bike_data(bike_data, 5));

        assert_eq!(
            measurement,
            Measurement::Trainer(TrainerMeasurement {
                power_w: Some(210),
                cadence_rpm: Some(91.5),
                speed_kmh: None,
                distance_m: None,
            })
        );
    }

    #[test]
    fn a_heart_rate_without_contact_is_measured_as_none() {
        let measurement = HeartRateMeasurement {
            heart_rate: 72,
            sensor_contact: Some(false),
            ..HeartRateMeasurement::default()
        };

        let data = HeartRateData::from_measurement(&measurement, 5);

        assert_eq!(Measurement::from(&data), Measurement::HeartRate(None));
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
