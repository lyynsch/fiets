use tauri::State;

use crate::{
    app::{
        channels::{AppErrorChannel, BluetoothStatusChannel, DeviceInfoChannel, RideDataChannel},
        error::{AppError, AppResult},
        session::{connect_trainer, get_or_create_provider, get_usable_context, replace_trainer},
        state::Slot,
    },
    bluetooth::{
        device_context::{device_info, DeviceContext},
        dto::{BluetoothDevice, BluetoothStatus},
        fms_provider::{find_fms_devices, FmsProvider},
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
 * Scans briefly and lists the indoor bikes found, like discovery does
 */
#[tauri::command(async)]
pub async fn get_fms_devices(
    device_context: State<'_, Slot<DeviceContext>>,
    bluetooth_status: State<'_, BluetoothStatusChannel>,
    trainer: State<'_, Slot<Trainer>>,
) -> AppResult<Vec<BluetoothDevice>> {
    log::info!(target: &LOGGER_TARGET, "Start getting FMS devices");
    let device_context = get_usable_context(&device_context, &bluetooth_status).await?;
    let devices = find_fms_devices(&device_context).await?;

    // After the scan, which takes a while, so the trainer is the current one.
    let trainer = trainer.get().await;
    let devices: Vec<BluetoothDevice> = devices
        .into_iter()
        .map(|info| {
            let is_connected = trainer
                .as_ref()
                .is_some_and(|trainer| trainer.is_connected_to(&info.id));
            BluetoothDevice::new(&info.id, info.name, is_connected, info.address)
        })
        .collect();
    log::info!(target: &LOGGER_TARGET, "Found {} devices", devices.len());
    Ok(devices)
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
    let peripheral = trainer
        .connected_peripheral()
        .await
        .ok_or(AppError::NotConnected)?;

    let info = device_info(&peripheral).await?;
    Ok(BluetoothDevice::new(
        &info.id,
        info.name,
        true,
        info.address,
    ))
}

/**
 * Connect to a device by its id (`BluetoothDevice::id`) and set it up as the trainer, replacing
 * the old one
 */
#[tauri::command(async)]
pub async fn connect_to_device(
    device_id: String,
    device_context: State<'_, Slot<DeviceContext>>,
    bluetooth_status: State<'_, BluetoothStatusChannel>,
    trainer: State<'_, Slot<Trainer>>,
    workout_state: State<'_, WorkoutState>,
    ride_data: State<'_, RideDataChannel>,
    app_errors: State<'_, AppErrorChannel>,
) -> AppResult<()> {
    let device_context = get_usable_context(&device_context, &bluetooth_status).await?;
    connect_trainer(
        &device_id,
        &device_context,
        &trainer,
        &workout_state,
        &ride_data,
        &app_errors,
    )
    .await
}

/**
 * Stops the workout, takes the trainer out of ERG, gives up control and disconnects it. Does
 * nothing without a trainer.
 */
#[tauri::command(async)]
pub async fn disconnect_from_device(
    trainer: State<'_, Slot<Trainer>>,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<()> {
    log::info!(target: &LOGGER_TARGET, "Disconnecting the trainer");
    replace_trainer(&trainer, &workout_state, None).await;
    Ok(())
}
