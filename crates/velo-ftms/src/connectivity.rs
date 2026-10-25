use std::time::Duration;

use serde::Serialize;
use thiserror::Error;

/**
 * Bounds a connect. Connecting to a trainer that is switched off can hang (CoreBluetooth never
 * times out), and `FitnessMachineService::connect` blocks every other connect and disconnect
 * while it runs.
 */
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/**
 * Failure reasons when subscribing to a peripheral's characteristic
 * failed.
 */
#[derive(Debug, Clone, Serialize, Error)]
pub enum SubscriptionError {
    #[error("Subscribing to the characteristic failed: {0}")]
    Unknown(String),
    #[error("The characteristic does not support notifications.")]
    NotifyPropMissing,
    #[error("Subscribing to this characteristic is not supported.")]
    UnsupportedCharacteristic,
    #[error("The device does not have this characteristic.")]
    CharacteristicNotFound,
    #[error("Subscribing to the characteristic timed out.")]
    Timeout,
    #[error(transparent)]
    Connection(#[from] ConnectionError),
}

/**
 * Failure reasons when reading a peripheral's characteristic failed.
 */
#[derive(Debug, Clone, Serialize, Error)]
pub enum ReadError {
    #[error("Reading the characteristic failed: {0}")]
    Unknown(String),
    #[error("The device does not have this characteristic.")]
    CharacteristicNotFound,
    #[error("The device sent an invalid characteristic value: {0:02X?}")]
    Malformed(Vec<u8>),
    #[error("Reading the characteristic timed out.")]
    Timeout,
}

/**
 * Failure reasons when something related to a peripheral's connection
 * failed.
 */
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Error)]
pub enum ConnectionError {
    #[error("Bluetooth error: {0}")]
    Unknown(String),
    #[error("Could not start the Bluetooth manager: {0}")]
    ManagerUnavailable(String),
    #[error("No Bluetooth adapter found.")]
    NoAdapter,
    #[error("Velo is not allowed to use Bluetooth. Allow it in the system settings.")]
    PermissionDenied,
    #[error("Could not start scanning for devices.")]
    StartScanFailed,
    #[error("Could not stop scanning for devices.")]
    StopScanFailed,
    #[error("Could not list Bluetooth devices.")]
    GettingPeripheralsFailed,
    #[error("Device not found.")]
    DeviceNotFound,
    #[error("Could not connect to the device.")]
    DeviceConnectionFailed,
    #[error("The device did not respond in time.")]
    Timeout,
    #[error("The trainer was shut down.")]
    Closed,
}
