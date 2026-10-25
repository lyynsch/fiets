use btleplug::api::{BDAddr, Peripheral as _};
use tauri::State;
use velo_ftms::{connectivity::ConnectionError, uuids::FITNESS_MACHINE_SERVICE_UUID};

use crate::{
    app::{
        channels::{AppErrorChannel, BluetoothStatusChannel, DeviceInfoChannel, RideDataChannel},
        error::{AppError, AppResult},
        session::{connect_trainer, get_or_create_provider, get_usable_context},
        state::Slot,
    },
    bluetooth::{
        device_context::DeviceContext,
        dto::{BluetoothDevice, BluetoothStatus},
        fms_provider::FmsProvider,
    },
    ride::{trainer::Trainer, workout::WorkoutState},
};

const LOGGER_TARGET: &str = "DeviceCommands";

/**
 * Whether Bluetooth can be used. BLUETOOTH_STATUS sends each change.
 */
#[tauri::command(async)]
pub async fn get_bluetooth_status(
    status: State<'_, BluetoothStatusChannel>,
) -> AppResult<BluetoothStatus> {
    Ok(*status.sender.borrow())
}

/**
 * List all fitness machine devices
 */
#[tauri::command(async)]
pub async fn get_fms_devices(
    device_context: State<'_, Slot<DeviceContext>>,
    bluetooth_status: State<'_, BluetoothStatusChannel>,
    trainer: State<'_, Slot<Trainer>>,
) -> AppResult<Vec<BluetoothDevice>> {
    log::info!(target: &LOGGER_TARGET, "Start getting FMS devices");
    let device_context = get_usable_context(&device_context, &bluetooth_status).await?;
    let trainer = trainer.get().await;

    let devices = device_context
        .find_devices_with_service(&FITNESS_MACHINE_SERVICE_UUID)
        .await?;

    let mut result: Vec<BluetoothDevice> = vec![];
    for device in devices {
        if let Ok(res) = device.properties().await {
            match res {
                Some(props) => {
                    let is_connected = is_connected(trainer.as_ref(), &props.address).await;
                    result.push(BluetoothDevice::from(props, is_connected, device.address()))
                }
                None => result.push(BluetoothDevice::unknown()),
            }
        }
    }
    log::info!(target: &LOGGER_TARGET, "Found {:?} devices", result.len());
    Ok(result)
}

/**
 * Start device event listener
 */
#[tauri::command(async)]
pub async fn start_fms_device_listener(
    device_info: State<'_, DeviceInfoChannel>,
    fms_provider: State<'_, Slot<FmsProvider>>,
    device_context: State<'_, Slot<DeviceContext>>,
    bluetooth_status: State<'_, BluetoothStatusChannel>,
) -> AppResult<()> {
    log::info!(target: &LOGGER_TARGET, "Start FMS listener");
    let fms_provider =
        get_or_create_provider(&fms_provider, &device_context, &bluetooth_status).await?;
    fms_provider
        .start_fms_discovery(device_info.sender.clone())
        .await?;

    log::debug!(target: &LOGGER_TARGET, "FMS discovery started");
    Ok(())
}

/**
 * Stop device event listener
 */
#[tauri::command(async)]
pub async fn stop_fms_device_listener(fms_provider: State<'_, Slot<FmsProvider>>) -> AppResult<()> {
    log::info!(target: &LOGGER_TARGET, "Stop FMS listener");
    if let Some(fms_provider) = fms_provider.get().await {
        fms_provider.stop_fms_discovery().await;
    }
    Ok(())
}

/**
 * Get the currently connected fitness machine service peripheral
 */
#[tauri::command(async)]
pub async fn get_connected_fms_device(
    trainer: State<'_, Slot<Trainer>>,
) -> AppResult<BluetoothDevice> {
    let trainer = trainer.get().await.ok_or(AppError::NoTrainer)?;
    let device = trainer
        .fms
        .get_connected_device()
        .await
        .ok_or(AppError::NotConnected)?;

    let properties = device
        .properties()
        .await
        .map_err(|e| ConnectionError::Unknown(e.to_string()))?;

    match properties {
        Some(props) => Ok(BluetoothDevice::from(props, true, device.address())),
        None => Ok(BluetoothDevice::unknown()),
    }
}

/**
 * Connect to a device by its name and set it up as the trainer, replacing the old one
 */
#[tauri::command(async)]
pub async fn connect_to_device(
    name: String,
    device_context: State<'_, Slot<DeviceContext>>,
    bluetooth_status: State<'_, BluetoothStatusChannel>,
    trainer: State<'_, Slot<Trainer>>,
    workout_state: State<'_, WorkoutState>,
    ride_data: State<'_, RideDataChannel>,
    app_errors: State<'_, AppErrorChannel>,
) -> AppResult<()> {
    let device_context = get_usable_context(&device_context, &bluetooth_status).await?;
    connect_trainer(
        &name,
        &device_context,
        &trainer,
        &workout_state,
        &ride_data,
        &app_errors,
    )
    .await
}

async fn is_connected(trainer: Option<&Trainer>, address: &BDAddr) -> bool {
    let Some(trainer) = trainer else {
        return false;
    };

    match trainer.fms.get_connected_device().await {
        Some(device) => device.address() == *address,
        None => false,
    }
}
