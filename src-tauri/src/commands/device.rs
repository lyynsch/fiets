use tauri::State;

use crate::{
    app::{
        channels::{
            AppErrorChannel, BluetoothStatusChannel, DeviceInfoChannel, HeartRateChannel,
            RideDataChannel,
        },
        error::{AppError, AppResult},
        session::{
            connect_heart_rate_monitor, connect_trainer, connected_devices, get_or_create_provider,
            get_usable_context, replace_heart_rate_monitor, replace_trainer,
        },
        state::Slot,
    },
    bluetooth::{
        device_context::{device_info, DeviceContext},
        dto::{BluetoothDevice, BluetoothStatus, DeviceKind},
        fms_provider::{find_fms_devices, DiscoveredDevice, FmsProvider},
    },
    ride::{heart_rate_monitor::HeartRateMonitor, trainer::Trainer, workout::WorkoutState},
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
 * Scans briefly and lists the indoor bikes and heart rate monitors found, like discovery does
 */
#[tauri::command(async)]
pub async fn get_fms_devices(
    device_context: State<'_, Slot<DeviceContext>>,
    bluetooth_status: State<'_, BluetoothStatusChannel>,
    trainer: State<'_, Slot<Trainer>>,
    heart_rate_monitor: State<'_, Slot<HeartRateMonitor>>,
) -> AppResult<Vec<BluetoothDevice>> {
    log::info!(target: &LOGGER_TARGET, "Start getting FMS devices");
    let device_context = get_usable_context(&device_context, &bluetooth_status).await?;
    let devices = find_fms_devices(&device_context).await?;

    // After the scan, which takes a while, so the devices are the current ones.
    let connected = connected_devices(&trainer, &heart_rate_monitor).await;
    let devices: Vec<BluetoothDevice> = devices
        .iter()
        .map(|device| {
            let is_connected = connected.is_connected(device.kind, &device.info.id);
            BluetoothDevice::from_discovered(device, is_connected)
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

    let trainer = DiscoveredDevice {
        kind: DeviceKind::Trainer,
        info: device_info(&peripheral).await?,
    };
    Ok(BluetoothDevice::from_discovered(&trainer, true))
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

/**
 * Connect to a device by its id (`BluetoothDevice::id`) and use it as the heart rate monitor,
 * replacing the old one. It stays connected, reconnecting whenever the link drops, until
 * `disconnect_from_heart_rate_monitor`, another monitor or the app's exit. Its measurements
 * come as HEART_RATE.
 */
#[tauri::command(async)]
pub async fn connect_to_heart_rate_monitor(
    device_id: String,
    device_context: State<'_, Slot<DeviceContext>>,
    bluetooth_status: State<'_, BluetoothStatusChannel>,
    heart_rate_monitor: State<'_, Slot<HeartRateMonitor>>,
    heart_rate: State<'_, HeartRateChannel>,
) -> AppResult<()> {
    let device_context = get_usable_context(&device_context, &bluetooth_status).await?;
    connect_heart_rate_monitor(
        &device_id,
        &device_context,
        &heart_rate_monitor,
        &heart_rate,
    )
    .await
}

/**
 * Disconnects the heart rate monitor. Does nothing without one.
 */
#[tauri::command(async)]
pub async fn disconnect_from_heart_rate_monitor(
    heart_rate_monitor: State<'_, Slot<HeartRateMonitor>>,
) -> AppResult<()> {
    log::info!(target: &LOGGER_TARGET, "Disconnecting the heart rate monitor");
    replace_heart_rate_monitor(&heart_rate_monitor, None).await;
    Ok(())
}
