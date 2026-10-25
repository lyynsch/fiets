pub const RIDE_DATA: &str = "indoor_bike_data";
pub const DEVICE_INFO: &str = "fms_devices_updated";
/** A workout ran all its blocks (not sent when it is stopped). No payload. */
pub const WORKOUT_FINISHED: &str = "workout_finished";
/** Errors from background tasks (no command to return them to). Payload: `AppError`. */
pub const APP_ERROR: &str = "app_error";
/** Bluetooth was switched on or off, or became unusable. Payload: `BluetoothStatus`. */
pub const BLUETOOTH_STATUS: &str = "bluetooth_status";
