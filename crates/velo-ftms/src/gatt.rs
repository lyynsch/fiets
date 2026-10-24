use std::fmt;
use std::pin::Pin;

use async_trait::async_trait;
use btleplug::api::{Characteristic, ValueNotification, WriteType};
use btleplug::platform::{Peripheral, PeripheralId};
use futures::Stream;

/**
 * Notifications and indications of every subscribed characteristic of a peripheral.
 */
pub type NotificationStream = Pin<Box<dyn Stream<Item = ValueNotification> + Send>>;

/**
 * The GATT calls the FTMS code needs: btleplug's `Peripheral` in the app, a fake in tests
 * (`testing.rs::FakePeripheral`).
 */
#[async_trait]
pub trait GattPeripheral: Clone + Send + Sync + fmt::Debug + 'static {
    /** btleplug's `PeripheralId` can't be built in tests. */
    type Id: Clone + PartialEq + fmt::Debug + fmt::Display + Send + Sync;

    fn id(&self) -> Self::Id;
    async fn is_connected(&self) -> btleplug::Result<bool>;
    async fn connect(&self) -> btleplug::Result<()>;
    async fn disconnect(&self) -> btleplug::Result<()>;
    async fn subscribe(&self, characteristic: &Characteristic) -> btleplug::Result<()>;
    async fn read(&self, characteristic: &Characteristic) -> btleplug::Result<Vec<u8>>;
    async fn write(
        &self,
        characteristic: &Characteristic,
        data: &[u8],
        write_type: WriteType,
    ) -> btleplug::Result<()>;
    async fn notifications(&self) -> btleplug::Result<NotificationStream>;
}

#[async_trait]
impl GattPeripheral for Peripheral {
    type Id = PeripheralId;

    fn id(&self) -> PeripheralId {
        btleplug::api::Peripheral::id(self)
    }

    async fn is_connected(&self) -> btleplug::Result<bool> {
        btleplug::api::Peripheral::is_connected(self).await
    }

    async fn connect(&self) -> btleplug::Result<()> {
        btleplug::api::Peripheral::connect(self).await
    }

    async fn disconnect(&self) -> btleplug::Result<()> {
        btleplug::api::Peripheral::disconnect(self).await
    }

    async fn subscribe(&self, characteristic: &Characteristic) -> btleplug::Result<()> {
        btleplug::api::Peripheral::subscribe(self, characteristic).await
    }

    async fn read(&self, characteristic: &Characteristic) -> btleplug::Result<Vec<u8>> {
        btleplug::api::Peripheral::read(self, characteristic).await
    }

    async fn write(
        &self,
        characteristic: &Characteristic,
        data: &[u8],
        write_type: WriteType,
    ) -> btleplug::Result<()> {
        btleplug::api::Peripheral::write(self, characteristic, data, write_type).await
    }

    async fn notifications(&self) -> btleplug::Result<NotificationStream> {
        btleplug::api::Peripheral::notifications(self).await
    }
}
