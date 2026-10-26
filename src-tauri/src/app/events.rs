pub const RIDE_DATA: &str = "indoor_bike_data";
pub const DEVICE_INFO: &str = "fms_devices_updated";
/**
 * The workout's progress changed: about once a second while it runs, and when it pauses,
 * resumes or ends (finished or stopped). Payload: `WorkoutProgress`.
 */
pub const WORKOUT_STATUS: &str = "workout_status";
/** Errors from background tasks (no command to return them to). Payload: `AppError`. */
pub const APP_ERROR: &str = "app_error";
/** Bluetooth was switched on or off, or became unusable. Payload: `BluetoothStatus`. */
pub const BLUETOOTH_STATUS: &str = "bluetooth_status";
