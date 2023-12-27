use btleplug::api::{Manager as _, ScanFilter, Central};
use btleplug::platform::{Adapter, Manager};
use std::error::Error;
use std::sync::Mutex;

use super::fms::fitness_machine_service::{FitnessMachineService, find_fitness_machine_service};

pub enum SubscriptionFailure {
    UnkownFailure,
    NotifyPropMissing, // chracteristic does not have notify property
    UnsupportedCharacteristic, // subscription not supported
}

/**
 * Thread-safe context for bluetooth connections.
 */
pub struct DeviceContext {
    manager: Mutex<Manager>,
    central: Mutex<Adapter>,

    fitness_machine_service: Mutex<Option<FitnessMachineService>>
}


impl DeviceContext {
    fn new(manager: Manager, central: Adapter, fms: Option<FitnessMachineService>) -> DeviceContext {
        DeviceContext {
            manager: Mutex::new(manager),
            central: Mutex::new(central),
            fitness_machine_service: Mutex::new(fms)
        }
    }
}

async fn get_central(manager: &Manager) -> Adapter {
    let adapters = manager.adapters().await.unwrap();
    adapters.into_iter().nth(0).unwrap()
}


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
        Ok(_) => (),
        Err(e) => {
            log::warn!("Starting the scan failed: {e}");
            return Ok(DeviceContext::new(manager, central, None));
        }
    };

    let fms = find_fitness_machine_service(&central).await;

    Ok(DeviceContext::new(manager, central, fms))
}