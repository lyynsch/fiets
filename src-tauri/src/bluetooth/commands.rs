use super::{
    device_context::{self, DeviceContext}, 
    dto::BluetoothDevice, 
    fms::{self, fitness_machine_service::FitnessMachineService, uuids::FITNESS_MACHINE_SERVICE_UUID},
};
use btleplug::api::{BDAddr, Peripheral};
use tauri::{AppHandle, Manager, State};

/**
 * List all fitness machine devices
 */
#[tauri::command(async)]
pub async fn list_fms_devices(
    handle: AppHandle
) -> Result<Vec<BluetoothDevice>, String> {
    log::info!("List FMS devices start");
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
                            result.push(BluetoothDevice::from(props, is_connected))
                        },
                        None => result.push(BluetoothDevice::unknown()),
                    }
                }
            }
            log::info!("Found {:?} devices", result.len());
            return Ok(result);
        }
        Err(_) => {
            return Err(String::from("Failed to find devices"));
        }
    }
}

async fn is_connected(fms_state: &Option<State<'_, FitnessMachineService>>, address: &BDAddr) -> bool {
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
    fms: State<'_, FitnessMachineService>
) -> Result<BluetoothDevice, String> {
    match fms.get_connected_device().await {
        Some(device) => {
            if let Ok(res) = device.properties().await {
                match res {
                    Some(props) => {
                        return Ok(BluetoothDevice::from(props, true));
                    },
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

/**
 * Try connecting to a device by its name
 */
#[tauri::command(async)]
pub async fn connect_to_device(
    name: String,
    device_context: State<'_, DeviceContext>,
) -> Result<(), String> {
    match device_context.try_connect_to_device_by_name(&name).await {
        Ok(_) => todo!(),
        Err(_) => {
            return Err(String::from("Failed to find devices."));
        }
    }
}