use std::sync::Arc;

use fiets_store::error::ErrorSink as StoreErrorSink;
use fiets_workout::{record::Measurement, recorder::LiveUpdate};
use tauri::{App, Manager, Runtime};
use tokio::sync::mpsc::{channel, Receiver, Sender};
use tokio::sync::{broadcast, watch};

use crate::{
    bluetooth::{adapter_state::BluetoothStatus, discovery::DiscoveryEvent},
    ipc::device::BluetoothDevice,
    ride::{measurement::Measurements, target::ErrorSink},
};

use super::{
    error::AppError,
    pending_errors::PendingAppErrors,
    reconnects::{ReconnectStatus, Reconnects},
};

/**
 * The trainer's and the heart rate monitor's measurements, which they publish themselves. The
 * emitter subscribes once (RIDE_DATA, HEART_RATE), each workout's recorder when it starts.
 * Nobody listening is fine.
 */
pub struct MeasurementChannel {
    pub sender: Measurements,
}

/**
 * Each recorder's live updates, emitted to the frontend as RECORDING_UPDATE. A recorder never
 * waits for it: a full channel drops the update.
 */
pub struct RecordingChannel {
    pub sender: Sender<LiveUpdate>,
}

/**
 * What discovery reports, which the device list's emitter follows (DEVICES_UPDATED).
 */
pub struct DiscoveredDeviceChannel {
    pub sender: Sender<DiscoveryEvent>,
}

/**
 * Errors from background tasks, emitted to the frontend as APP_ERROR once it listens (see
 * `PendingAppErrors`)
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
 * The device list as the emitter last sent it as DEVICES_UPDATED, for `get_discovered_devices`:
 * the list is sent only when it changes, so a page loaded again (a reload) reads it here.
 */
pub struct DeviceListChannel {
    pub sender: watch::Sender<Vec<BluetoothDevice>>,
}

/**
 * The receiving ends, one per emitter task (`spawn_emitters`).
 */
pub struct Receivers {
    pub measurements: broadcast::Receiver<Measurement>,
    pub discovered: Receiver<DiscoveryEvent>,
    pub app_errors: Receiver<AppError>,
    pub bluetooth_status: watch::Receiver<BluetoothStatus>,
    pub reconnect_status: watch::Receiver<ReconnectStatus>,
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
pub fn manage_channels<R: Runtime>(app: &App<R>) -> Receivers {
    let (discovered_sender, discovered) = channel::<DiscoveryEvent>(32);
    let (app_error_sender, app_errors) = channel::<AppError>(32);
    let (bluetooth_status_sender, bluetooth_status) = watch::channel(BluetoothStatus::Unknown);
    // About two measurements a second: room for half a minute behind.
    let (measurement_sender, measurements) = broadcast::channel::<Measurement>(64);
    let (recording_sender, recording_updates) = channel::<LiveUpdate>(64);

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
    app.manage(PendingAppErrors::new());
    app.manage(BluetoothStatusChannel {
        sender: bluetooth_status_sender,
    });
    app.manage(DeviceListChannel {
        sender: watch::Sender::new(Vec::new()),
    });
    let reconnects = Reconnects::default();
    let reconnect_status = reconnects.subscribe();
    app.manage(reconnects);

    Receivers {
        measurements,
        discovered,
        app_errors,
        bluetooth_status,
        reconnect_status,
        recording_updates,
    }
}
