use btleplug::{
    api::{BDAddr, Peripheral, PeripheralProperties},
    platform::PeripheralId,
};
use lazy_static::lazy_static;

const UNKNOWN_DEVICE_NAME: &'static str = "unknown device";
const UNKNOWN_ADDRESS: &'static str = "unknown address";

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothDevice {
    pub name: String,
    pub is_connected: bool,
    pub address: String,
}

impl BluetoothDevice {
    pub fn unknown() -> BluetoothDevice {
        BluetoothDevice {
            name: UNKNOWN_DEVICE_NAME.to_owned(),
            is_connected: false,
            address: UNKNOWN_ADDRESS.to_owned(),
        }
    }

    pub fn from(
        props: PeripheralProperties,
        is_connected: bool,
        address: BDAddr,
    ) -> BluetoothDevice {
        BluetoothDevice {
            name: props.local_name.unwrap_or(String::from("Unkown")),
            is_connected,
            address: address.to_string(),
        }
    }
}
