use btleplug::api::{BDAddr, Peripheral as _};
use btleplug::platform::Peripheral;
use tauri::{AppHandle, Manager, State};

use crate::{
    error::{AppError, AppResult},
    ride::trainer::Trainer,
    state::Slot,
    workout::commands::{stop_running_workout, WorkoutAppState},
    AppErrorChannel, DeviceInfoChannel, RideDataChannel,
};

use super::{
    connectivity::ConnectionError,
    device_context::{get_or_create_context, DeviceContext},
    dto::BluetoothDevice,
    fms::{
        fitness_machine_service::find_fms_in_peripheral,
        fms_provider::{get_or_create_provider, FmsProvider},
        uuids::FITNESS_MACHINE_SERVICE_UUID,
    },
};

const LOGGER_TARGET: &str = "BluetoothCommands";

/**
 * The peripheral picked with `connect_to_device`
 */
#[derive(Clone)]
pub struct ConnectedFmsDevice {
    peripheral: Peripheral,
}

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

/**
 * Set up the trainer services for the device connected with `connect_to_device`
 */
#[tauri::command(async)]
pub async fn create_fms_for_connected_device(
    ride_data: State<'_, RideDataChannel>,
    app_errors: State<'_, AppErrorChannel>,
    connected_device: State<'_, Slot<ConnectedFmsDevice>>,
    trainer: State<'_, Slot<Trainer>>,
    workout_state: State<'_, WorkoutAppState>,
) -> AppResult<()> {
    let Some(connected_device) = connected_device.get().await else {
        log::warn!(target: &LOGGER_TARGET, "Not connected to a device with a fitness machine service");
        return Err(AppError::NotConnected);
    };

    let Some(fms) = find_fms_in_peripheral(&connected_device.peripheral).await else {
        log::debug!(target: &LOGGER_TARGET, "The connected device has no fitness machine service");
        return Err(AppError::UnsupportedDevice);
    };

    // Stopped first, so the workout doesn't set targets while the new trainer requests control.
    // Its final Free target can still overlap the setup (KNOWN_ISSUES).
    stop_running_workout(&workout_state).await;
    let new_trainer = Trainer::setup(
        fms,
        ride_data.sender.clone(),
        app_errors.trainer_errors(),
    )
    .await?;
    replace_trainer(&trainer, &workout_state, Some(new_trainer)).await;
    log::debug!(target: &LOGGER_TARGET, "Trainer added to app state.");
    Ok(())
}

/**
 * Sets the new trainer (or none) and shuts the old one down: stops the workout that drives
 * it, its ride data stream, and disconnects unless the new trainer uses the same peripheral.
 */
pub async fn replace_trainer(
    slot: &Slot<Trainer>,
    workout_state: &WorkoutAppState,
    new_trainer: Option<Trainer>,
) {
    stop_running_workout(workout_state).await;

    let new_id = match &new_trainer {
        Some(trainer) => Some(trainer.fms.peripheral_id().await),
        None => None,
    };
    let Some(old_trainer) = slot.replace(new_trainer).await else {
        return;
    };

    let same_peripheral = new_id == Some(old_trainer.fms.peripheral_id().await);
    old_trainer.shutdown(!same_peripheral).await;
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
