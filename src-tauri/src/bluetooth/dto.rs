use btleplug::api::{BDAddr, PeripheralProperties};

const UNKNOWN_DEVICE_NAME: &str = "unknown device";
const UNKNOWN_ADDRESS: &str = "unknown address";

#[derive(serde::Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothDevice {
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
    pub fn unknown() -> BluetoothDevice {
        BluetoothDevice {
            name: UNKNOWN_DEVICE_NAME.to_owned(),
            is_connected: false,
            address: UNKNOWN_ADDRESS.to_owned(),
        }
    }

    pub fn new(name: Option<String>, is_connected: bool, address: BDAddr) -> BluetoothDevice {
        BluetoothDevice {
            name: name.unwrap_or(String::from(UNKNOWN_DEVICE_NAME)),
            is_connected,
            address: address.to_string(),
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
