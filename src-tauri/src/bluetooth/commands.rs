use super::{context::DeviceContext, dto::BluetoothDevice, fms::uuids::FITNESS_MACHINE_SERVICE_UUID};
use btleplug::api::Peripheral;
use tauri::State;


/**
 * Bluetooth connections
 */
#[tauri::command(async)]
pub async fn list_fms_devices(device_context: State<'_, DeviceContext>) -> Result<Vec<BluetoothDevice>, String> {
    match device_context.find_devices_with_service(&FITNESS_MACHINE_SERVICE_UUID).await {
        Ok(devices) => {
            let mut result: Vec<BluetoothDevice> = vec![];
            for device in  devices {
                    if let Ok(res) = device.properties().await {
                        match res {
                            Some(props) => result.push(BluetoothDevice::from(props)),
                            None => result.push(BluetoothDevice::unknown())
                        }
                    }
                    result.push(BluetoothDevice::unknown());
                }

            return Ok(result);
        },
        Err(e) => {
            log::warn!("Failed to find devices ({:?})", e);
            return Err("Failed to find devices.".into());
        }
    }
}
