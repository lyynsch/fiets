use btleplug::api::{
    BDAddr, Central, CentralEvent, Manager as _, Peripheral as ApiPeripheral, ScanFilter,
};
use btleplug::platform::{Adapter, Manager, Peripheral, PeripheralId};
use futures::{stream, StreamExt};
use serde::ser::{Serialize, SerializeStruct, Serializer};
use std::collections::{HashMap, HashSet};
use std::error::Error;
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

use crate::ride::ride_data::RideData;

use super::connectivity::ConnectionFailure;

static CONTEXT_LOGGER_TARGET: &str = "DeviceContext";

/**
 * Try creating a device context with a bluetooth manager, central and an optional
 * fitness machine service. When no bluetooth manager could be created, an error is thrown.
 * If no fitness machinn service can be found, the fitness machine property is None.
 *
 */
pub async fn try_create_context() -> Result<DeviceContext, Box<dyn Error>> {
    log::debug!(target: &CONTEXT_LOGGER_TARGET, "Creating bluetooth context.");

    let manager = match Manager::new().await {
        Ok(manager) => manager,
        Err(e) => {
            log::error!(target: &CONTEXT_LOGGER_TARGET, "Could not create bluetooth manager: {e}");
            panic!("Could not create bluetooth manager.")
        }
    };

    let central = get_central(&manager).await;

    Ok(DeviceContext::new(manager, central))
}

async fn get_central(manager: &Manager) -> Adapter {
    let adapters = manager.adapters().await.unwrap();
    adapters.into_iter().nth(0).unwrap()
}

async fn has_service(peripheral: &Peripheral, service_uuid: &Uuid) -> bool {
    match peripheral.properties().await {
        Ok(props) => {
            if let Some(p) = props {
                log::info!(target: &CONTEXT_LOGGER_TARGET, "Device: {:?}", p.local_name.unwrap_or(String::from("unknown")),);
                return p.services.into_iter().any(|s| s == *service_uuid);
            } else {
                return false;
            }
        }
        Err(e) => {
            log::warn!(
                target: &CONTEXT_LOGGER_TARGET,
                "Failed to get properties for peripheral {}, reason: {}",
                peripheral.address(),
                e.to_string()
            );
            return false;
        }
    }
}

#[derive(Debug, Clone, Hash, Eq, PartialEq)]
pub struct DeviceInfo {
    pub id: PeripheralId,
    pub services: Vec<Uuid>,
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
    pub async fn start_scan(&self) -> Result<(), ConnectionFailure> {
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
                return Err(ConnectionFailure::StartScanFailed);
            }
        };

        match central.start_scan(ScanFilter::default()).await {
            Ok(_) => {
                log::debug!(target: &CONTEXT_LOGGER_TARGET, "Central adapter started scanning");
                let mut is_scanning = self.is_scanning.write().await;
                *is_scanning = true;
                drop(is_scanning);
                return Ok(());
            }
            Err(e) => {
                drop(central);
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Starting the scan failed: {e}");
                return Err(ConnectionFailure::StartScanFailed);
            }
        }
    }

    /**
     * Stop scanning for devices.
     */
    pub async fn stop_scan(&self) -> Result<(), ConnectionFailure> {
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
                return Ok(());
            }
            Err(e) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Stopping the scan failed: {e}");
                return Err(ConnectionFailure::StopScanFailed);
            }
        }
    }

    /**
     * Get a list of available devices. The elements in this list can change.
     * TODO: dont sleep
     */
    pub async fn get_devices(&self) -> Result<Vec<Peripheral>, ConnectionFailure> {
        let central = self.central.lock().await;

        match self.start_scan().await {
            Ok(_) => {
                time::sleep(Duration::from_secs(8)).await;
                match central.peripherals().await {
                    Ok(peripherals) => {
                        log::info!(target: &CONTEXT_LOGGER_TARGET, "Found peripherals: {:?}", peripherals.len());
                        return Ok(peripherals);
                    }
                    Err(_) => {
                        log::warn!(target: &CONTEXT_LOGGER_TARGET, "Getting peripherals failed.");
                        return Err(ConnectionFailure::GettingPeripheralsFailed);
                    }
                }
            }
            Err(_) => return Err(ConnectionFailure::GettingPeripheralsFailed),
        }
    }

    /**
     * Get a list of available devices that have a given service.
     */
    pub async fn find_devices_with_service(
        &self,
        service_uuid: &Uuid,
    ) -> Result<Vec<Peripheral>, ConnectionFailure> {
        match self.get_devices().await {
            Ok(devices) => {
                let mut d = vec![];
                let mut stream = stream::iter(devices.into_iter());
                while let Some(p) = stream.next().await {
                    if has_service(&p, &service_uuid).await {
                        d.push(p);
                    }
                }

                return Ok(d);
            }
            Err(e) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Failed to find devices, reason: {:?}", e);
                return Err(ConnectionFailure::UnkownFailure(String::from(
                    "Failed to find devices",
                )));
            }
        }
    }

    /**
     * Connect to a device using its local name
     */
    pub async fn try_connect_to_device_by_name(
        &self,
        device_name: &String,
    ) -> Result<Peripheral, ConnectionFailure> {
        let central = self.central.lock().await;
        let devices = match central.peripherals().await {
            Ok(d) => d,
            Err(_) => {
                return Err(ConnectionFailure::UnkownFailure(String::from(
                    "Failed to find devices",
                )));
            }
        };

        for p in devices {
            if p.properties()
                .await
                .unwrap()
                .unwrap()
                .local_name
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&device_name))
            {
                match p.connect().await {
                    Ok(_) => {
                        log::info!(target: &CONTEXT_LOGGER_TARGET, "Connected to device {device_name}");
                        return Ok(p);
                    }
                    Err(e) => {
                        log::warn!(target: &CONTEXT_LOGGER_TARGET, "Failed to connect to device {device_name}, reason: {:?}", e);
                        return Err(ConnectionFailure::DeviceConnectionFailed);
                    }
                }
            }
        }

        return Err(ConnectionFailure::DeviceNotFound);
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
    pub async fn start_event_listener(&self) -> Result<(), Box<dyn Error>> {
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
                return Err(String::from("Getting lock failed").into());
            }
        };

        log::debug!(target: &CONTEXT_LOGGER_TARGET, "Got central");
        let mut events = central.events().await?;
        drop(central);

        if let Err(e) = self.start_scan().await {
            log::error!(target: &CONTEXT_LOGGER_TARGET, "Could not start scanning {:?}", e);
            return Err(String::from("Scanning for devices failed.").into());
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
                        };
                        for c in consumers.clone() {
                            let _ = c.send(info.clone()).await;
                        }
                    }
                    CentralEvent::ServicesAdvertisement { id, services } => {
                        let info = DeviceInfo { id, services };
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

    pub async fn stop_event_listener(&self) -> Result<(), Box<dyn Error>> {
        let token = self.event_token.write().await;
        token.cancel();
        drop(token);

        let _ = self.stop_scan().await;
        Ok(())
    }
}
