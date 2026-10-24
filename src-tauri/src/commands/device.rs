use btleplug::api::{BDAddr, Peripheral as _};
use tauri::{AppHandle, Manager, State};

use crate::{
    app::{
        channels::DeviceInfoChannel,
        error::{AppError, AppResult},
        session::{
            get_or_create_context, get_or_create_provider, replace_trainer, ConnectedFmsDevice,
        },
        state::Slot,
    },
    bluetooth::{
        connectivity::ConnectionError,
        device_context::DeviceContext,
        dto::BluetoothDevice,
        fms::{fms_provider::FmsProvider, uuids::FITNESS_MACHINE_SERVICE_UUID},
    },
    ride::trainer::Trainer,
};

use super::workout::WorkoutAppState;

const LOGGER_TARGET: &str = "DeviceCommands";

/**
 * List all fitness machine devices
 */
#[tauri::command(async)]
pub async fn get_fms_devices(handle: AppHandle) -> AppResult<Vec<BluetoothDevice>> {
    log::info!(target: &LOGGER_TARGET, "Start getting FMS devices");
    let device_context = get_or_create_context(&handle.state::<Slot<DeviceContext>>()).await?;
    let trainer = handle.state::<Slot<Trainer>>().get().await;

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
) -> AppResult<()> {
    log::info!(target: &LOGGER_TARGET, "Start FMS listener");
    let fms_provider = get_or_create_provider(&fms_provider, &device_context).await?;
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
 * Try connecting to a device by its name
 */
#[tauri::command(async)]
pub async fn connect_to_device(
    name: String,
    device_context: State<'_, Slot<DeviceContext>>,
    connected_device: State<'_, Slot<ConnectedFmsDevice>>,
    trainer: State<'_, Slot<Trainer>>,
    workout_state: State<'_, WorkoutAppState>,
) -> AppResult<()> {
    let device_context = get_or_create_context(&device_context).await?;

    // A trainer set up for a previously connected device is stale now. Shut down before
    // connecting: it may be the same peripheral.
    replace_trainer(&trainer, &workout_state, None).await;

    let peripheral = device_context.try_connect_to_device_by_name(&name).await?;
    log::info!(target: &LOGGER_TARGET, "Connected to {name}.");

    connected_device
        .set(ConnectedFmsDevice { peripheral })
        .await;
    Ok(())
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
