use super::{
    device_context::DeviceContext, dto::BluetoothDevice, fms::uuids::FITNESS_MACHINE_SERVICE_UUID,
};
use btleplug::api::Peripheral;
use tauri::State;

/**
 * List all fitness machine devices
 */
#[tauri::command(async)]
pub async fn list_fms_devices(
    device_context: State<'_, DeviceContext>,
) -> Result<Vec<BluetoothDevice>, String> {
    match device_context
        .find_devices_with_service(&FITNESS_MACHINE_SERVICE_UUID)
        .await
    {
        Ok(devices) => {
            let mut result: Vec<BluetoothDevice> = vec![];
            for device in devices {
                if let Ok(res) = device.properties().await {
                    match res {
                        Some(props) => result.push(BluetoothDevice::from(props)),
                        None => result.push(BluetoothDevice::unknown()),
                    }
                }
            }

            return Ok(result);
        }
        Err(_) => {
            return Err("Failed to find devices.".into());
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
            return Err("Failed to connect to device.".into());
        }
    }
}