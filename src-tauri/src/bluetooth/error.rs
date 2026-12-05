use thiserror::Error;

/**
 * Failures of the Bluetooth adapter: setting it up, scanning, and finding and connecting to a
 * device. Failures on a connected device's link are `fiets_ftms`'s `ConnectionError`.
 */
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BluetoothError {
    #[error("Could not start the Bluetooth manager: {0}")]
    ManagerUnavailable(String),
    #[error("No Bluetooth adapter found.")]
    NoAdapter,
    #[error("Fiets is not allowed to use Bluetooth. Allow it in the system settings.")]
    PermissionDenied,
    /** Only Android checks before scanning; elsewhere the status stops commands first. */
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    #[error("Bluetooth is turned off. Turn it on and try again.")]
    Off,
    #[error("Could not start scanning for devices.")]
    StartScanFailed,
    #[error("Could not stop scanning for devices.")]
    StopScanFailed,
    #[error("Could not list Bluetooth devices.")]
    GettingPeripheralsFailed,
    #[error("Device not found.")]
    DeviceNotFound,
    #[error("Could not connect to the device: {0}")]
    DeviceConnectionFailed(String),
    #[error("The device did not respond in time.")]
    ConnectTimeout,
    #[error("Bluetooth did not respond in time.")]
    Timeout,
    #[error("Bluetooth error: {0}")]
    Unknown(String),
}
