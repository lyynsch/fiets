use std::sync::Arc;

use tauri::{App, Manager};
use tokio::sync::mpsc::{channel, Receiver, Sender};
use tokio::sync::watch;

use crate::{
    bluetooth::{device_context::DeviceInfo, dto::BluetoothStatus},
    ride::{ride_data::RideData, target::ErrorSink},
};

use super::error::AppError;

pub struct RideDataChannel {
    pub sender: Sender<RideData>,
}

pub struct DeviceInfoChannel {
    pub sender: Sender<DeviceInfo>,
}

/**
 * Errors from background tasks, emitted to the frontend as APP_ERROR
 */
pub struct AppErrorChannel {
    pub sender: Sender<AppError>,
}

/**
 * Sent when a workout ran all its blocks, emitted to the frontend as WORKOUT_FINISHED
 */
pub struct WorkoutFinishedChannel {
    pub sender: Sender<()>,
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
    pub device_info: Receiver<DeviceInfo>,
    pub app_errors: Receiver<AppError>,
    pub workout_finished: Receiver<()>,
    pub bluetooth_status: watch::Receiver<BluetoothStatus>,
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
}

/**
 * Creates the channels, manages their sending ends as app state and returns the receiving
 * ends for the emitters.
 */
pub fn manage_channels(app: &App) -> Receivers {
    let (ride_data_sender, ride_data) = channel::<RideData>(32);
    let (device_info_sender, device_info) = channel::<DeviceInfo>(32);
    let (app_error_sender, app_errors) = channel::<AppError>(32);
    let (workout_finished_sender, workout_finished) = channel::<()>(4);
    let (bluetooth_status_sender, bluetooth_status) = watch::channel(BluetoothStatus::Unknown);

    app.manage(RideDataChannel {
        sender: ride_data_sender,
    });
    app.manage(DeviceInfoChannel {
        sender: device_info_sender,
    });
    app.manage(AppErrorChannel {
        sender: app_error_sender,
    });
    app.manage(WorkoutFinishedChannel {
        sender: workout_finished_sender,
    });
    app.manage(BluetoothStatusChannel {
        sender: bluetooth_status_sender,
    });

    Receivers {
        ride_data,
        device_info,
        app_errors,
        workout_finished,
        bluetooth_status,
    }
}
