use serde::ser::{Serialize, SerializeStruct, Serializer};
use thiserror::Error;

use crate::{
    bluetooth::{
        connectivity::{ConnectionError, SubscriptionError},
        fms::control_point::ControlPointError,
    },
    commands::workout::WorkoutError,
    ride::{ride_controller::RideControllerError, ride_data_provider::RideDataProviderError},
    workout::workout_parser::WorkoutParserError,
};

pub type AppResult<T> = Result<T, AppError>;

/**
 * The error every command returns. Module errors convert into it with `?`.
 * It reaches the frontend as `{ kind, message }`, see `src/errors.ts`.
 */
#[derive(Debug, Error)]
pub enum AppError {
    #[error("Bluetooth is unavailable. {0}")]
    BluetoothUnavailable(ConnectionError),
    #[error("No device is connected.")]
    NotConnected,
    #[error("No trainer is set up. Connect to a trainer first.")]
    NoTrainer,
    #[error("The connected device does not support the Fitness Machine Service.")]
    UnsupportedDevice,
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    #[error(transparent)]
    Subscription(#[from] SubscriptionError),
    #[error(transparent)]
    ControlPoint(#[from] ControlPointError),
    #[error(transparent)]
    RideController(#[from] RideControllerError),
    #[error(transparent)]
    RideDataProvider(#[from] RideDataProviderError),
    #[error(transparent)]
    WorkoutParser(#[from] WorkoutParserError),
    #[error(transparent)]
    Workout(#[from] WorkoutError),
}

impl AppError {
    /**
     * Stable identifier the frontend can match on. Keep in sync with `AppErrorKind`.
     */
    pub fn kind(&self) -> &'static str {
        match self {
            AppError::BluetoothUnavailable(_) => "bluetoothUnavailable",
            AppError::NotConnected => "notConnected",
            AppError::NoTrainer => "noTrainer",
            AppError::UnsupportedDevice => "unsupportedDevice",
            AppError::Connection(_) => "connection",
            AppError::Subscription(_) => "subscription",
            AppError::ControlPoint(_) => "controlPoint",
            AppError::RideController(_) => "rideController",
            AppError::RideDataProvider(_) => "rideDataProvider",
            AppError::WorkoutParser(_) => "workoutParser",
            AppError::Workout(_) => "workout",
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("AppError", 2)?;
        state.serialize_field("kind", self.kind())?;
        state.serialize_field("message", &self.to_string())?;
        state.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_kind_and_message() {
        let error = AppError::from(WorkoutError::NotRunning);

        let json = serde_json::to_value(&error).unwrap();

        assert_eq!(
            json,
            serde_json::json!({ "kind": "workout", "message": "No workout is running." })
        );
    }

    #[test]
    fn keeps_the_cause_in_the_message() {
        let error = AppError::BluetoothUnavailable(ConnectionError::NoAdapter);

        assert_eq!(
            error.to_string(),
            "Bluetooth is unavailable. No Bluetooth adapter found."
        );
    }
}
