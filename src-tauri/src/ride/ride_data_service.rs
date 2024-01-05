use std::{sync::Arc, collections::HashMap, process::Output};

use async_trait::async_trait;
use enum_iterator::Sequence;
use enum_map::{EnumMap, Enum};
use futures::{FutureExt, Future, future};
use serde::{Serialize, de};
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use crate::{bluetooth::{context::DeviceContext, fms::{uuids::FMC_INDOOR_BIKE_DATA_UUID, indoor_bike_data::IndoorBikeData}}, shared::pub_sub::Publisher};


static LOGGER_TARGET: &str = "RideDataProvider";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RideData {
    speed: u16,
    power: u16,
    cadence: u16,
    resistance: u8,
    distance: u32,
    inclination: u8,
    timestamp: u128
}

pub enum RideDataProviderError {
    Unknown(String),
    InitializationFailure
}

pub type RideDataSubscriber = fn(RideData);


#[derive(Debug, Clone)]
pub struct RideDataProvider {
    devices: Arc<Mutex<DeviceContext>>,
    listeners: Arc<Mutex<Vec<RideDataSubscriber>>>,
    is_initialized: Arc<RwLock<bool>>,
    token: Arc<RwLock<Option<CancellationToken>>>,
}

#[async_trait]
impl Publisher<RideData> for RideDataProvider {
    type Subscriber = RideDataSubscriber;
    
    async fn subscribe(&self, subscriber: Self::Subscriber) {
        let mut listeners = self.listeners.lock().await;
        if listeners.contains(&subscriber) {
            return;
        }

        listeners.push(subscriber);
    }

    async fn unsubscribe(&self, subscriber: Self::Subscriber) {
        let mut listeners = self.listeners.lock().await;

        if !listeners.contains(&subscriber) {
            return;
        }

        let index = listeners.iter().position(|l| *l == subscriber);
        if index.is_some() {
            listeners.remove(index.unwrap());
        }
    }

    fn notify(&self, data: RideData) {
        let listeners = self.listeners.blocking_lock();
        listeners.iter().for_each(|l| l(data.clone()));
    }
}

impl RideDataProvider {
    fn new(devices: Arc<Mutex<DeviceContext>>) -> RideDataProvider {
        RideDataProvider {
            devices,
            listeners: Arc::new(Mutex::new(Vec::with_capacity(10))),
            is_initialized: Arc::new(RwLock::new(false)),
            token: Arc::new(RwLock::new(None))
        }
    }

    pub async fn intialize(&self) -> Result<(), RideDataProviderError> {
        let devices = self.devices.lock().await;
        let fms = devices.fitness_machine_service.lock().await;

        let Some(fitness_machine) = fms.as_ref() else {
            log::error!(target: &LOGGER_TARGET, "Fitness machine service not found");
            return Err(RideDataProviderError::InitializationFailure);
        };

        fitness_machine.connect().await.unwrap();
        let Ok(_) = fitness_machine.subscribe(FMC_INDOOR_BIKE_DATA_UUID).await else {
            log::error!(target: &LOGGER_TARGET, "Could not subscribe to indoor bike data");
            return Err(RideDataProviderError::InitializationFailure);
        };
    
        let mut is_initialized = self.is_initialized.write().await;
        *is_initialized = true;
        Ok(())
    }

    pub async fn start_stream(&'static self) {
        let token = self.token.read().await;
        let listeners = self.listeners.lock().await;
        let is_initalized = self.is_initialized.read().await;

        if token.is_some() || listeners.is_empty() || !*is_initalized {
            log::error!(target: &LOGGER_TARGET, "Could not start data stream.");
            return;
        }

        drop(is_initalized);
        drop(listeners);
        drop(token);

        let mut token = self.token.write().await;
        *token = Some(CancellationToken::new());
        drop(token);

        let devices = self.devices.lock().await;
        
        let fms_opt = devices.fitness_machine_service.lock().await;
        let fms = fms_opt.as_ref().unwrap();

        let token_lock = self.token.read().await;
        let token = token_lock.as_ref().unwrap();

        let fms_data_handler = move |data: IndoorBikeData| {
                let ride_data = RideData {
                    distance: 0,
                    power: data.power,
                    speed: data.speed,
                    cadence: data.cadence,
                    resistance: data.resistance,
                    inclination: 0,
                    timestamp: 0
                };
                
                self.notify(ride_data.clone());
        };
        
        match fms.get_indoor_bike_data(fms_data_handler, token.child_token()).await {
            Ok(_) => {
                log::info!(target: &LOGGER_TARGET, "Started data streaming.");
            },
            Err(_) => {
                log::error!(target: &LOGGER_TARGET, "Could not start data streaming.");
            }
        };
    }

    pub async fn stop_stream(&self) {
        let mut token = self.token.write().await;
        if token.is_none() {
            return;
        }
        
        let t = token.as_ref().unwrap();
        t.cancel();

        *token = None;
    }

    async fn handle(&'static self, data: IndoorBikeData) {

    }

}