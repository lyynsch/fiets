use tauri::State;
use velo_store::last_devices::LastDevices;

use crate::{
    app::{
        channels::{
            AppErrorChannel, BluetoothStatusChannel, DiscoveredDeviceChannel, MeasurementChannel,
        },
        error::{AppError, AppResult},
        session::{
            connect_heart_rate_monitor, connect_trainer, connected_devices, forget_device,
            get_or_create_discovery, get_usable_context, remember_device,
            replace_heart_rate_monitor, replace_trainer,
        },
        state::Slot,
    },
    bluetooth::{
        device_context::{device_info, DeviceContext},
        discovery::{find_usable_devices, DeviceDiscovery, DeviceKind, DiscoveredDevice},
    },
    ipc::device::{BluetoothDevice, BluetoothStatusDto},
    ride::{heart_rate_monitor::HeartRateMonitor, trainer::Trainer, workout::WorkoutState},
};

const LOGGER_TARGET: &str = "DeviceCommands";

/**
 * Whether Bluetooth can be used. BLUETOOTH_STATUS sends each change.
 */
#[tauri::command(async)]
pub async fn get_bluetooth_status(
    status: State<'_, BluetoothStatusChannel>,
) -> AppResult<BluetoothStatusDto> {
    Ok(BluetoothStatusDto::from(*status.sender.borrow()))
}

/**
 * Scans briefly and lists the indoor bikes and heart rate monitors found, like discovery does
 */
#[tauri::command(async)]
pub async fn get_devices(
    device_context: State<'_, Slot<DeviceContext>>,
    bluetooth_status: State<'_, BluetoothStatusChannel>,
    trainer: State<'_, Slot<Trainer>>,
    heart_rate_monitor: State<'_, Slot<HeartRateMonitor>>,
) -> AppResult<Vec<BluetoothDevice>> {
    log::info!(target: &LOGGER_TARGET, "Start getting devices");
    let device_context = get_usable_context(&device_context, &bluetooth_status).await?;
    let devices = find_usable_devices(&device_context).await?;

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
 * Starts discovery: every trainer and heart rate monitor found comes as DEVICES_UPDATED, until
 * `stop_device_discovery`.
 */
#[tauri::command(async)]
pub async fn start_device_discovery(
    discovered: State<'_, DiscoveredDeviceChannel>,
    discovery: State<'_, Slot<DeviceDiscovery>>,
    device_context: State<'_, Slot<DeviceContext>>,
    bluetooth_status: State<'_, BluetoothStatusChannel>,
) -> AppResult<()> {
    log::info!(target: &LOGGER_TARGET, "Starting device discovery");
    let discovery = get_or_create_discovery(&discovery, &device_context, &bluetooth_status).await?;
    discovery.start(discovered.sender.clone()).await?;

    log::debug!(target: &LOGGER_TARGET, "Device discovery started");
    Ok(())
}

/**
 * Stops discovery. Does nothing while it isn't running.
 */
#[tauri::command(async)]
pub async fn stop_device_discovery(discovery: State<'_, Slot<DeviceDiscovery>>) -> AppResult<()> {
    log::info!(target: &LOGGER_TARGET, "Stopping device discovery");
    if let Some(discovery) = discovery.get().await {
        discovery.stop().await;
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
 * the old one. The next start connects it again.
 */
#[tauri::command(async)]
#[expect(
    clippy::too_many_arguments,
    reason = "Tauri passes each managed state as its own argument"
)]
pub async fn connect_to_device(
    device_id: String,
    device_context: State<'_, Slot<DeviceContext>>,
    bluetooth_status: State<'_, BluetoothStatusChannel>,
    trainer: State<'_, Slot<Trainer>>,
    heart_rate_monitor: State<'_, Slot<HeartRateMonitor>>,
    workout_state: State<'_, WorkoutState>,
    measurements: State<'_, MeasurementChannel>,
    app_errors: State<'_, AppErrorChannel>,
    last_devices: State<'_, LastDevices>,
) -> AppResult<()> {
    let device_context = get_usable_context(&device_context, &bluetooth_status).await?;
    connect_trainer(
        &device_id,
        &device_context,
        &trainer,
        &heart_rate_monitor,
        &workout_state,
        &measurements,
        &app_errors,
    )
    .await?;
    remember_device(&last_devices, DeviceKind::Trainer, &device_id).await;
    Ok(())
}

/**
 * Stops the workout, takes the trainer out of ERG, gives up control and disconnects it. Does
 * nothing without a trainer. The next start connects none.
 */
#[tauri::command(async)]
pub async fn disconnect_from_device(
    trainer: State<'_, Slot<Trainer>>,
    workout_state: State<'_, WorkoutState>,
    last_devices: State<'_, LastDevices>,
) -> AppResult<()> {
    log::info!(target: &LOGGER_TARGET, "Disconnecting the trainer");
    replace_trainer(&trainer, &workout_state, None).await;
    forget_device(&last_devices, DeviceKind::Trainer).await;
    Ok(())
}

/**
 * Connect to a device by its id (`BluetoothDevice::id`) and use it as the heart rate monitor,
 * replacing the old one. It stays connected, reconnecting whenever the link drops, until
 * `disconnect_from_heart_rate_monitor`, another monitor or the app's exit. Its measurements
 * come as HEART_RATE. The next start connects it again.
 */
#[tauri::command(async)]
pub async fn connect_to_heart_rate_monitor(
    device_id: String,
    device_context: State<'_, Slot<DeviceContext>>,
    bluetooth_status: State<'_, BluetoothStatusChannel>,
    heart_rate_monitor: State<'_, Slot<HeartRateMonitor>>,
    trainer: State<'_, Slot<Trainer>>,
    measurements: State<'_, MeasurementChannel>,
    last_devices: State<'_, LastDevices>,
) -> AppResult<()> {
    let device_context = get_usable_context(&device_context, &bluetooth_status).await?;
    connect_heart_rate_monitor(
        &device_id,
        &device_context,
        &heart_rate_monitor,
        &trainer,
        &measurements,
    )
    .await?;
    remember_device(&last_devices, DeviceKind::HeartRateMonitor, &device_id).await;
    Ok(())
}

/**
 * Disconnects the heart rate monitor. Does nothing without one. The next start connects none.
 */
#[tauri::command(async)]
pub async fn disconnect_from_heart_rate_monitor(
    heart_rate_monitor: State<'_, Slot<HeartRateMonitor>>,
    last_devices: State<'_, LastDevices>,
) -> AppResult<()> {
    log::info!(target: &LOGGER_TARGET, "Disconnecting the heart rate monitor");
    replace_heart_rate_monitor(&heart_rate_monitor, None).await;
    forget_device(&last_devices, DeviceKind::HeartRateMonitor).await;
    Ok(())
}
