use std::sync::Arc;

use crate::{bluetooth::fms::fms_provider::FmsProvider, ride::{ride_controller::{self, RideController}, ride_data_provider::RideDataProvider}, DeviceInfoChannel, RideDataChannel};

use super::{
    device_context::{self, DeviceContext},
    dto::BluetoothDevice,
    fms::{
        self, fitness_machine_service::{find_fms_in_peripheral, FitnessMachineService}, uuids::FITNESS_MACHINE_SERVICE_UUID,
    },
};
use btleplug::api::{BDAddr, Peripheral as _,};
use btleplug::platform::Peripheral;
use tauri::{AppHandle, Manager, State};
use tokio::sync::Mutex;

const LOGGER_TARGET: &str = "WorkoutCommands";

/**
 * List all fitness machine devices
 */
#[tauri::command(async)]
pub async fn get_fms_devices(handle: AppHandle) -> Result<Vec<BluetoothDevice>, String> {
    log::info!(target: &LOGGER_TARGET, "Start getting FMS devices");
    let device_context = handle.state::<DeviceContext>();
    let fms_state = handle.try_state::<FitnessMachineService>();

    match device_context
        .find_devices_with_service(&FITNESS_MACHINE_SERVICE_UUID)
        .await
    {
        Ok(devices) => {
            let mut result: Vec<BluetoothDevice> = vec![];

            for device in devices {
                if let Ok(res) = device.properties().await {
                    match res {
                        Some(props) => {
                            let is_connected = is_connected(&fms_state, &props.address).await;
                            result.push(BluetoothDevice::from(
                                props,
                                is_connected,
                                device.address(),
                            ))
                        }
                        None => result.push(BluetoothDevice::unknown()),
                    }
                }
            }
            log::info!(target: &LOGGER_TARGET, "Found {:?} devices", result.len());
            return Ok(result);
        }
        Err(_) => {
            return Err(String::from("Failed to find devices"));
        }
    }
}

/**
 * Start device event listener
 */
#[tauri::command(async)]
pub async fn start_fms_device_listener(handle: AppHandle) -> Result<(), String> {
    log::info!(target: &LOGGER_TARGET, "Start FMS listener");
    let sender_state = handle.state::<DeviceInfoChannel>();
    let fms_provider = handle.state::<FmsProvider>();

    match fms_provider
        .start_fms_discovery(sender_state.sender.clone())
        .await
    {
        Ok(_) => {
            log::debug!(target: &LOGGER_TARGET, "FMS discovery started");
            return Ok(());
        }
        Err(_) => {
            log::debug!(target: &LOGGER_TARGET,"Failed to start FMS discovery");
            return Err(String::from("Failed to start device event listener"));
        }
    }
}

/**
 * Stop device event listener
 */
#[tauri::command(async)]
pub async fn stop_fms_device_listener(handle: AppHandle) -> Result<(), String> {
    log::info!(target: &LOGGER_TARGET, "Stop FMS listener");
    let fms_provider = handle.state::<FmsProvider>();

    match fms_provider.stop_fms_discovery().await {
        Ok(_) => {
            return Ok(());
        }
        Err(_) => {
            return Err(String::from("Failed to stop device event listener"));
        }
    }
}

async fn is_connected(
    fms_state: &Option<State<'_, FitnessMachineService>>,
    address: &BDAddr,
) -> bool {
    if let Some(fms_context) = fms_state {
        let connected_device = fms_context.get_connected_device().await;
        if let Some(ref fms_d) = connected_device {
            return fms_d.address() == *address;
        }
    }

    false
}

/**
 * Get the currently connected fitness machine service peripheral
 */
#[tauri::command(async)]
pub async fn get_connected_fms_device(
    fms: State<'_, FitnessMachineService>,
) -> Result<BluetoothDevice, String> {
    match fms.get_connected_device().await {
        Some(device) => {
            if let Ok(res) = device.properties().await {
                match res {
                    Some(props) => {
                        return Ok(BluetoothDevice::from(props, true, device.address()));
                    }
                    None => Ok(BluetoothDevice::unknown()),
                }
            } else {
                return Err(String::from("Could not get device properties."));
            }
        }
        None => {
            return Err(String::from("No device connected."));
        }
    }
}

pub struct ConnectedFmsDevice {
    peripheral: Mutex<Peripheral>,
}

/**
 * Try connecting to a device by its name
 */
#[tauri::command(async)]
pub async fn connect_to_device(
    name: String,
    handle: AppHandle,
) -> Result<(), String> {
    let device_context = handle.state::<DeviceContext>();
    match device_context.try_connect_to_device_by_name(&name).await {
        Ok(p) => {
            log::info!(target: &LOGGER_TARGET, "Connected to {name}.");
            handle.manage(ConnectedFmsDevice { peripheral: Mutex::new(p)});
            return Ok(());
        }
        Err(_) => {
            return Err(String::from("Failed to find devices."));
        }
    }
}

#[tauri::command(async)]
pub async fn create_fms_for_connected_device(handle: AppHandle) -> Result<(), String> {
    let Some(rd_channel) = handle.try_state::<RideDataChannel>() else {
        log::warn!(target: &LOGGER_TARGET, "No ride data channel found when creating a fms");
        return Err(String::from("Could not setup device."));
    };

    let Some(connected_fms) = handle.try_state::<ConnectedFmsDevice>() else {
        log::warn!(target: &LOGGER_TARGET, "Not connected to a device with a fitness machine service");
        return Err(String::from("Could not setup device."));
    };
    
    let peripheral = connected_fms.peripheral.lock().await;
    let fms = find_fms_in_peripheral(&peripheral).await;
    match fms {
        Some(f) => {
            handle.manage(f.clone());
            log::debug!(target: &LOGGER_TARGET, "Added FMS to state");

            let provider = RideDataProvider::new(
                Arc::new(Mutex::new(f.clone())),
                Arc::new(Mutex::new(rd_channel.sender.clone())),
            );
            handle.manage(Mutex::new(provider));
            log::debug!(target: &LOGGER_TARGET,"Added RideDataProvider to app state.");

            let ride_controller = RideController::new(Mutex::new(f.clone()));
            let Ok(_) = ride_controller.initialize().await else {
                log::warn!(target: &LOGGER_TARGET, "Failed to initialize ride controller");
                return Err(String::from("Could not setup device."));
            };
            handle.manage(Mutex::new(ride_controller));
            log::debug!(target: &LOGGER_TARGET,"Added RideController to app state.");
            return Ok(());
        }
        None => {
            log::debug!(target: &LOGGER_TARGET, "Did not find a fitness machine service on app start up");
            return Err(String::from("The connected device does not support the required functionality."));
        }
    }

}
