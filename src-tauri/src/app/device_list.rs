use crate::{bluetooth::discovery::DeviceKind, ipc::device::BluetoothDevice};

/**
 * The devices found by discovery, in the order they were found. `K` identifies a device
 * (the `PeripheralId` in the app: addresses aren't unique on every platform).
 */
#[derive(Debug)]
pub struct DeviceList<K> {
    devices: Vec<ListedDevice<K>>,
}

/**
 * A device in the list, and the id it is known by.
 */
#[derive(Debug)]
struct ListedDevice<K> {
    id: K,
    kind: DeviceKind,
    device: BluetoothDevice,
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
    pub fn update(&mut self, id: K, kind: DeviceKind, device: BluetoothDevice) -> bool {
        match self.devices.iter_mut().find(|listed| listed.id == id) {
            Some(listed) if listed.kind == kind && listed.device == device => false,
            Some(listed) => {
                listed.kind = kind;
                listed.device = device;
                true
            }
            None => {
                self.devices.push(ListedDevice { id, kind, device });
                true
            }
        }
    }

    /**
     * Sets each device's `is_connected` to `is_connected(kind, id)`. Returns whether any
     * changed.
     */
    pub fn set_connected(&mut self, is_connected: impl Fn(DeviceKind, &K) -> bool) -> bool {
        let mut changed = false;
        for ListedDevice { id, kind, device } in &mut self.devices {
            let connected = is_connected(*kind, id);
            changed |= device.is_connected != connected;
            device.is_connected = connected;
        }
        changed
    }

    pub fn devices(&self) -> Vec<BluetoothDevice> {
        self.devices
            .iter()
            .map(|listed| listed.device.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::device::DeviceKindDto;

    #[test]
    fn adds_new_devices_in_order() {
        let mut list = DeviceList::new();

        assert!(list.update(1, DeviceKind::Trainer, device("KICKR", false)));
        assert!(list.update(2, DeviceKind::Trainer, device("Neo", false)));

        assert_eq!(
            list.devices(),
            vec![device("KICKR", false), device("Neo", false)]
        );
    }

    #[test]
    fn repeated_advertisement_is_no_change() {
        let mut list = DeviceList::new();
        list.update(1, DeviceKind::Trainer, device("KICKR", false));

        assert!(!list.update(1, DeviceKind::Trainer, device("KICKR", false)));
        assert_eq!(list.devices().len(), 1);
    }

    #[test]
    fn updates_a_known_device() {
        let mut list = DeviceList::new();
        list.update(1, DeviceKind::Trainer, device("KICKR", false));

        assert!(list.update(1, DeviceKind::Trainer, device("KICKR", true)));
        assert_eq!(list.devices(), vec![device("KICKR", true)]);
    }

    #[test]
    fn set_connected_marks_the_matching_devices_only() {
        let mut list = DeviceList::new();
        list.update(1, DeviceKind::Trainer, device("KICKR", false));
        list.update(2, DeviceKind::Trainer, device("Neo", true));

        assert!(list.set_connected(|_, id| *id == 1));
        assert_eq!(
            list.devices(),
            vec![device("KICKR", true), device("Neo", false)]
        );
        assert!(!list.set_connected(|_, id| *id == 1));
    }

    fn device(name: &str, is_connected: bool) -> BluetoothDevice {
        BluetoothDevice {
            id: name.to_owned(),
            name: name.to_owned(),
            kind: DeviceKindDto::Trainer,
            is_connected,
            address: String::from("00:00:00:00:00:00"),
        }
    }
}
