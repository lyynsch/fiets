use btleplug::api::{Peripheral, PeripheralProperties};
use lazy_static::lazy_static;

const UNKNOWN_DEVICE_NAME: &'static str = "unknown device";

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothDevice {
    name: String,
    is_connected: bool,
}

impl BluetoothDevice {
    pub fn unknown() -> BluetoothDevice {
        BluetoothDevice {
            name: UNKNOWN_DEVICE_NAME.to_owned(),
            is_connected: false,
        }
    }

    pub fn from(props: PeripheralProperties, is_connected: bool) -> BluetoothDevice {
        BluetoothDevice {
            name: props.local_name.unwrap_or(String::from("unknown")),
            is_connected,
        }
    }


}
