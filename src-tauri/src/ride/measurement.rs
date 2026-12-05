use std::time::{SystemTime, UNIX_EPOCH};

use tokio::sync::broadcast;
use fliets_ftms::{heart_rate::HeartRateMeasurement, indoor_bike_data::IndoorBikeData};
use fliets_workout::record::{Measurement, TrainerMeasurement};

/**
 * Where the trainer and the heart rate monitor publish each measurement as it arrives. The
 * workout recorder and the frontend's emitter subscribe side by side; nobody listening is
 * fine. `MeasurementChannel` in the app.
 */
pub type Measurements = broadcast::Sender<Measurement>;

/**
 * What the trainer sent of one Indoor Bike Data record. A value it didn't send is None, not
 * 0: a recorded 0 W or 0 rpm would be wrong data.
 */
pub fn trainer_measurement(data: &IndoorBikeData) -> Measurement {
    Measurement::Trainer(TrainerMeasurement {
        power_w: data.power,
        cadence_rpm: data.cadence,
        speed_kmh: data.speed,
        distance_m: data.distance,
    })
}

/**
 * The heart rate of one measurement, None while the strap has no skin contact.
 */
pub fn heart_rate_measurement(measurement: &HeartRateMeasurement) -> Measurement {
    Measurement::HeartRate(measurement.current_heart_rate())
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
    fn a_trainer_measurement_keeps_what_the_trainer_sent() {
        let data = IndoorBikeData {
            power: Some(210),
            cadence: Some(91.5),
            distance: Some(1234),
            resistance: Some(4),
            ..IndoorBikeData::default()
        };

        assert_eq!(
            trainer_measurement(&data),
            Measurement::Trainer(TrainerMeasurement {
                power_w: Some(210),
                cadence_rpm: Some(91.5),
                speed_kmh: None,
                distance_m: Some(1234),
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

        assert_eq!(
            heart_rate_measurement(&measurement),
            Measurement::HeartRate(None)
        );
    }

    #[test]
    fn unix_time_is_after_2020() {
        assert!(unix_time_ms() > 1_577_836_800_000);
    }
}
