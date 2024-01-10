use btleplug::api::{ Manager as _, ScanFilter, Central, Peripheral as ApiPeripheral };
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

    match central.start_scan(ScanFilter::default()).await {
        Ok(_) => {
            log::debug!(target: &CONTEXT_LOGGER_TARGET, "Started scanning.");
        }
        Err(e) => {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Starting the scan failed: {e}");
            return Ok(DeviceContext::new(manager, central, None));
        }
    }

    let fms = find_fitness_machine_service(&central).await;

    Ok(DeviceContext::new(manager, central, fms))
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
    central: Arc<Mutex<Adapter>>,

    is_scanning: Arc<RwLock<bool>>,

    pub fitness_machine_service: Arc<Mutex<Option<FitnessMachineService>>>,
}

async fn get_central(manager: &Manager) -> Adapter {
    let adapters = manager.adapters().await.unwrap();
    adapters.into_iter().nth(0).unwrap()
}

async fn has_service(peripheral: &Peripheral, service_uuid: &Uuid) -> bool {
    match peripheral.properties().await {
        Ok(props) => {
            if let Some(p) = props {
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

impl DeviceContext {
    fn new(
        manager: Manager,
        central: Adapter,
        fms: Option<FitnessMachineService>
    ) -> DeviceContext {
        DeviceContext {
            manager: Arc::new(Mutex::new(manager)),
            central: Arc::new(Mutex::new(central)),
            fitness_machine_service: Arc::new(Mutex::new(fms)),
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
        match central.peripherals().await {
            Ok(peripherals) => {
                log::info!(target: &CONTEXT_LOGGER_TARGET, "Found peripherals.");
                return Ok(peripherals);
            },
            Err(_) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Getting peripherals failed.");
                return Err(ConnectionFailure::GettingPeripheralsFailed)
            },
        }
    }

    /**
     * Get a list of available devices that have a given service.
     */
    pub async fn find_devices_with_service(&self, service_uuid: &Uuid) -> Result<Vec<Peripheral>, ConnectionFailure>{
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

}
