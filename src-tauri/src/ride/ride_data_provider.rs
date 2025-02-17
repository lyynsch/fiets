use std::{collections::HashMap, error::Error, process::Output, sync::Arc};

use async_trait::async_trait;
use enum_iterator::Sequence;
use enum_map::{Enum, EnumMap};
use futures::{future, Future, FutureExt, SinkExt};
use serde::{de, Serialize};
use tauri::{AppHandle, Manager};
use tokio::sync::{mpsc::Sender, Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use crate::bluetooth::{
    device_context::DeviceContext,
    fms::{
        fitness_machine_service::FitnessMachineService,
        indoor_bike_data::IndoorBikeData,
        units::{Cadence, Incline, Power, Resistance, Speed},
        uuids::FMC_INDOOR_BIKE_DATA_UUID,
    },
};

use super::ride_data::RideData;

static LOGGER_TARGET: &str = "RideDataProvider";

pub enum RideDataProviderError {
    Unknown(String),
    InitializationFailure,
}

// TODO pass channel to class instead of handler
#[derive(Debug, Clone)]
pub struct RideDataProvider {
    fitness_machine_service: Arc<Mutex<FitnessMachineService>>,
    sender: Arc<Mutex<Sender<RideData>>>,
    is_initialized: Arc<RwLock<bool>>,
    token: Arc<RwLock<Option<CancellationToken>>>,
}

impl RideDataProvider {
    pub fn new(
        fms: Arc<Mutex<FitnessMachineService>>,
        sender: Arc<Mutex<Sender<RideData>>>,
    ) -> RideDataProvider {
        RideDataProvider {
            fitness_machine_service: fms,
            sender,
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

        let sender = self.sender.lock().await;
        let mapper = move |data: IndoorBikeData| {
            return RideData::from(data);
        };

        match fms
            .get_indoor_bike_data(mapper, &sender, token.child_token())
            .await
        {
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
