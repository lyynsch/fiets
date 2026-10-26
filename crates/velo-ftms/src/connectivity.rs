use std::time::Duration;

use serde::Serialize;
use thiserror::Error;

/**
 * Bounds a connect. Connecting to a trainer that is switched off can hang (CoreBluetooth never
 * times out), and `FitnessMachineService::connect` blocks every other connect and disconnect
 * while it runs.
 */
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/** Bounds discovering a peripheral's services. */
pub(crate) const DISCOVER_TIMEOUT: Duration = Duration::from_secs(10);
/** Bounds subscribe, read, write, disconnect and getting the notification stream. */
pub(crate) const GATT_TIMEOUT: Duration = Duration::from_secs(5);
/** `is_connected` counts as false after this. */
pub(crate) const IS_CONNECTED_TIMEOUT: Duration = Duration::from_secs(2);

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
 * Failures of a peripheral's link: connecting, disconnecting, and the notification session.
 * The adapter's own failures (no adapter, scanning, finding a device) are the app's.
 */
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Error)]
pub enum ConnectionError {
    #[error("Bluetooth error: {0}")]
    Unknown(String),
    #[error("The device did not respond in time.")]
    Timeout,
    #[error("Could not read the device's services: {0}")]
    ServiceDiscoveryFailed(String),
    #[error("The trainer was shut down.")]
    Closed,
}
