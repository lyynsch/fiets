use super::dto::BluetoothDevice;

/**
 * The devices found by discovery, in the order they were found. `K` identifies a device
 * (the `PeripheralId` in the app: addresses aren't unique on every platform).
 */
#[derive(Debug)]
pub struct DeviceList<K> {
    devices: Vec<(K, BluetoothDevice)>,
}

impl<K: PartialEq> DeviceList<K> {
    pub fn new() -> DeviceList<K> {
        DeviceList {
            devices: Vec::new(),
        }
    }

    /**
     * Adds the device or updates the one with the same id. Returns whether the list changed,
     * so repeated advertisements of a known device don't cause an update.
     */
    pub fn update(&mut self, id: K, device: BluetoothDevice) -> bool {
        match self.devices.iter_mut().find(|(known, _)| *known == id) {
            Some((_, known)) if *known == device => false,
            Some((_, known)) => {
                *known = device;
                true
            }
            None => {
                self.devices.push((id, device));
                true
            }
        }
    }

    pub fn devices(&self) -> Vec<BluetoothDevice> {
        self.devices
            .iter()
            .map(|(_, device)| device.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_new_devices_in_order() {
        let mut list = DeviceList::new();

        assert!(list.update(1, device("KICKR", false)));
        assert!(list.update(2, device("Neo", false)));

        assert_eq!(
            list.devices(),
            vec![device("KICKR", false), device("Neo", false)]
        );
    }

    #[test]
    fn repeated_advertisement_is_no_change() {
        let mut list = DeviceList::new();
        list.update(1, device("KICKR", false));

        assert!(!list.update(1, device("KICKR", false)));
        assert_eq!(list.devices().len(), 1);
    }

    #[test]
    fn updates_a_known_device() {
        let mut list = DeviceList::new();
        list.update(1, device("KICKR", false));

        assert!(list.update(1, device("KICKR", true)));
        assert_eq!(list.devices(), vec![device("KICKR", true)]);
    }

    fn device(name: &str, is_connected: bool) -> BluetoothDevice {
        BluetoothDevice {
            name: name.to_owned(),
            is_connected,
            address: String::from("00:00:00:00:00:00"),
        }
    }
}
