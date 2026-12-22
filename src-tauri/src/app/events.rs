/** The trainer sent an Indoor Bike Data record, about once a second. Payload: `RideData`. */
pub const RIDE_DATA: &str = "indoor_bike_data";
/** The heart rate monitor sent a measurement, about once a second. Payload: `HeartRateData`. */
pub const HEART_RATE: &str = "heart_rate";
/**
 * The discovered trainers and heart rate monitors changed, or the trainer or the heart rate
 * monitor in use was replaced or its link went up or down (`get_devices_in_use` has the new
 * state). Payload: `BluetoothDevice[]`, the discovered ones.
 */
pub const DEVICES_UPDATED: &str = "devices_updated";
/**
 * The workout's progress changed: about once a second while it runs, and when it pauses,
 * resumes or ends (finished or stopped). Payload: `WorkoutProgress`.
 */
pub const WORKOUT_STATUS: &str = "workout_status";
/** Errors from background tasks (no command to return them to). Payload: `AppError`. */
pub const APP_ERROR: &str = "app_error";
/**
 * The running workout's recording got an event (a measurement or a runner event), right as
 * it happened. Payload: `RecordingUpdate`. A gap in `seq` means updates were dropped: fetch
 * `get_live_recording` again.
 */
pub const RECORDING_UPDATE: &str = "recording_update";
/** Bluetooth was switched on or off, or became unusable. Payload: `BluetoothStatus`. */
pub const BLUETOOTH_STATUS: &str = "bluetooth_status";
/**
 * The reconnect at startup of the last run's devices started, connected, gave up or was
 * stopped. Payload: `ReconnectStatus`.
 */
pub const RECONNECT_STATUS: &str = "reconnect_status";
/**
 * The intervals.icu connection changed: connected or not, syncing, an error, or a sync that
 * changed the plans or the rides' uploads (a new `revision`). Payload: `IntervalsStatus`.
 */
pub const INTERVALS_STATUS: &str = "intervals_status";
/**
 * Syncing with the rider's other devices changed: on or off, syncing, an error, or a round that
 * wrote another device's changes here (a new `revision`). Payload: `SyncStatus`.
 */
pub const SYNC_STATUS: &str = "sync_status";

/**
 * The rider closed the window (or quit) while riding: the app stays open until the frontend
 * asks and calls `quit_app`. The frontend calls `quit_request_shown` when it shows the
 * question; without that, the next quit goes through. No payload.
 */
pub const QUIT_REQUESTED: &str = "quit_requested";

/** Every event, for what forwards them all (the e2e server, `e2e.rs`) */
#[cfg(feature = "e2e")]
pub const ALL: [&str; 11] = [
    RIDE_DATA,
    HEART_RATE,
    DEVICES_UPDATED,
    WORKOUT_STATUS,
    APP_ERROR,
    RECORDING_UPDATE,
    BLUETOOTH_STATUS,
    RECONNECT_STATUS,
    INTERVALS_STATUS,
    SYNC_STATUS,
    QUIT_REQUESTED,
];
