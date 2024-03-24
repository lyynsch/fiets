use std::{ sync::Arc, collections::HashMap, process::Output, error::Error };

use async_trait::async_trait;
use enum_iterator::Sequence;
use enum_map::{ EnumMap, Enum };
use futures::{ FutureExt, Future, future };
use serde::{ Serialize, de };
use tauri::{ AppHandle, Manager };
use tokio::sync::{ Mutex, RwLock };
use tokio_util::sync::CancellationToken;

use crate::bluetooth::{
    device_context::DeviceContext,
    fms::{
        fitness_machine_service::FitnessMachineService, indoor_bike_data::IndoorBikeData, units::{ Cadence, Incline, Power, Resistance, Speed }, uuids::FMC_INDOOR_BIKE_DATA_UUID
    },
};

static LOGGER_TARGET: &str = "RideDataProvider";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RideData {
    speed: Speed,
    power: Power,
    cadence: Cadence,
    resistance: Resistance,
    inclination: Incline,
    distance: u32,
    timestamp: u128,
}

impl RideData {
    pub fn from(bike_data: IndoorBikeData) -> RideData {
        RideData {
            distance: 0,
            power: bike_data.power,
            speed: bike_data.speed,
            cadence: bike_data.cadence,
            resistance: bike_data.resistance,
            inclination: 0,
            timestamp: 0,
        }
    }
}

pub enum RideDataProviderError {
    Unknown(String),
    InitializationFailure,
}

#[derive(Clone)]
pub struct RideDataProvider {
    fitness_machine_service: Arc<Mutex<FitnessMachineService>>,
    handler: Arc<Mutex<AppHandle>>,
    is_initialized: Arc<RwLock<bool>>,
    token: Arc<RwLock<Option<CancellationToken>>>,
}

unsafe impl Send for RideDataProvider {}
unsafe impl Sync for RideDataProvider {}

// TODO hold connected fms in this class
impl RideDataProvider {
    pub fn new(
        fms: Arc<Mutex<FitnessMachineService>>,
        handler: Arc<Mutex<AppHandle>>
    ) -> RideDataProvider {
        RideDataProvider {
            fitness_machine_service: fms,
            handler,
            is_initialized: Arc::new(RwLock::new(false)),
            token: Arc::new(RwLock::new(None)),
        }
    }

    pub async fn intialize(&self) -> Result<(), Box<dyn Error>> {
        let fms = self.fitness_machine_service.lock().await;
        
        fms.connect().await.unwrap();
        let Ok(_) = fms.subscribe(FMC_INDOOR_BIKE_DATA_UUID).await else {
            log::error!(target: &LOGGER_TARGET, "Could not subscribe to indoor bike data");
            panic!(""); // (RideDataProviderError::InitializationFailure);
        };

        let mut is_initialized = self.is_initialized.write().await;
        *is_initialized = true;
        Ok(())
    }

    pub async fn start_stream(&self) {
        let token = self.token.read().await;
        let is_initalized = self.is_initialized.read().await;

        if token.is_some() || !*is_initalized {
            log::error!(target: &LOGGER_TARGET, "Could not start data stream.");
            return;
        }

        drop(is_initalized);
        drop(token);

        let mut token = self.token.write().await;
        *token = Some(CancellationToken::new());
        drop(token);

        let fms = self.fitness_machine_service.lock().await;
        let token_lock = self.token.read().await;
        let token = token_lock.as_ref().unwrap();

        let handler: AppHandle = self.handler.lock().await.clone();

        let fms_data_handler = move |data: IndoorBikeData| {
            let ride_data = RideData::from(data);
            handler.emit_all("indoor_bike_data", ride_data).unwrap()
        };

        match fms.get_indoor_bike_data(fms_data_handler, token.child_token()).await {
            Ok(_) => {
                log::info!(target: &LOGGER_TARGET, "Started data streaming.");
            }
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
}
