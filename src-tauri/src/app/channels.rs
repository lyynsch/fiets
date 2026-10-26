use std::sync::Arc;

use tauri::{App, Manager};
use tokio::sync::mpsc::{channel, Receiver, Sender};
use tokio::sync::{broadcast, watch};
use velo_store::error::ErrorSink as StoreErrorSink;
use velo_workout::{record::Measurement, recorder::LiveUpdate};

use crate::{
    bluetooth::{discovery::DiscoveredDevice, dto::BluetoothStatus},
    ride::{
        ride_data::{HeartRateData, RideData},
        target::ErrorSink,
    },
};

use super::error::AppError;

pub struct RideDataChannel {
    pub sender: Sender<RideData>,
}

/**
 * The heart rate monitor's measurements, emitted to the frontend as HEART_RATE
 */
pub struct HeartRateChannel {
    pub sender: Sender<HeartRateData>,
}

/**
 * The trainer's and the heart rate monitor's measurements, for the workout recorder. The ride
 * data and heart rate emitters send each one here too; a recorder subscribes when its workout
 * starts. Nobody listening is fine.
 */
pub struct MeasurementChannel {
    pub sender: broadcast::Sender<Measurement>,
}

/**
 * Each recorder's live updates, emitted to the frontend as RECORDING_UPDATE. A recorder never
 * waits for it: a full channel drops the update.
 */
pub struct RecordingChannel {
    pub sender: Sender<LiveUpdate>,
}

pub struct DiscoveredDeviceChannel {
    pub sender: Sender<DiscoveredDevice>,
}

/**
 * Errors from background tasks, emitted to the frontend as APP_ERROR
 */
pub struct AppErrorChannel {
    pub sender: Sender<AppError>,
}

/**
 * Whether Bluetooth can be used. Holds the latest status for `get_bluetooth_status`, and each
 * change is emitted to the frontend as BLUETOOTH_STATUS. `DeviceContext` sends the adapter's
 * state, `session::get_or_create_context` why there is no adapter.
 */
pub struct BluetoothStatusChannel {
    pub sender: watch::Sender<BluetoothStatus>,
}

/**
 * The receiving ends, one per emitter task (`spawn_emitters`).
 */
pub struct Receivers {
    pub ride_data: Receiver<RideData>,
    pub heart_rate: Receiver<HeartRateData>,
    pub discovered: Receiver<DiscoveredDevice>,
    pub app_errors: Receiver<AppError>,
    pub bluetooth_status: watch::Receiver<BluetoothStatus>,
    pub recording_updates: Receiver<LiveUpdate>,
}

impl AppErrorChannel {
    /**
     * Reports a trainer's background errors (the target writer's) as APP_ERROR.
     */
    pub fn trainer_errors(&self) -> ErrorSink {
        let sender = self.sender.clone();
        Arc::new(move |e| {
            if let Err(e) = sender.try_send(AppError::from(e)) {
                log::warn!("Could not report a trainer error: {e}");
            }
        })
    }

    /**
     * Reports what the database tells no caller (a damaged file it set aside) as APP_ERROR.
     */
    pub fn store_errors(&self) -> StoreErrorSink {
        let sender = self.sender.clone();
        Arc::new(move |e| {
            if let Err(e) = sender.try_send(AppError::from(e)) {
                log::warn!("Could not report a database error: {e}");
            }
        })
    }
}

/**
 * Creates the channels, manages their sending ends as app state and returns the receiving
 * ends for the emitters.
 */
pub fn manage_channels(app: &App) -> Receivers {
    let (ride_data_sender, ride_data) = channel::<RideData>(32);
    let (heart_rate_sender, heart_rate) = channel::<HeartRateData>(32);
    let (discovered_sender, discovered) = channel::<DiscoveredDevice>(32);
    let (app_error_sender, app_errors) = channel::<AppError>(32);
    let (bluetooth_status_sender, bluetooth_status) = watch::channel(BluetoothStatus::Unknown);
    // About two measurements a second: room for half a minute behind.
    let (measurement_sender, _) = broadcast::channel::<Measurement>(64);
    let (recording_sender, recording_updates) = channel::<LiveUpdate>(64);

    app.manage(RideDataChannel {
        sender: ride_data_sender,
    });
    app.manage(HeartRateChannel {
        sender: heart_rate_sender,
    });
    app.manage(MeasurementChannel {
        sender: measurement_sender,
    });
    app.manage(RecordingChannel {
        sender: recording_sender,
    });
    app.manage(DiscoveredDeviceChannel {
        sender: discovered_sender,
    });
    app.manage(AppErrorChannel {
        sender: app_error_sender,
    });
    app.manage(BluetoothStatusChannel {
        sender: bluetooth_status_sender,
    });

    Receivers {
        ride_data,
        heart_rate,
        discovered,
        app_errors,
        bluetooth_status,
        recording_updates,
    }
}
