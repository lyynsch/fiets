use btleplug::api::{
    BDAddr, Central, CentralEvent, Manager as _, Peripheral as ApiPeripheral, ScanFilter,
};
use btleplug::platform::{Adapter, Manager, Peripheral, PeripheralId};
use futures::{stream, StreamExt};
use serde::ser::{Serialize, SerializeStruct, Serializer};
use std::collections::{HashMap, HashSet};
use std::iter::Map;
use std::sync::Arc;
use std::time::Duration;
use tauri::AppHandle;
use tokio::sync::mpsc::Sender;
use tokio::sync::{Mutex, RwLock};
use tokio::time;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::ride::ride_data::RideData;
use crate::state::Slot;

use super::connectivity::ConnectionError;

static CONTEXT_LOGGER_TARGET: &str = "DeviceContext";

/**
 * Returns the device context, creating it on first use. If creating it fails (e.g. no
 * adapter), the app keeps running and the next call tries again.
 */
pub async fn get_or_create_context(slot: &Slot<DeviceContext>) -> AppResult<DeviceContext> {
    slot.get_or_try_init(try_create_context)
        .await
        .map_err(AppError::BluetoothUnavailable)
}

/**
 * Try creating a device context with a bluetooth manager and the first central adapter.
 */
pub async fn try_create_context() -> Result<DeviceContext, ConnectionError> {
    log::debug!(target: &CONTEXT_LOGGER_TARGET, "Creating bluetooth context.");

    let manager = Manager::new().await.map_err(|e| {
        log::error!(target: &CONTEXT_LOGGER_TARGET, "Could not create bluetooth manager: {e}");
        ConnectionError::ManagerUnavailable(e.to_string())
    })?;

    let central = get_central(&manager).await?;

    Ok(DeviceContext::new(manager, central))
}

async fn get_central(manager: &Manager) -> Result<Adapter, ConnectionError> {
    let adapters = manager.adapters().await.map_err(|e| {
        log::error!(target: &CONTEXT_LOGGER_TARGET, "Could not list bluetooth adapters: {e}");
        ConnectionError::ManagerUnavailable(e.to_string())
    })?;

    adapters.into_iter().next().ok_or_else(|| {
        log::error!(target: &CONTEXT_LOGGER_TARGET, "No bluetooth adapter found.");
        ConnectionError::NoAdapter
    })
}

async fn has_service(peripheral: &Peripheral, service_uuid: &Uuid) -> bool {
    match peripheral.properties().await {
        Ok(props) => {
            if let Some(p) = props {
                log::info!(target: &CONTEXT_LOGGER_TARGET, "Device: {:?}", p.local_name.unwrap_or(String::from("unknown")),);
                p.services.into_iter().any(|s| s == *service_uuid)
            } else {
                false
            }
        }
        Err(e) => {
            log::warn!(
                target: &CONTEXT_LOGGER_TARGET,
                "Failed to get properties for peripheral {}, reason: {}",
                peripheral.address(),
                e
            );
            false
        }
    }
}

/**
 * The service data a peripheral advertised so far, empty if it can't be read.
 */
