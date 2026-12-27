use fiets_ftms::{
    connectivity::{ConnectionError, SubscriptionError},
    control_point::ControlPointError,
    gatt::ServiceKind,
};
use fiets_store::error::StoreError;
use fiets_workout::recipes::RecipeError;
use fiets_workout::workout_file::WorkoutFileError;
use serde::ser::{Serialize, SerializeStruct, Serializer};
use thiserror::Error;

use crate::{
    app::export::ExportError,
    app::intervals::IntervalsServiceError,
    app::sync::SyncServiceError,
    bluetooth::{discovery::DeviceKind, error::BluetoothError},
    ride::{ride_controller::RideControllerError, workout::WorkoutError},
};

pub type AppResult<T> = Result<T, AppError>;

/**
 * The error every command returns. Module errors convert into it with `?`.
 * It reaches the frontend as `{ kind, message }`, see `src/errors.ts`.
 */
#[derive(Debug, Error)]
pub enum AppError {
    #[error("Bluetooth is unavailable. {0}")]
    BluetoothUnavailable(BluetoothError),
    #[error("Bluetooth is turned off. Turn it on and try again.")]
    BluetoothOff,
    #[error("No trainer is set up. Connect to a trainer first.")]
    NoTrainer,
    /** The service the device lacks */
    #[error("The connected device does not support the {0}.")]
    UnsupportedDevice(ServiceKind),
    /** What the device is connected as already */
    #[error("This device is already connected as the {0}. Disconnect it first.")]
    DeviceInUse(DeviceKind),
    #[error("Fiets is shutting down.")]
    ShuttingDown,
    #[error(transparent)]
    Bluetooth(#[from] BluetoothError),
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    #[error(transparent)]
    Subscription(#[from] SubscriptionError),
    #[error(transparent)]
    ControlPoint(#[from] ControlPointError),
    #[error(transparent)]
    RideController(#[from] RideControllerError),
    #[error(transparent)]
    WorkoutFile(#[from] WorkoutFileError),
    /** A built-in workout that isn't there, or a length it can't be made at */
    #[error(transparent)]
    BuiltInWorkout(#[from] RecipeError),
    #[error(transparent)]
    Workout(WorkoutError),
    /** The database failed: unavailable, or a read or write that didn't go through */
    #[error(transparent)]
    Storage(#[from] StoreError),
    /** Connecting to intervals.icu, or a call to it, failed */
    #[error(transparent)]
    Intervals(IntervalsServiceError),
    /**
     * The rider signed in to another intervals.icu athlete than the plans are linked to: the
     * frontend asks before connecting it (which unlinks them, on every synced device)
     */
    #[error("Your plans are linked to {linked}'s intervals.icu account, and you signed in as {signed_in}. Connecting {signed_in} unlinks them.")]
    AnotherAthlete { linked: String, signed_in: String },
    /** Connecting the storage to sync through, or syncing, failed */
    #[error(transparent)]
    Sync(SyncServiceError),
    /** Writing the data export failed */
    #[error(transparent)]
    Export(ExportError),
}

impl AppError {
    /**
     * Stable identifier the frontend can match on. Keep in sync with `AppErrorKind`.
     */
    pub fn kind(&self) -> &'static str {
        match self {
            AppError::BluetoothUnavailable(_) => "bluetoothUnavailable",
            AppError::BluetoothOff => "bluetoothOff",
            AppError::NoTrainer => "noTrainer",
            AppError::UnsupportedDevice(_) => "unsupportedDevice",
            AppError::DeviceInUse(_) => "deviceInUse",
            AppError::ShuttingDown => "shuttingDown",
            AppError::Bluetooth(_) => "bluetooth",
            AppError::Connection(_) => "connection",
            AppError::Subscription(_) => "subscription",
            AppError::ControlPoint(_) => "controlPoint",
            AppError::RideController(_) => "rideController",
            AppError::WorkoutFile(_) => "workoutFile",
            AppError::BuiltInWorkout(_) => "builtInWorkout",
            AppError::Workout(_) => "workout",
            AppError::Storage(_) => "storage",
            AppError::Intervals(_) => "intervals",
            AppError::AnotherAthlete { .. } => "anotherAthlete",
            AppError::Sync(_) => "sync",
            AppError::Export(_) => "export",
        }
    }
}

/**
 * A missing trainer is the same error whether a workout or a command noticed it, so the
 * frontend gets one `noTrainer` kind for both.
 */
impl From<WorkoutError> for AppError {
    fn from(error: WorkoutError) -> Self {
        match error {
            WorkoutError::NoTrainer => AppError::NoTrainer,
            error => AppError::Workout(error),
        }
    }
}

impl From<IntervalsServiceError> for AppError {
    /** A database failure is one, wherever it happened */
    fn from(error: IntervalsServiceError) -> Self {
        match error {
            IntervalsServiceError::Storage(error) => AppError::Storage(error),
            IntervalsServiceError::AnotherAthlete { linked, signed_in } => {
                AppError::AnotherAthlete { linked, signed_in }
            }
            error => AppError::Intervals(error),
        }
    }
}

impl From<SyncServiceError> for AppError {
    /** A database failure is one, wherever it happened */
    fn from(error: SyncServiceError) -> Self {
        match error {
            SyncServiceError::Storage(error) => AppError::Storage(error),
            error => AppError::Sync(error),
        }
    }
}

impl From<ExportError> for AppError {
    /** A database failure is one, wherever it happened */
    fn from(error: ExportError) -> Self {
        match error {
            ExportError::Storage(error) => AppError::Storage(error),
            error => AppError::Export(error),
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
    use std::collections::BTreeSet;

    use super::*;

    const ERRORS_TS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../src/errors.ts"));

    #[test]
    fn kinds_match_the_frontend_app_error_kind() {
        let errors = one_of_each_variant();
        let rust_kinds: Vec<&str> = errors.iter().map(AppError::kind).collect();
        let unique_kinds: BTreeSet<&str> = rust_kinds.iter().copied().collect();

        assert_eq!(
            unique_kinds.len(),
            rust_kinds.len(),
            "duplicate kinds: {rust_kinds:?}"
        );
        assert_eq!(unique_kinds, frontend_kinds());
    }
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
    fn a_workout_without_a_trainer_is_a_no_trainer_error() {
        let error = AppError::from(WorkoutError::NoTrainer);

        assert_eq!(error.kind(), "noTrainer");
        assert_eq!(error.to_string(), AppError::NoTrainer.to_string());
    }

    #[test]
    fn keeps_the_cause_in_the_message() {
        let error = AppError::BluetoothUnavailable(BluetoothError::NoAdapter);

        assert_eq!(
            error.to_string(),
            "Bluetooth is unavailable. No Bluetooth adapter found."
        );
    }

    /// One error per `AppError` variant. The match fails to compile when a variant is added,
    /// as a reminder to add it to the list as well.
    fn one_of_each_variant() -> Vec<AppError> {
        let _exhaustive = |error: &AppError| match error {
            AppError::BluetoothUnavailable(_)
            | AppError::BluetoothOff
            | AppError::NoTrainer
            | AppError::UnsupportedDevice(_)
            | AppError::DeviceInUse(_)
            | AppError::ShuttingDown
            | AppError::Bluetooth(_)
            | AppError::Connection(_)
            | AppError::Subscription(_)
            | AppError::ControlPoint(_)
            | AppError::RideController(_)
            | AppError::WorkoutFile(_)
            | AppError::BuiltInWorkout(_)
            | AppError::Workout(_)
            | AppError::Storage(_)
            | AppError::Intervals(_)
            | AppError::AnotherAthlete { .. }
            | AppError::Sync(_)
            | AppError::Export(_) => (),
        };
        vec![
            AppError::BluetoothUnavailable(BluetoothError::NoAdapter),
            AppError::BluetoothOff,
            AppError::NoTrainer,
            AppError::UnsupportedDevice(ServiceKind::FitnessMachine),
            AppError::DeviceInUse(DeviceKind::HeartRateMonitor),
            AppError::ShuttingDown,
            AppError::Bluetooth(BluetoothError::DeviceNotFound),
            AppError::Connection(ConnectionError::Timeout),
            AppError::Subscription(SubscriptionError::NotifyPropMissing),
            AppError::ControlPoint(ControlPointError::Unknown("test".into())),
            AppError::RideController(RideControllerError::Timeout),
            AppError::WorkoutFile(WorkoutFileError::UnknownFormat),
            AppError::BuiltInWorkout(RecipeError::UnknownRecipe("x".into())),
            AppError::Workout(WorkoutError::NotRunning),
            AppError::Storage(StoreError::WorkerGone),
            AppError::Intervals(IntervalsServiceError::NotConfigured),
            AppError::AnotherAthlete {
                linked: "A".into(),
                signed_in: "B".into(),
            },
            AppError::Sync(SyncServiceError::NotConfigured),
            AppError::Export(ExportError::File(std::io::Error::other("disk full"))),
        ]
    }

    /// The string literals of the `AppErrorKind` union in `src/errors.ts`.
    fn frontend_kinds() -> BTreeSet<&'static str> {
        let (_, union) = ERRORS_TS
            .split_once("export type AppErrorKind =")
            .expect("src/errors.ts declares AppErrorKind");
        let (union, _) = union.split_once(';').expect("AppErrorKind ends with ;");
        union
            .split('|')
            .map(|member| member.trim().trim_matches('\''))
            .filter(|kind| !kind.is_empty())
            .collect()
    }
}
