use btleplug::platform::PeripheralId;
use tauri::{AppHandle, Emitter as _, Manager as _};

use crate::{
    bluetooth::{device_list::DeviceList, dto::BluetoothDevice},
    ride::trainer::Trainer,
};

use super::{
    channels::Receivers,
    events::{APP_ERROR, BLUETOOTH_STATUS, DEVICE_INFO, RIDE_DATA, WORKOUT_FINISHED},
    state::Slot,
};

/**
 * Starts one task per channel that emits what it receives to the frontend. They run until
 * the app exits. Called from `setup`, which has no runtime context, hence
 * `tauri::async_runtime::spawn`.
 */
pub fn spawn_emitters(handle: &AppHandle, receivers: Receivers) {
    let Receivers {
        mut ride_data,
        mut device_info,
        mut app_errors,
        mut workout_finished,
        mut bluetooth_status,
    } = receivers;

    let app_error_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(app_error) = app_errors.recv().await {
            if let Err(e) = app_error_handle.emit(APP_ERROR, &app_error) {
                log::error!("Failed to emit app error '{app_error}': {e}");
            }
        }
    });

    let workout_finished_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        while workout_finished.recv().await.is_some() {
            if let Err(e) = workout_finished_handle.emit(WORKOUT_FINISHED, ()) {
                log::error!("Failed to emit workout finished: {e}");
            }
        }
    });

    // A watch only keeps the latest status, so a quick off and on can reach the frontend as
    // just "on". That is all it needs to show.
    let bluetooth_status_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        while bluetooth_status.changed().await.is_ok() {
            let status = *bluetooth_status.borrow_and_update();
            if let Err(e) = bluetooth_status_handle.emit(BLUETOOTH_STATUS, status) {
                log::error!("Failed to emit the Bluetooth status: {e}");
            }
        }
    });

    let ride_data_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(ride_data) = ride_data.recv().await {
            if let Err(e) = ride_data_handle.emit(RIDE_DATA, ride_data) {
                log::error!("Failed to emit ride data: {e}");
            }
        }
    });

    // Keeps the list of discovered devices and emits it when it changes.
    let device_info_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let mut devices = DeviceList::new();
        while let Some(info) = device_info.recv().await {
            let trainer = device_info_handle.state::<Slot<Trainer>>().get().await;
            let is_connected = is_trainer_device(trainer.as_ref(), &info.id);
            let device = BluetoothDevice::new(info.name, is_connected, info.address);
            if !devices.update(info.id, device) {
                continue;
            }

            if let Err(e) = device_info_handle.emit(DEVICE_INFO, devices.devices()) {
                log::error!("Failed to emit device info: {e}");
            }
        }
    });
}

/**
 * Whether the peripheral is the one the trainer is connected to. Runs for every advertisement,
 * so it uses the FMS's cached link state instead of asking the peripheral.
 */
fn is_trainer_device(trainer: Option<&Trainer>, id: &PeripheralId) -> bool {
    let Some(trainer) = trainer else {
        return false;
    };

    trainer.fms.peripheral_id() == *id && trainer.fms.is_link_up()
}
