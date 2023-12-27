use btleplug::api::{Central, Peripheral as _, Service, Characteristic, CharPropFlags};
use btleplug::platform::{Peripheral, Adapter}; 
use std::error::Error;
use std::sync::{Arc, Mutex, RwLock};
use serde::Serialize;
use uuid::Uuid;

use crate::bluetooth::context::SubscriptionFailure;
use crate::bluetooth::utils::get_peripheral_name;

use super::uuids::{FITNESS_MACHINE_SERVICE_UUID, FMC_INDOOR_BIKE_DATA_UUID, FMC_STATUS_UUID};

#[derive(Clone, Serialize)]
pub enum TrainingSessionStatus {
    RFU = 0,
    READY,
    RUNNING,
    PAUSED,
    STOPPED
}

pub async fn find_fitness_machine_service(central: &Adapter) -> Option<FitnessMachineService> {
    for p in central.peripherals().await.unwrap() {
        let Ok(_) = p.discover_services().await else {
            let device_name = match get_peripheral_name(p).await {
                Some(name) => name,
                None => String::from("unknown")
            };

            log::warn!("Could not discover services for peripheral '{device_name}'.");
            continue;
        };

        for s in p.services() {
            if s.uuid == FITNESS_MACHINE_SERVICE_UUID {
                return Some(FitnessMachineService::new(p, s));
            }
        }
    }

    None
}

pub struct FitnessMachineService {
    peripheral: Arc<Mutex<Peripheral>>,
    service: Arc<Mutex<Service>>,
    has_control: Arc<RwLock<bool>>,
    subscriptions: Arc<Mutex<Vec<Uuid>>>
}

impl FitnessMachineService {
    pub fn new(peripheral: Peripheral, service: Service) -> FitnessMachineService {
        FitnessMachineService {
            peripheral: Arc::new(Mutex::new(peripheral)),
            service: Arc::new(Mutex::new(service)),
            has_control: Arc::new(RwLock::new(false)),
            subscriptions: Arc::new(Mutex::new(Vec::new()))
        }
    }

    pub async fn subscribe(self, characteristic: &Characteristic) -> Result<(), SubscriptionFailure> {
        if characteristic.uuid != FMC_INDOOR_BIKE_DATA_UUID 
        || characteristic.uuid != FMC_STATUS_UUID {
            return Err(SubscriptionFailure::UnsupportedCharacteristic);
        }

        if !characteristic.properties.contains(CharPropFlags::NOTIFY) {
            return Err(SubscriptionFailure::NotifyPropMissing);
        }

        let peripheral_lock = self.peripheral.lock().unwrap();
        let sub_result = match peripheral_lock.subscribe(characteristic).await {
            Ok(s) => {
                self.subscriptions.lock().unwrap().push(characteristic.uuid);
                Ok(s)
            },
            Err(e) => {
                log::error!("Could not subscribe to {}, reason: {e}", characteristic.uuid);
                Err(SubscriptionFailure::UnkownFailure)
            }
        };

        sub_result
    }

    pub async fn unsubscribe(self, characteristic: &Characteristic) -> Result<(), Box<dyn Error>> {
        let mut subs_lock = self.subscriptions.lock().unwrap();
        
        if subs_lock.contains(&characteristic.uuid) {
            let index = subs_lock.iter().position(|x| *x == characteristic.uuid).unwrap();
            subs_lock.remove(index);
            self.peripheral.lock().unwrap().unsubscribe(characteristic).await?;
        }

        Ok(())
    }
}