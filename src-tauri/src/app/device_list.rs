use std::time::Duration;

use tokio::time::Instant;

use crate::{bluetooth::discovery::DeviceKind, ipc::device::BluetoothDevice};

/**
 * How long a device may go unseen while discovery runs before it leaves the list: switched off,
 * or out of range. A device advertises many times a second, but some platforms report a
 * sighting only when its signal strength changes noticeably, so this is generous.
 */
pub const MAX_UNSEEN: Duration = Duration::from_secs(60);

/**
 * The devices found by discovery, in the order they were found, each with when it was last
 * seen on a `ScanClock`. `K` identifies a device (the `PeripheralId` in the app: addresses
 * aren't unique on every platform).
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
    seen_at: Duration,
}

/**
 * Time that passes only while discovery runs, so a device isn't taken for gone because
 * nobody was looking for it: the list stays as it was while discovery is stopped.
 */
#[derive(Debug, Default)]
pub struct ScanClock {
    // Scan time up to `running_since`, or up to the stop.
    elapsed: Duration,
    running_since: Option<Instant>,
}

impl ScanClock {
    /** The scan time at `at`. */
    pub fn now(&self, at: Instant) -> Duration {
        let running = self
            .running_since
            .map_or(Duration::ZERO, |since| at.saturating_duration_since(since));
        self.elapsed + running
    }

    /** Discovery runs from `at` (a device was seen). */
    pub fn run(&mut self, at: Instant) {
        if self.running_since.is_none() {
            self.running_since = Some(at);
        }
    }

    /** Discovery stopped at `at`. */
    pub fn stop(&mut self, at: Instant) {
        self.elapsed = self.now(at);
        self.running_since = None;
    }
}

impl<K: PartialEq> DeviceList<K> {
    pub fn new() -> DeviceList<K> {
        DeviceList {
            devices: Vec::new(),
        }
    }

    /**
     * Adds the device or updates the one with the same id, seen at `seen_at` (scan time).
     * Returns whether the list changed, so repeated advertisements of a known device don't
     * cause an update.
     */
    pub fn update(
        &mut self,
        id: K,
        kind: DeviceKind,
        device: BluetoothDevice,
        seen_at: Duration,
    ) -> bool {
        match self.devices.iter_mut().find(|listed| listed.id == id) {
            Some(listed) => {
                listed.seen_at = seen_at;
                if listed.kind == kind && listed.device == device {
                    return false;
                }
                listed.kind = kind;
                listed.device = device;
                true
            }
            None => {
                self.devices.push(ListedDevice {
                    id,
                    kind,
                    device,
                    seen_at,
                });
                true
            }
        }
    }

    /**
     * Removes the devices not seen for longer than `MAX_UNSEEN` at `now` (scan time), except
     * those to `keep`: the devices in use, which stop advertising while connected. Returns
     * whether any was removed.
     */
    pub fn remove_unseen(&mut self, now: Duration, keep: impl Fn(DeviceKind, &K) -> bool) -> bool {
        let before = self.devices.len();
        self.devices.retain(|listed| {
            now.saturating_sub(listed.seen_at) <= MAX_UNSEEN || keep(listed.kind, &listed.id)
        });
        self.devices.len() != before
    }

    /**
     * Sets each device's `is_connected` to `is_connected(kind, id)`. Returns whether any
     * changed.
     */
    pub fn set_connected(&mut self, is_connected: impl Fn(DeviceKind, &K) -> bool) -> bool {
        let mut changed = false;
        for ListedDevice {
            id, kind, device, ..
        } in &mut self.devices
        {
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

        assert!(list.update(
            1,
            DeviceKind::Trainer,
            device("KICKR", false),
            Duration::ZERO
        ));
        assert!(list.update(2, DeviceKind::Trainer, device("Neo", false), Duration::ZERO));

        assert_eq!(
            list.devices(),
            vec![device("KICKR", false), device("Neo", false)]
        );
    }

    #[test]
    fn repeated_advertisement_is_no_change() {
        let mut list = DeviceList::new();
        list.update(
            1,
            DeviceKind::Trainer,
            device("KICKR", false),
            Duration::ZERO,
        );

        assert!(!list.update(
            1,
            DeviceKind::Trainer,
            device("KICKR", false),
            Duration::ZERO
        ));
        assert_eq!(list.devices().len(), 1);
    }

    #[test]
    fn updates_a_known_device() {
        let mut list = DeviceList::new();
        list.update(
            1,
            DeviceKind::Trainer,
            device("KICKR", false),
            Duration::ZERO,
        );

        assert!(list.update(
            1,
            DeviceKind::Trainer,
            device("KICKR", true),
            Duration::ZERO
        ));
        assert_eq!(list.devices(), vec![device("KICKR", true)]);
    }

    #[test]
    fn set_connected_marks_the_matching_devices_only() {
        let mut list = DeviceList::new();
        list.update(
            1,
            DeviceKind::Trainer,
            device("KICKR", false),
            Duration::ZERO,
        );
        list.update(2, DeviceKind::Trainer, device("Neo", true), Duration::ZERO);

        assert!(list.set_connected(|_, id| *id == 1));
        assert_eq!(
            list.devices(),
            vec![device("KICKR", true), device("Neo", false)]
        );
        assert!(!list.set_connected(|_, id| *id == 1));
    }

    #[test]
    fn devices_unseen_for_too_long_are_removed_unless_kept() {
        let mut list = DeviceList::new();
        list.update(
            1,
            DeviceKind::Trainer,
            device("KICKR", false),
            Duration::ZERO,
        );
        list.update(2, DeviceKind::Trainer, device("Neo", false), Duration::ZERO);
        list.update(
            3,
            DeviceKind::Trainer,
            device("Flux", false),
            Duration::ZERO,
        );
        let later = MAX_UNSEEN + Duration::from_secs(1);
        list.update(2, DeviceKind::Trainer, device("Neo", false), later);

        assert!(!list.remove_unseen(MAX_UNSEEN, |_, _| false), "not yet");
        assert!(list.remove_unseen(later, |_, id| *id == 3));

        assert_eq!(
            list.devices(),
            vec![device("Neo", false), device("Flux", false)]
        );
    }

    #[test]
    fn a_repeated_advertisement_counts_as_seen() {
        let mut list = DeviceList::new();
        list.update(
            1,
            DeviceKind::Trainer,
            device("KICKR", false),
            Duration::ZERO,
        );
        list.update(1, DeviceKind::Trainer, device("KICKR", false), MAX_UNSEEN);

        assert!(!list.remove_unseen(MAX_UNSEEN * 2, |_, _| false));
    }

    #[test]
    fn the_scan_clock_runs_only_while_discovery_runs() {
        let mut clock = ScanClock::default();
        let start = Instant::now();
        let s = Duration::from_secs;
        assert_eq!(clock.now(start + s(5)), Duration::ZERO, "not started");

        clock.run(start);
        clock.run(start + s(5));
        assert_eq!(clock.now(start + s(10)), s(10));
        clock.stop(start + s(10));
        assert_eq!(clock.now(start + s(100)), s(10), "stopped");
        clock.run(start + s(100));

        assert_eq!(clock.now(start + s(103)), s(13));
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
