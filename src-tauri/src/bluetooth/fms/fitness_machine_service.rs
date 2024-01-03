use btleplug::api::{Central, Peripheral as _, Service, CharPropFlags};
use btleplug::platform::{Peripheral, Adapter};
use futures::StreamExt; 
use std::error::Error;
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;
use serde::Serialize;
use uuid::Uuid;

use crate::bluetooth::connectivity::{SubscriptionFailure, ConnectionFailure};
use crate::bluetooth::utils::get_peripheral_name;

use super::indoor_bike_data::{IndoorBikeData, parse_indoor_bike_data};
use super::uuids::{FITNESS_MACHINE_SERVICE_UUID, FMC_INDOOR_BIKE_DATA_UUID, FMC_STATUS_UUID};

#[derive(Clone, Serialize, Debug)]
pub enum TrainingSessionStatus {
    RFU = 0,
    READY,
    RUNNING,
    PAUSED,
    STOPPED
}


pub async fn find_fitness_machine_service(central: &Adapter) -> Option<FitnessMachineService> {
    log::debug!(target: &FMS_LOGGER_TARGET, "Looking for fms...");

    for p in central.peripherals().await.unwrap() {
        log::debug!(target: &FMS_LOGGER_TARGET, "Connecting to peripheral..");

        let Ok(_) = p.connect().await else {
            log::error!(target: &FMS_LOGGER_TARGET, "Could not connect to peripheral {}. Skipping...", p.id());
            continue;
        };

        let Ok(_) = p.discover_services().await else {
            let device_name = match get_peripheral_name(p).await {
                Some(name) => name,
                None => String::from("unknown")
            };

            log::debug!("Could not discover services for peripheral '{device_name}'.");
            continue;
        };

        for s in p.services() {
            log::debug!(target: &FMS_LOGGER_TARGET, "Checking services...");
            if s.uuid == FITNESS_MACHINE_SERVICE_UUID {
                log::debug!(target: &FMS_LOGGER_TARGET, "Found FMS service");
                return Some(FitnessMachineService::new(p, s));
            }
        }

        let Ok(_) = p.disconnect().await else {
            log::error!(target: &FMS_LOGGER_TARGET, "Could not disconnect from peripheral");
            continue;
        };
    }

    None
}

static FMS_LOGGER_TARGET: &str = "FMS";

pub struct FitnessMachineService {
    peripheral: Mutex<Peripheral>,
    service: Mutex<Service>,
    has_control: RwLock<bool>,
    subscriptions: Mutex<Vec<Uuid>>
}


impl FitnessMachineService {
    pub fn new(peripheral: Peripheral, service: Service) -> FitnessMachineService {
        FitnessMachineService {
            peripheral: Mutex::new(peripheral),
            service: Mutex::new(service),
            has_control: RwLock::new(false),
            subscriptions: Mutex::new(Vec::new())
        }
    }

    pub async fn connect(&self) -> Result<(), ConnectionFailure> {
        let p = self.peripheral.lock().await;
        let is_connected = p.is_connected().await;

        if is_connected.ok().unwrap() {
            log::info!(target: &FMS_LOGGER_TARGET, "Device already connected.");
            return Ok(());
        }

        match p.connect().await {
            Ok(_) => Ok(()),
            Err(e) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not connect to peripheral {}. Error: {e}", p.id());
                Err(ConnectionFailure::UnkownFailure(e.to_string()))
            }
        }
    }

    pub async fn disconnect(&self) -> Result<(), ConnectionFailure> {
        let p = self.peripheral.lock().await;
        let is_connected = p.is_connected().await;
        if !is_connected.ok().unwrap() {
            log::info!(target: &FMS_LOGGER_TARGET, "Device not connected.");
            return Ok(());
        }

        match p.disconnect().await {
            Ok(_) => Ok(()),
            Err(e) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not disconnect from peripheral {}. Error: {e}", p.id());
                Err(ConnectionFailure::UnkownFailure(e.to_string()))
            }
        }
    }

    pub async fn subscribe(&self, uuid: Uuid) -> Result<(), SubscriptionFailure> {
        if uuid != FMC_INDOOR_BIKE_DATA_UUID || uuid != FMC_STATUS_UUID {
            log::info!(
                target: &FMS_LOGGER_TARGET, 
                "Subscriping to unsupported characteristic {} not allowed.", uuid
            );

            return Err(SubscriptionFailure::UnsupportedCharacteristic);
        }

        let s = self.service.lock().await;
        let characteristic = s.characteristics.iter().find(|c| c.uuid == uuid).unwrap();

        if !characteristic.properties.contains(CharPropFlags::NOTIFY) {
            log::info!(
                target: &FMS_LOGGER_TARGET, "Characteristic {} does not support notify", uuid
            );
            return Err(SubscriptionFailure::NotifyPropMissing);
        }

        let peripheral_lock = self.peripheral.lock().await;
        let sub_result = match peripheral_lock.subscribe(characteristic).await {
            Ok(s) => {
                self.subscriptions.lock().await.push(characteristic.uuid);
                Ok(s)
            },
            Err(e) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not subscribe to {}, reason: {e}", characteristic.uuid);
                Err(SubscriptionFailure::UnkownFailure(e.to_string()))
            }
        };

        sub_result
    }

    pub async fn unsubscribe(&self, uuid: Uuid) -> Result<(), Box<dyn Error>> {
        let mut subs_lock = self.subscriptions.lock().await;

        if subs_lock.contains(&uuid) {
            let s = self.service.lock().await;
            let characteristic = s.characteristics.iter().find(|c| c.uuid == uuid).unwrap();
            self.peripheral.lock().await.unsubscribe(characteristic).await?;

            let index = subs_lock.iter().position(|x| *x == characteristic.uuid).unwrap();
            subs_lock.remove(index);
        }

        Ok(())
    }

    pub async fn get_indoor_bike_data<F: Fn(IndoorBikeData) + Send + Sync + 'static>(
        &self, handler: F, token: CancellationToken
    ) -> Result<(), String> {
        let subs = self.subscriptions.lock().await;
        if !subs.contains(&FMC_INDOOR_BIKE_DATA_UUID) {
            match self.subscribe(FMC_INDOOR_BIKE_DATA_UUID).await {
                Ok(_) => { 
                    log::trace!(target: &FMS_LOGGER_TARGET, "Successfully subscribed to IBD characteristic.");
                },
                Err(e) => {
                    log::error!(
                        "Failed to subscribe to IBD characteristic. Cannot add hanlder. Error: {:?}", e
                    );

                    return Err(String::from(""));
                }
            }
        }

        let p = self.peripheral.lock().await;
        let Ok(mut data_stream) = p.notifications().await else {
            log::error!("Could not get IBD notifications");
            return Err(String::from(""));
        }; 

        drop(p);

        tokio::spawn(async move {
            while let Some(notification) = data_stream.next().await {
                if token.is_cancelled() {
                    break;
                }
                
                let parsed = parse_indoor_bike_data(notification.value);
                handler(parsed);
            }
        });

        Ok(())

    }
}