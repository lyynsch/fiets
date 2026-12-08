use async_trait::async_trait;
use btleplug::api::{Characteristic, WriteType};
use btleplug::platform::{Peripheral, PeripheralId};
use fiets_ftms::gatt::{GattPeripheral, NotificationStream};

use super::device_context::DeviceContext;

/**
 * A connected device's btleplug `Peripheral`, whose connects pause the adapter's scan (see
 * `ScanState` in device_context.rs). BlueZ makes no connection while its discovery runs: the
 * link supervisor's reconnects never came through while the devices page searched. Made by
 * `DeviceContext::try_connect_to_device`.
 */
#[derive(Debug, Clone)]
pub struct BlePeripheral {
    inner: Peripheral,
    context: DeviceContext,
}

impl BlePeripheral {
    pub(super) fn new(inner: Peripheral, context: DeviceContext) -> BlePeripheral {
        BlePeripheral { inner, context }
    }

    /** btleplug's peripheral, for what the GATT calls don't cover (its name, its address) */
    pub fn inner(&self) -> &Peripheral {
        &self.inner
    }
}

#[async_trait]
impl GattPeripheral for BlePeripheral {
    type Id = PeripheralId;

    fn id(&self) -> PeripheralId {
        GattPeripheral::id(&self.inner)
    }

    async fn is_connected(&self) -> btleplug::Result<bool> {
        GattPeripheral::is_connected(&self.inner).await
    }

    async fn connect(&self) -> btleplug::Result<()> {
        let _paused = self.context.pause_scan().await;
        GattPeripheral::connect(&self.inner).await
    }

    async fn disconnect(&self) -> btleplug::Result<()> {
        GattPeripheral::disconnect(&self.inner).await
    }

    async fn subscribe(&self, characteristic: &Characteristic) -> btleplug::Result<()> {
        GattPeripheral::subscribe(&self.inner, characteristic).await
    }

    async fn read(&self, characteristic: &Characteristic) -> btleplug::Result<Vec<u8>> {
        GattPeripheral::read(&self.inner, characteristic).await
    }

    async fn write(
        &self,
        characteristic: &Characteristic,
        data: &[u8],
        write_type: WriteType,
    ) -> btleplug::Result<()> {
        GattPeripheral::write(&self.inner, characteristic, data, write_type).await
    }

    async fn notifications(&self) -> btleplug::Result<NotificationStream> {
        GattPeripheral::notifications(&self.inner).await
    }
}
