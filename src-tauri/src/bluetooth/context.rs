use btleplug::api::{Manager as _, ScanFilter, Central};
use btleplug::platform::{Adapter, Manager, Peripheral};
use std::error::Error;
use std::sync::{Mutex, RwLock};

use super::fms::fitness_machine_service::FitnessMachineService;


/**
 * Thread-safe context for bluetooth connections.
 */
pub struct DeviceContext {
    manager: Mutex<Manager>,
    central: Mutex<Central>,

    fitness_machine_service: RwLock<Mutex<FitnessMachineService>>
}

lazy_static! {
    pub static ref DEVICE_CONTEXT: RwLock<Option<DeviceContext>> = Default::default();
}


async fn get_central(manager: &Manager) -> Adapter {
    let adapters = manager.adapters().await.unwrap();
    adapters.into_iter().nth(0).unwrap()
}

pub async fn try_create_context() -> Result<DeviceContext, Box<dyn Error>> {
    let manager = Manager::new().await?;
    let central = get_central(&manager).await;

    central.start_scan(ScanFilter::default()).await.expect("Already scanning...");

}