async fn advertised_service_data(
    central: &Mutex<Adapter>,
    id: &PeripheralId,
) -> HashMap<Uuid, Vec<u8>> {
    let peripheral = match central.lock().await.peripheral(id).await {
        Ok(peripheral) => peripheral,
        Err(e) => {
            log::debug!(target: &CONTEXT_LOGGER_TARGET, "No peripheral for advertisement: {e}");
            return HashMap::new();
        }
    };

    match peripheral.properties().await {
        Ok(Some(properties)) => properties.service_data,
        Ok(None) => HashMap::new(),
        Err(e) => {
            log::debug!(target: &CONTEXT_LOGGER_TARGET, "No properties for peripheral {id:?}: {e}");
            HashMap::new()
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInfo {
    pub id: PeripheralId,
    pub services: Vec<Uuid>,
    pub service_data: HashMap<Uuid, Vec<u8>>,
}

/**
 * Thread-safe context for a bluetooth connection.
 * Contains the bluetooth device manager and the central adapter
 * for peripherals. Optionally contains a fitness machine service,
 * if a peripheral with this service was found.
 */
#[derive(Debug, Clone)]
pub struct DeviceContext {
    manager: Manager,
    pub central: Arc<Mutex<Adapter>>,

    is_scanning: Arc<RwLock<bool>>,
    service_data_subs: Arc<Mutex<HashMap<String, Sender<DeviceInfo>>>>,
    event_token: Arc<RwLock<CancellationToken>>,
}

impl DeviceContext {
    fn new(manager: Manager, central: Adapter) -> DeviceContext {
        DeviceContext {
            manager,
            central: Arc::new(Mutex::new(central)),
            is_scanning: Arc::new(RwLock::new(false)),
            service_data_subs: Arc::new(Mutex::new(HashMap::new())),
            event_token: Arc::new(RwLock::new(CancellationToken::new())),
        }
    }

    /**
     * Start scanning for devices.
     */
    pub async fn start_scan(&self) -> Result<(), ConnectionError> {
        let is_scanning = self.is_scanning.read().await;
        if *is_scanning {
            log::debug!(target: &CONTEXT_LOGGER_TARGET, "Already scanning, exiting early");
            return Ok(());
        }
        drop(is_scanning);

        let central = match self.central.try_lock() {
            Ok(c) => c,
            Err(_) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Could not get lock");
                return Err(ConnectionError::StartScanFailed);
            }
        };

        match central.start_scan(ScanFilter::default()).await {
            Ok(_) => {
                log::debug!(target: &CONTEXT_LOGGER_TARGET, "Central adapter started scanning");
                let mut is_scanning = self.is_scanning.write().await;
                *is_scanning = true;
                drop(is_scanning);
                Ok(())
            }
            Err(e) => {
                drop(central);
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Starting the scan failed: {e}");
                Err(ConnectionError::StartScanFailed)
            }
        }
    }

    /**
     * Stop scanning for devices.
     */
    pub async fn stop_scan(&self) -> Result<(), ConnectionError> {
        let is_scanning = self.is_scanning.read().await;
        if !*is_scanning {
            return Ok(());
        }
        drop(is_scanning);

        let central = self.central.lock().await;

        match central.stop_scan().await {
            Ok(_) => {
                log::debug!(target: &CONTEXT_LOGGER_TARGET, "Central adapter stopped scanning.");
                let mut is_scanning = self.is_scanning.write().await;
                *is_scanning = false;
                drop(is_scanning);
                Ok(())
            }
            Err(e) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Stopping the scan failed: {e}");
                Err(ConnectionError::StopScanFailed)
            }
        }
    }

    /**
     * Get a list of available devices. The elements in this list can change.
     * TODO: dont sleep
     */
    pub async fn get_devices(&self) -> Result<Vec<Peripheral>, ConnectionError> {
        match self.start_scan().await {
            Ok(_) => {
                time::sleep(Duration::from_secs(8)).await;
                // Locked only now: `start_scan` needs the same lock.
                let central = self.central.lock().await;
                match central.peripherals().await {
                    Ok(peripherals) => {
                        log::info!(target: &CONTEXT_LOGGER_TARGET, "Found peripherals: {:?}", peripherals.len());
                        Ok(peripherals)
                    }
                    Err(_) => {
                        log::warn!(target: &CONTEXT_LOGGER_TARGET, "Getting peripherals failed.");
                        Err(ConnectionError::GettingPeripheralsFailed)
                    }
                }
            }
            Err(e) => Err(e),
        }
    }

    /**
     * Get a list of available devices that have a given service.
     */
    pub async fn find_devices_with_service(
        &self,
        service_uuid: &Uuid,
    ) -> Result<Vec<Peripheral>, ConnectionError> {
        match self.get_devices().await {
            Ok(devices) => {
                let mut d = vec![];
                let mut stream = stream::iter(devices.into_iter());
                while let Some(p) = stream.next().await {
                    if has_service(&p, service_uuid).await {
                        d.push(p);
                    }
                }

                Ok(d)
            }
            Err(e) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Failed to find devices, reason: {:?}", e);
                Err(ConnectionError::Unknown(String::from(
                    "Failed to find devices",
                )))
            }
        }
    }

    /**
     * Connect to a device using its local name
     */
    pub async fn try_connect_to_device_by_name(
        &self,
        device_name: &String,
    ) -> Result<Peripheral, ConnectionError> {
        let central = self.central.lock().await;
        let devices = match central.peripherals().await {
            Ok(d) => d,
            Err(_) => {
                return Err(ConnectionError::Unknown(String::from(
                    "Failed to find devices",
                )));
            }
        };

        for p in devices {
            let local_name = match p.properties().await {
                Ok(Some(props)) => props.local_name,
                Ok(None) => None,
                Err(e) => {
                    log::debug!(target: &CONTEXT_LOGGER_TARGET, "Skipping peripheral {}, no properties: {e}", p.address());
                    None
                }
            };

            if local_name.is_some_and(|name| name.eq_ignore_ascii_case(device_name)) {
                match p.connect().await {
                    Ok(_) => {
                        log::info!(target: &CONTEXT_LOGGER_TARGET, "Connected to device {device_name}");
                        return Ok(p);
                    }
                    Err(e) => {
                        log::warn!(target: &CONTEXT_LOGGER_TARGET, "Failed to connect to device {device_name}, reason: {:?}", e);
                        return Err(ConnectionError::DeviceConnectionFailed);
                    }
                }
            }
        }

        Err(ConnectionError::DeviceNotFound)
    }

    /**
     * Add a listener for the events received by the DeviceContext
     */
    pub async fn add_event_listener(&self, source: String, listener: Sender<DeviceInfo>) {
        let mut subs = self.service_data_subs.lock().await;
        subs.insert(source, listener);
    }

    /**
     * Starts a thread listening to the CentralEvents of the Adapter
     */
    pub async fn start_event_listener(&self) -> Result<(), ConnectionError> {
        log::debug!(target: &CONTEXT_LOGGER_TARGET, "Start listening to events");

        let new_token = CancellationToken::new();
        let t = new_token.child_token();

        let mut current_token = self.event_token.write().await;
        *current_token = new_token;
        drop(current_token);

        let subs = self.service_data_subs.lock().await;
        let consumers: Vec<Sender<DeviceInfo>> = subs.clone().into_values().collect();
        drop(subs);

        let central = match self.central.try_lock() {
            Ok(c) => c,
            Err(_) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Could not get lock");
                return Err(ConnectionError::Unknown(String::from(
                    "The Bluetooth adapter is busy.",
                )));
            }
        };

        log::debug!(target: &CONTEXT_LOGGER_TARGET, "Got central");
        let mut events = central
            .events()
            .await
            .map_err(|e| ConnectionError::Unknown(e.to_string()))?;
        drop(central);

        if let Err(e) = self.start_scan().await {
            log::error!(target: &CONTEXT_LOGGER_TARGET, "Could not start scanning {:?}", e);
            return Err(e);
        }

        let central = Arc::clone(&self.central);
        tokio::spawn(async move {
            while let Some(event) = events.next().await {
                if t.is_cancelled() {
                    log::debug!(target: &CONTEXT_LOGGER_TARGET, "Stop listening for events");
                    break;
                }

                match event {
                    CentralEvent::DeviceDiscovered(id) => {
                        let central = central.lock().await;

                        let peripheral = match central.peripheral(&id).await {
                            Ok(peripheral) => peripheral,
                            Err(e) => {
                                log::warn!(
                                    "Unable to retrieve peripheral data for discovered device: {}",
                                    e
                                );
                                continue;
                            }
                        };

                        let properties = match peripheral.properties().await {
                            Ok(properties) => match properties {
                                Some(properties) => properties,
                                None => continue,
                            },
                            Err(e) => {
                                log::warn!("Unable to get properties of peripheral {}", e);
                                continue;
                            }
                        };

                        let info = DeviceInfo {
                            id,
                            services: properties.services,
                            service_data: properties.service_data,
                        };
                        for c in consumers.clone() {
                            let _ = c.send(info.clone()).await;
                        }
                    }
                    CentralEvent::ServicesAdvertisement { id, services } => {
                        let service_data = advertised_service_data(&central, &id).await;
                        let info = DeviceInfo {
                            id,
                            services,
                            service_data,
                        };
                        for c in consumers.clone() {
                            let _ = c.send(info.clone()).await;
                        }
                    }
                    _ => {}
                }
            }
        });

        Ok(())
    }

    pub async fn stop_event_listener(&self) {
        let token = self.event_token.write().await;
        token.cancel();
        drop(token);

        if let Err(e) = self.stop_scan().await {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Could not stop scanning: {e}");
        }
    }
}
