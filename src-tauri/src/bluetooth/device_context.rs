use btleplug::api::{ Central, CentralEvent, Manager as _, Peripheral as ApiPeripheral, ScanFilter };
use btleplug::platform::{ Adapter, Manager, Peripheral };
use futures::{stream, StreamExt};
use tauri::AppHandle;
use uuid::Uuid;
use std::error::Error;
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};

use crate::ride::ride_data::RideData;

use super::connectivity::ConnectionFailure;
use super::fms::fitness_machine_service::{ FitnessMachineService, find_fitness_machine_service };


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

/**
 * Thread-safe context for a bluetooth connection.
 * Contains the bluetooth device manager and the central adapter
 * for peripherals. Optionally contains a fitness machine service,
 * if a peripheral with this service was found. 
 */
#[derive(Debug, Clone)]
pub struct DeviceContext {
    manager: Arc<Mutex<Manager>>,
    pub central: Arc<Mutex<Adapter>>,

    is_scanning: Arc<RwLock<bool>>,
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
        },
        Err(e) => {
            log::warn!(
                target: &CONTEXT_LOGGER_TARGET, 
                "Failed to get properties for peripheral {}, reason: {}",
                peripheral.address(),
                e.to_string()
            );
            return false;
        },
    }
    
}

/**
 * TODO move fms to RideDataController
 * TODO store devices in list/map
 * TODO subscribe to 
 */
impl DeviceContext {
    fn new(
        manager: Manager,
        central: Adapter
    ) -> DeviceContext {
        DeviceContext {
            manager: Arc::new(Mutex::new(manager)),
            central: Arc::new(Mutex::new(central)),
            is_scanning: Arc::new(RwLock::new(false))
        }
    }

    /**
     * Start scanning for devices.
     */
    pub async fn start_scan(&self) -> Result<(), ConnectionFailure> {
        let is_scanning = self.is_scanning.read().await;
        if *is_scanning {
            return Ok(());
        }
        drop(is_scanning);

        let manager = self.manager.lock().await;
        let central = get_central(&manager).await;

        match central.start_scan(ScanFilter::default()).await {
            Ok(_) => {
                log::debug!(target: &CONTEXT_LOGGER_TARGET, "Central adapter started scanning.");
                let mut is_scanning = self.is_scanning.write().await;
                *is_scanning = true;
                drop(is_scanning);
                return Ok(());
            }
            Err(e) => {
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

        let manager = self.manager.lock().await;
        let central = get_central(&manager).await;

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
     * Todo: Add functionality to subscribe to added/removed elements
     */
    pub async fn get_devices(&self) -> Result<Vec<Peripheral>, ConnectionFailure> {
        let central = self.central.lock().await;

        match self.start_scan().await {
            Ok(_) => {
                match central.peripherals().await {
                    Ok(peripherals) => {
                        log::info!(target: &CONTEXT_LOGGER_TARGET, "Found peripherals: {:?}", peripherals.len());
                        return Ok(peripherals);
                    },
                    Err(_) => {
                        log::warn!(target: &CONTEXT_LOGGER_TARGET, "Getting peripherals failed.");
                        return Err(ConnectionFailure::GettingPeripheralsFailed)
                    },
                }
            }
            Err(_) => {
                return Err(ConnectionFailure::GettingPeripheralsFailed)
            },
        }
        
    }

    /**
     * Get a list of available devices that have a given service.
     */
    pub async fn find_devices_with_service(&self, service_uuid: &Uuid) -> Result<Vec<Peripheral>, ConnectionFailure> {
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
            }, 
            Err(e) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Failed to find devices, reason: {:?}", e);
                return Err(ConnectionFailure::UnkownFailure(String::from("Failed to find devices")));
            }
        }
    }

    /**
     * Connect to a device using its local name
     */
    pub async fn try_connect_to_device_by_name(&self, device_name: &String) -> Result<Peripheral, ConnectionFailure> {
        match self.get_devices().await {
            Ok(devices) => {
                for p in devices {
                    if p.properties()
                        .await
                        .unwrap()
                        .unwrap()
                        .local_name
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case(&device_name)) {
                            match p.connect().await {
                                Ok(_) => {
                                    log::info!(target: &CONTEXT_LOGGER_TARGET, "Connected to device {device_name}");
                                    return Ok(p);
                                },
                                Err(e) => {
                                    log::warn!(target: &CONTEXT_LOGGER_TARGET, "Failed to connect to device {device_name}, reason: {:?}", e);
                                    return Err(ConnectionFailure::DeviceConnectionFailed);
                                },
                            }
                        }
                }
                return Err(ConnectionFailure::DeviceNotFound);
            }, 
            Err(e) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Failed to find devices, reason: {:?}", e);
                return Err(ConnectionFailure::UnkownFailure(String::from("Failed to find devices")));
            }
        }
    }

    // pub async fn subscribe_to_event(&self, event: CentralEvent, consumer: ) -> Result<(), ConnectionFailure> {}
}
