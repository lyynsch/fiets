use btleplug::api::{ Manager as _, ScanFilter, Central };
use btleplug::platform::{ Adapter, Manager };
use tauri::AppHandle;
use std::error::Error;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::ride::ride_data::RideData;

use super::fms::fitness_machine_service::{ FitnessMachineService, find_fitness_machine_service };

pub async fn try_create_context() -> Result<DeviceContext, Box<dyn Error>> {
    log::debug!("Creating bluetooth context.");

    let manager = match Manager::new().await {
        Ok(manager) => manager,
        Err(e) => {
            log::error!("Could not create bluetooth manager: {e}");
            panic!("Could not create bluetooth manager.")
        }
    };

    let central = get_central(&manager).await;

    match central.start_scan(ScanFilter::default()).await {
        Ok(_) => {
            log::debug!("Central start scanning.");
        }
        Err(e) => {
            log::warn!("Starting the scan failed: {e}");
            return Ok(DeviceContext::new(manager, central, None));
        }
    }

    let fms = find_fitness_machine_service(&central).await;

    Ok(DeviceContext::new(manager, central, fms))
}

/**
 * Thread-safe context for bluetooth connections.
 */

#[derive(Debug, Clone)]
pub struct DeviceContext {
    manager: Arc<Mutex<Manager>>,
    central: Arc<Mutex<Adapter>>,

    pub fitness_machine_service: Arc<Mutex<Option<FitnessMachineService>>>,
}

async fn get_central(manager: &Manager) -> Adapter {
    let adapters = manager.adapters().await.unwrap();
    adapters.into_iter().nth(0).unwrap()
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
        }
    }
}
