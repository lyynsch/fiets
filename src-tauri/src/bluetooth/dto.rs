use std::fmt::Display;

use super::fms_provider::DiscoveredDevice;

const UNKNOWN_DEVICE_NAME: &str = "unknown device";

#[derive(serde::Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothDevice {
    /**
     * The `PeripheralId` as text, unique on every platform. `connect_to_device` (a trainer) and
     * `connect_to_heart_rate_monitor` take it.
     */
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub is_connected: bool,
    pub address: String,
}

/**
 * What Velo can use a discovered device as, by what it advertises.
 */
#[derive(serde::Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DeviceKind {
    /** An FTMS indoor bike */
    Trainer,
    /** A device with the Heart Rate Service */
    HeartRateMonitor,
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
    /**
     * The device for the frontend. `is_connected` is the caller's to tell
     * (`ConnectedDevices::is_connected`).
     */
    pub fn from_discovered<Id: Display>(
        device: &DiscoveredDevice<Id>,
        is_connected: bool,
    ) -> BluetoothDevice {
        let info = &device.info;
        BluetoothDevice {
            id: info.id.to_string(),
            name: info
                .name
                .clone()
                .unwrap_or_else(|| String::from(UNKNOWN_DEVICE_NAME)),
            kind: device.kind,
            is_connected,
            address: info.address.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use btleplug::api::BDAddr;

    use super::*;
    use crate::bluetooth::device_context::DeviceInfo;

    #[test]
    fn serializes_camel_case_with_the_id_and_a_name_for_a_nameless_device() {
        let discovered = DiscoveredDevice {
            kind: DeviceKind::HeartRateMonitor,
            info: DeviceInfo {
                id: "hci0/dev_01",
                name: None,
                address: BDAddr::default(),
                services: vec![],
                service_data: HashMap::new(),
            },
        };
        let device = BluetoothDevice::from_discovered(&discovered, true);

        let json = serde_json::to_value(&device).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "id": "hci0/dev_01",
                "name": "unknown device",
                "kind": "heartRateMonitor",
                "isConnected": true,
                "address": "00:00:00:00:00:00",
            })
        );
    }
}
