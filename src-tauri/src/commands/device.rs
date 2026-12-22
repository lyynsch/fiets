use std::collections::HashMap;

use btleplug::api::Peripheral as ApiPeripheral;
use tauri::State;
use fiets_store::last_devices::LastDevices;

use crate::{
    app::{
        channels::{
            AppErrorChannel, BluetoothStatusChannel, DeviceListChannel, DiscoveredDeviceChannel,
            MeasurementChannel,
        },
        error::AppResult,
        reconnects::Reconnects,
        session::{
            connect_heart_rate_monitor, connect_trainer, connected_devices, forget_device,
            get_or_create_discovery, get_usable_context, remember_device,
            replace_heart_rate_monitor, replace_trainer,
        },
        state::Slot,
    },
    bluetooth::{
        device_context::{device_info, DeviceContext, DeviceInfo},
        discovery::{find_usable_devices, DeviceDiscovery, DeviceKind, DiscoveredDevice},
        peripheral::BlePeripheral,
    },
    ipc::device::{
        BluetoothDevice, BluetoothStatusDto, DeviceKindDto, DevicesInUse, ReconnectStatusDto,
    },
    ride::{
        connected_devices::ConnectedDevice, heart_rate_monitor::HeartRateMonitor, trainer::Trainer,
        workout::WorkoutState,
    },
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
 * The device list as DEVICES_UPDATED last sent it, which is sent only when it changes: what a
 * page that loads (or reloads) shows until the next change.
 */
#[tauri::command(async)]
pub async fn get_discovered_devices(
    device_list: State<'_, DeviceListChannel>,
) -> AppResult<Vec<BluetoothDevice>> {
    Ok(device_list.sender.borrow().clone())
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
 * The trainer and the heart rate monitor in use, also while discovery doesn't list them (a
 * connected device stops advertising) and while their link is down and they reconnect.
 * DEVICES_UPDATED is sent whenever one is replaced or its link goes up or down.
 */
#[tauri::command(async)]
pub async fn get_devices_in_use(
    trainer: State<'_, Slot<Trainer>>,
    heart_rate_monitor: State<'_, Slot<HeartRateMonitor>>,
) -> AppResult<DevicesInUse> {
    let trainer = match trainer.get().await {
        Some(trainer) => {
            let is_connected = trainer.is_link_up();
            Some(in_use(DeviceKind::Trainer, trainer.peripheral(), is_connected).await)
        }
        None => None,
    };
    let heart_rate_monitor = match heart_rate_monitor.get().await {
        Some(monitor) => {
            let is_connected = monitor.is_link_up();
            let kind = DeviceKind::HeartRateMonitor;
            Some(in_use(kind, monitor.peripheral(), is_connected).await)
        }
        None => None,
    };
    Ok(DevicesInUse {
        trainer,
        heart_rate_monitor,
    })
}

/**
 * The device in use on `peripheral`, without its name if the adapter can't tell it.
 */
async fn in_use(kind: DeviceKind, peripheral: &BlePeripheral, is_connected: bool) -> BluetoothDevice {
    let peripheral = peripheral.inner();
    let info = device_info(peripheral).await.unwrap_or_else(|e| {
        log::warn!(target: &LOGGER_TARGET, "No device info for the {kind:?} in use. {e}");
        DeviceInfo {
            id: ApiPeripheral::id(peripheral),
            name: None,
            address: peripheral.address(),
            services: vec![],
            service_data: HashMap::new(),
        }
    });
    BluetoothDevice::from_discovered(&DiscoveredDevice { kind, info }, is_connected)
}

/**
 * The reconnect at startup of the last run's devices: which one each kind looks for, and
 * whether it gave up. RECONNECT_STATUS sends each change.
 */
#[tauri::command(async)]
pub async fn get_reconnect_status(
    reconnects: State<'_, Reconnects>,
) -> AppResult<ReconnectStatusDto> {
    Ok(ReconnectStatusDto::from(&reconnects.status()))
}

/**
 * Stops connecting the last run's device of `kind` again, and forgets that it gave up. A
 * connect already under way still finishes. The next start looks for it again.
 */
#[tauri::command(async)]
pub async fn stop_reconnecting(
    kind: DeviceKindDto,
    reconnects: State<'_, Reconnects>,
) -> AppResult<()> {
    reconnects.stop(kind.into());
    Ok(())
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
    reconnects: State<'_, Reconnects>,
) -> AppResult<()> {
    // The rider chose: the reconnect at startup must not undo it.
    reconnects.stop(DeviceKind::Trainer);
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
    reconnects: State<'_, Reconnects>,
) -> AppResult<()> {
    // The rider chose: the reconnect at startup must not undo it.
    reconnects.stop(DeviceKind::Trainer);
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
#[expect(
    clippy::too_many_arguments,
    reason = "Tauri passes each managed state as its own argument"
)]
pub async fn connect_to_heart_rate_monitor(
    device_id: String,
    device_context: State<'_, Slot<DeviceContext>>,
    bluetooth_status: State<'_, BluetoothStatusChannel>,
    heart_rate_monitor: State<'_, Slot<HeartRateMonitor>>,
    trainer: State<'_, Slot<Trainer>>,
    measurements: State<'_, MeasurementChannel>,
    last_devices: State<'_, LastDevices>,
    reconnects: State<'_, Reconnects>,
) -> AppResult<()> {
    // The rider chose: the reconnect at startup must not undo it.
    reconnects.stop(DeviceKind::HeartRateMonitor);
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
    reconnects: State<'_, Reconnects>,
) -> AppResult<()> {
    // The rider chose: the reconnect at startup must not undo it.
    reconnects.stop(DeviceKind::HeartRateMonitor);
    log::info!(target: &LOGGER_TARGET, "Disconnecting the heart rate monitor");
    replace_heart_rate_monitor(&heart_rate_monitor, None).await;
    forget_device(&last_devices, DeviceKind::HeartRateMonitor).await;
    Ok(())
}
