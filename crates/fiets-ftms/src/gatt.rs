use std::collections::BTreeSet;
use std::fmt;
use std::pin::Pin;

use async_trait::async_trait;
use btleplug::api::{Characteristic, Service, ValueNotification, WriteType};
use btleplug::platform::{Peripheral, PeripheralId};
use futures::Stream;
use tokio::time;
use uuid::Uuid;

use crate::connectivity::{ConnectionError, DISCOVER_TIMEOUT};
use crate::utils::get_peripheral_name;

const LOGGER_TARGET: &str = "GATT";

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
        btleplug::api::Peripheral::subscribe(self, characteristic).await?;
        #[cfg(target_os = "android")]
        enable_indications(self, characteristic).await?;
        Ok(())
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

/**
 * Asks for indications of a characteristic that only indicates (the FTMS control point).
 * btleplug's Android `subscribe` always writes the notification value to its CCCD, which such
 * a characteristic ignores: the trainer would never answer a control point write. BlueZ and
 * CoreBluetooth pick the right value themselves.
 */
#[cfg(target_os = "android")]
async fn enable_indications(
    peripheral: &Peripheral,
    characteristic: &Characteristic,
) -> btleplug::Result<()> {
    use btleplug::api::CharPropFlags;

    use crate::uuids::CLIENT_CHARACTERISTIC_CONFIGURATION_UUID;

    /** The CCCD's value for indications, little-endian. */
    const ENABLE_INDICATION: [u8; 2] = [0x02, 0x00];

    let properties = characteristic.properties;
    if !properties.contains(CharPropFlags::INDICATE) || properties.contains(CharPropFlags::NOTIFY) {
        return Ok(());
    }
    let Some(cccd) = characteristic
        .descriptors
        .iter()
        .find(|descriptor| descriptor.uuid == CLIENT_CHARACTERISTIC_CONFIGURATION_UUID)
    else {
        log::warn!(target: &LOGGER_TARGET, "{} has no CCCD to enable its indications", characteristic.uuid);
        return Ok(());
    };
    log::debug!(target: &LOGGER_TARGET, "Enabling indications of {}", characteristic.uuid);
    btleplug::api::Peripheral::write_descriptor(peripheral, cccd, &ENABLE_INDICATION).await
}

/**
 * A client of one GATT service, built from the service a peripheral has:
 * `FitnessMachineService` and `HeartRateService`. Lets the app connect a device for whichever
 * service it needs without a function per service.
 */
pub trait GattService<P: GattPeripheral>: Sized {
    const UUID: Uuid;
    const KIND: ServiceKind;

    /**
     * The client for `service`, None if it lacks what Fiets needs.
     */
    fn from_service(peripheral: P, service: Service) -> Option<Self>;

    /**
     * The client for this service among the peripheral's `services`, None if it has none that
     * Fiets can use.
     */
    fn find(peripheral: &P, services: impl IntoIterator<Item = Service>) -> Option<Self> {
        let service = services.into_iter().find(|s| s.uuid == Self::UUID)?;
        log::debug!(target: &LOGGER_TARGET, "Found the {}", Self::KIND);
        Self::from_service(peripheral.clone(), service)
    }
}

/**
 * The GATT services Fiets has a client for. Its `Display` is the service's name, e.g. for
 * saying which one a device lacks.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceKind {
    FitnessMachine,
    HeartRate,
}

impl fmt::Display for ServiceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ServiceKind::FitnessMachine => "Fitness Machine Service",
            ServiceKind::HeartRate => "Heart Rate Service",
        })
    }
}

/**
 * Discovers the peripheral's services and returns them. An error if discovering them failed or
 * took longer than `DISCOVER_TIMEOUT`.
 */
pub async fn discover_services(
    peripheral: &Peripheral,
) -> Result<BTreeSet<Service>, ConnectionError> {
    let discovered = time::timeout(
        DISCOVER_TIMEOUT,
        btleplug::api::Peripheral::discover_services(peripheral),
    )
    .await;
    let error = match discovered {
        Ok(Ok(())) => return Ok(btleplug::api::Peripheral::services(peripheral)),
        Ok(Err(e)) => ConnectionError::ServiceDiscoveryFailed(e.to_string()),
        Err(_) => ConnectionError::Timeout,
    };
    let device_name = get_peripheral_name(peripheral)
        .await
        .unwrap_or_else(|| String::from("unknown"));
    log::warn!(target: &LOGGER_TARGET, "Could not discover services for peripheral '{device_name}': {error}");
    Err(error)
}
