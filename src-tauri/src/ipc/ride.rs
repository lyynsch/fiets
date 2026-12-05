use serde::Serialize;
use fliets_workout::record::{Measurement, TrainerMeasurement};

/**
 * One Indoor Bike Data record (RIDE_DATA). A value the trainer didn't send is None, not 0.
 * `RideData` in src/ride/rideData.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RideData {
    /** km/h */
    speed: Option<f32>,
    /** W */
    power: Option<i16>,
    /** rpm */
    cadence: Option<f32>,
    /** m, the trainer's total */
    distance: Option<u32>,
    /** ms since the Unix epoch, when the record was passed on */
    timestamp: u64,
}

/**
 * The heart rate monitor's latest measurement (HEART_RATE). `HeartRateData` in
 * src/ride/rideData.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartRateData {
    /** bpm, None while the monitor has no skin contact */
    heart_rate: Option<u16>,
    /** ms since the Unix epoch, when the measurement was passed on */
    timestamp: u64,
}

/**
 * A measurement as the frontend gets it, stamped with `timestamp`.
 */
#[derive(Debug, Clone, PartialEq)]
pub enum MeasurementEvent {
    RideData(RideData),
    HeartRate(HeartRateData),
}

impl MeasurementEvent {
    pub fn new(measurement: &Measurement, timestamp: u64) -> MeasurementEvent {
        match *measurement {
            Measurement::Trainer(trainer) => {
                MeasurementEvent::RideData(RideData::new(&trainer, timestamp))
            }
            Measurement::HeartRate(heart_rate) => MeasurementEvent::HeartRate(HeartRateData {
                heart_rate,
                timestamp,
            }),
        }
    }
}

impl RideData {
    fn new(trainer: &TrainerMeasurement, timestamp: u64) -> RideData {
        RideData {
            speed: trainer.speed_kmh,
            power: trainer.power_w,
            cadence: trainer.cadence_rpm,
            distance: trainer.distance_m,
            timestamp,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_the_trainer_did_not_send_is_null_not_zero() {
        let measurement = Measurement::Trainer(TrainerMeasurement {
            power_w: Some(200),
            ..TrainerMeasurement::default()
        });

        assert_eq!(
            json(MeasurementEvent::new(&measurement, 5)),
            serde_json::json!({
                "speed": null,
                "power": 200,
                "cadence": null,
                "distance": null,
                "timestamp": 5,
            })
        );
    }

    #[test]
    fn heart_rate_data_is_camel_case_and_null_without_contact() {
        let event = MeasurementEvent::new(&Measurement::HeartRate(None), 5);

        assert!(matches!(event, MeasurementEvent::HeartRate(_)));
        assert_eq!(
            json(event),
            serde_json::json!({ "heartRate": null, "timestamp": 5 })
        );
    }

    fn json(event: MeasurementEvent) -> serde_json::Value {
        match event {
            MeasurementEvent::RideData(data) => serde_json::to_value(data),
            MeasurementEvent::HeartRate(data) => serde_json::to_value(data),
        }
        .unwrap()
    }
}
