use fiets_ftms::gatt::GattPeripheral;
use tokio::sync::watch;

use crate::bluetooth::peripheral::BlePeripheral;
use crate::bluetooth::discovery::DeviceKind;

use super::{heart_rate_monitor::HeartRateMonitor, trainer::Trainer};

/**
 * A device Fiets uses, as the device list sees it: `Trainer` and `HeartRateMonitor`.
 */
pub trait ConnectedDevice {
    type Id;

    /**
     * Whether the device is on the peripheral `id` and its link is up. Uses the service's link
     * state (`is_link_up`) instead of asking the peripheral, so it's cheap enough to run for
     * every advertisement.
     */
    fn is_connected_to(&self, id: &Self::Id) -> bool;

    /**
     * Whether the device's link is up, as `is_connected_to` sees it, and its changes.
     */
    fn link_up_changes(&self) -> watch::Receiver<bool>;

    /**
     * Whether the device's link is up now, as `is_connected_to` sees it. False while its
     * supervisor reconnects it.
     */
    fn is_link_up(&self) -> bool {
        *self.link_up_changes().borrow()
    }
}

/**
 * The trainer and the heart rate monitor at one moment, for marking discovered devices as
 * connected.
 */
#[derive(Debug)]
pub struct ConnectedDevices<P: GattPeripheral = BlePeripheral> {
    pub trainer: Option<Trainer<P>>,
    pub heart_rate_monitor: Option<HeartRateMonitor<P>>,
}

impl<P: GattPeripheral> ConnectedDevices<P> {
    /**
     * Whether the device `id`, discovered as `kind`, is the connected device of that kind: a
     * trainer counts only as the trainer, a heart rate monitor only as the monitor.
     */
    pub fn is_connected(&self, kind: DeviceKind, id: &P::Id) -> bool {
        match kind {
            DeviceKind::Trainer => is_connected_to(self.trainer.as_ref(), id),
            DeviceKind::HeartRateMonitor => is_connected_to(self.heart_rate_monitor.as_ref(), id),
        }
    }
}

fn is_connected_to<D: ConnectedDevice>(device: Option<&D>, id: &D::Id) -> bool {
    device.is_some_and(|device| device.is_connected_to(id))
}

#[cfg(test)]
mod tests {
    use fiets_ftms::link_supervisor::no_link_drops;
    use std::time::Duration;

    use fiets_ftms::heart_rate_service::HeartRateService;
    use fiets_ftms::testing::{heart_rate_service, FakePeripheral};
    use tokio::sync::broadcast;
    use tokio::time::timeout;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_device_counts_only_as_its_own_kind() {
        guard(async {
            let peripheral = FakePeripheral::new().with_id("fake-hrm");
            let hrs = HeartRateService::new(peripheral.clone(), heart_rate_service()).unwrap();
            let monitor = HeartRateMonitor::setup(hrs, no_link_drops(), broadcast::channel(8).0)
                .await
                .unwrap();
            let connected = ConnectedDevices {
                trainer: None,
                heart_rate_monitor: Some(monitor),
            };

            assert!(connected.is_connected(DeviceKind::HeartRateMonitor, &"fake-hrm"));
            assert!(!connected.is_connected(DeviceKind::Trainer, &"fake-hrm"));
            assert!(!connected.is_connected(DeviceKind::HeartRateMonitor, &"other-hrm"));
        })
        .await;
    }

    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(60), test)
            .await
            .expect("deadlock or hang");
    }
}
