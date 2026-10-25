use std::fmt::Display;

use btleplug::api::BDAddr;

const UNKNOWN_DEVICE_NAME: &str = "unknown device";

#[derive(serde::Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothDevice {
    /** The `PeripheralId` as text, unique on every platform. `connect_to_device` takes it. */
    pub id: String,
    pub name: String,
    pub is_connected: bool,
    pub address: String,
}

/**
 * Whether Bluetooth can be used, for the frontend (`get_bluetooth_status`, BLUETOOTH_STATUS).
 * `Unavailable` and `Unauthorized` mean the adapter couldn't be set up. `Unknown` is the state
 * before that, after the adapter's event stream ended, and whatever the platform doesn't
 * report as on or off.
 */
#[derive(serde::Serialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BluetoothStatus {
    On,
    Off,
    #[default]
    Unknown,
    /** No adapter, or the platform's Bluetooth service didn't answer */
    Unavailable,
    /** The OS denied Velo access to Bluetooth */
    Unauthorized,
}

impl BluetoothDevice {
    pub fn new(
        id: &impl Display,
        name: Option<String>,
        is_connected: bool,
        address: BDAddr,
    ) -> BluetoothDevice {
        BluetoothDevice {
            id: id.to_string(),
            name: name.unwrap_or(String::from(UNKNOWN_DEVICE_NAME)),
            is_connected,
            address: address.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_camel_case_with_the_id_and_a_name_for_a_nameless_device() {
        let device = BluetoothDevice::new(&"hci0/dev_01", None, true, BDAddr::default());

        let json = serde_json::to_value(&device).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "id": "hci0/dev_01",
                "name": "unknown device",
                "isConnected": true,
                "address": "00:00:00:00:00:00",
            })
        );
    }
}
