use std::fmt::Display;

use serde::{Deserialize, Serialize};

use crate::{
    app::reconnects::{Reconnect, ReconnectState, ReconnectStatus},
    bluetooth::{
        adapter_state::BluetoothStatus,
        discovery::{DeviceKind, DiscoveredDevice},
    },
};

const UNKNOWN_DEVICE_NAME: &str = "unknown device";

/**
 * A discovered trainer or heart rate monitor (`get_devices`, DEVICES_UPDATED).
 * `BluetoothDevice` in src/device/device.models.ts.
 */
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothDevice {
    /**
     * The `PeripheralId` as text, unique on every platform. `connect_to_device` (a trainer) and
     * `connect_to_heart_rate_monitor` take it.
     */
    pub id: String,
    pub name: String,
    pub kind: DeviceKindDto,
    pub is_connected: bool,
    pub address: String,
}

/**
 * The trainer and the heart rate monitor Fliets uses (`get_devices_in_use`), each None without
 * one. A device's `is_connected` is false while its link is down and Fliets reconnects it.
 * `DevicesInUse` in src/device/device.models.ts.
 */
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DevicesInUse {
    pub trainer: Option<BluetoothDevice>,
    pub heart_rate_monitor: Option<BluetoothDevice>,
}

/**
 * `ReconnectStatus` (`get_reconnect_status`, RECONNECT_STATUS): the reconnect at startup of
 * the last run's devices, per kind, None without one. `ReconnectStatus` in
 * src/device/device.models.ts.
 */
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectStatusDto {
    pub trainer: Option<ReconnectDto>,
    pub heart_rate_monitor: Option<ReconnectDto>,
}

/** `Reconnect`: the remembered device's id (`BluetoothDevice::id`) and how it goes */
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReconnectDto {
    pub device_id: String,
    pub state: ReconnectStateDto,
}

/** `ReconnectState` */
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ReconnectStateDto {
    Searching,
    GaveUp,
}

/** `DeviceKind`, also as an argument (`stop_reconnecting`) */
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DeviceKindDto {
    Trainer,
    HeartRateMonitor,
}

/** `BluetoothStatus` (`get_bluetooth_status`, BLUETOOTH_STATUS) */
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BluetoothStatusDto {
    On,
    Off,
    Unknown,
    Unavailable,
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
            kind: device.kind.into(),
            is_connected,
            address: info.address.to_string(),
        }
    }
}

impl From<DeviceKind> for DeviceKindDto {
    fn from(kind: DeviceKind) -> DeviceKindDto {
        match kind {
            DeviceKind::Trainer => DeviceKindDto::Trainer,
            DeviceKind::HeartRateMonitor => DeviceKindDto::HeartRateMonitor,
        }
    }
}

impl From<DeviceKindDto> for DeviceKind {
    fn from(kind: DeviceKindDto) -> DeviceKind {
        match kind {
            DeviceKindDto::Trainer => DeviceKind::Trainer,
            DeviceKindDto::HeartRateMonitor => DeviceKind::HeartRateMonitor,
        }
    }
}

impl From<&ReconnectStatus> for ReconnectStatusDto {
    fn from(status: &ReconnectStatus) -> ReconnectStatusDto {
        ReconnectStatusDto {
            trainer: status.trainer.as_ref().map(ReconnectDto::from),
            heart_rate_monitor: status.heart_rate_monitor.as_ref().map(ReconnectDto::from),
        }
    }
}

impl From<&Reconnect> for ReconnectDto {
    fn from(reconnect: &Reconnect) -> ReconnectDto {
        ReconnectDto {
            device_id: reconnect.device_id.clone(),
            state: match reconnect.state {
                ReconnectState::Searching => ReconnectStateDto::Searching,
                ReconnectState::GaveUp => ReconnectStateDto::GaveUp,
            },
        }
    }
}

impl From<BluetoothStatus> for BluetoothStatusDto {
    fn from(status: BluetoothStatus) -> BluetoothStatusDto {
        match status {
            BluetoothStatus::On => BluetoothStatusDto::On,
            BluetoothStatus::Off => BluetoothStatusDto::Off,
            BluetoothStatus::Unknown => BluetoothStatusDto::Unknown,
            BluetoothStatus::Unavailable => BluetoothStatusDto::Unavailable,
            BluetoothStatus::Unauthorized => BluetoothStatusDto::Unauthorized,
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

    #[test]
    fn devices_in_use_are_camel_case_and_null_when_missing() {
        let trainer = DiscoveredDevice {
            kind: DeviceKind::Trainer,
            info: DeviceInfo {
                id: "hci0/dev_02",
                name: Some(String::from("KICKR")),
                address: BDAddr::default(),
                services: vec![],
                service_data: HashMap::new(),
            },
        };
        let in_use = DevicesInUse {
            trainer: Some(BluetoothDevice::from_discovered(&trainer, false)),
            heart_rate_monitor: None,
        };

        let json = serde_json::to_value(&in_use).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "trainer": {
                    "id": "hci0/dev_02",
                    "name": "KICKR",
                    "kind": "trainer",
                    "isConnected": false,
                    "address": "00:00:00:00:00:00",
                },
                "heartRateMonitor": null,
            })
        );
    }

    #[test]
    fn a_reconnect_status_is_camel_case() {
        let status = ReconnectStatus {
            trainer: None,
            heart_rate_monitor: Some(Reconnect {
                device_id: String::from("hci0/dev_03"),
                state: ReconnectState::GaveUp,
            }),
        };

        let json = serde_json::to_value(ReconnectStatusDto::from(&status)).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "trainer": null,
                "heartRateMonitor": { "deviceId": "hci0/dev_03", "state": "gaveUp" },
            })
        );
    }

    #[test]
    fn a_kind_argument_is_camel_case() {
        let kind: DeviceKindDto =
            serde_json::from_value(serde_json::json!("heartRateMonitor")).unwrap();

        assert_eq!(DeviceKind::from(kind), DeviceKind::HeartRateMonitor);
    }

    #[test]
    fn a_status_is_camel_case() {
        let json = serde_json::to_value(BluetoothStatusDto::from(BluetoothStatus::Unauthorized));

        assert_eq!(json.unwrap(), serde_json::json!("unauthorized"));
    }
}
