use std::sync::Arc;

use thiserror::Error;
use tokio::sync::{mpsc::Sender, RwLock};
use tokio_util::sync::CancellationToken;

use crate::bluetooth::{
    connectivity::{ConnectionError, SubscriptionError},
    fms::{fitness_machine_service::FitnessMachineService, indoor_bike_data::IndoorBikeData},
};

use super::ride_data::{unix_time_ms, RideData};

static LOGGER_TARGET: &str = "RideDataProvider";

#[derive(Debug, Error)]
pub enum RideDataProviderError {
    #[error("The ride data stream is already running.")]
    AlreadyStreaming,
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    #[error(transparent)]
    Subscription(#[from] SubscriptionError),
}

// TODO pass channel to class instead of handler
#[derive(Debug, Clone)]
pub struct RideDataProvider {
    fitness_machine_service: FitnessMachineService,
    sender: Sender<RideData>,
    token: Arc<RwLock<Option<CancellationToken>>>,
}

impl RideDataProvider {
    pub fn new(fms: FitnessMachineService, sender: Sender<RideData>) -> RideDataProvider {
        RideDataProvider {
            fitness_machine_service: fms,
            sender,
            token: Arc::new(RwLock::new(None)),
        }
    }

    /**
     * Connects if needed, subscribes to Indoor Bike Data and sends every record to the ride
     * data channel until `stop_stream`.
     */
    pub async fn start_stream(&self) -> Result<(), RideDataProviderError> {
        // Held until the stream is running, so a failed start leaves no token behind. That
        // includes the connect, so `stop_stream` can wait for it: up to `CONNECT_TIMEOUT`, longer
        // if another connect is running.
        let mut token_slot = self.token.write().await;
        if token_slot.is_some() {
            log::error!(target: &LOGGER_TARGET, "Could not start data stream, already streaming.");
            return Err(RideDataProviderError::AlreadyStreaming);
        }

        let token = CancellationToken::new();
        let fms = &self.fitness_machine_service;
        fms.connect().await?;

        let mapper = |data: IndoorBikeData| RideData::from_bike_data(data, unix_time_ms());

        if let Err(e) = fms
            .get_indoor_bike_data(mapper, &self.sender, token.child_token())
            .await
        {
            log::error!(target: &LOGGER_TARGET, "Could not start data streaming: {e}");
            return Err(e.into());
        }

        *token_slot = Some(token);
        log::info!(target: &LOGGER_TARGET, "Started data streaming.");
        Ok(())
    }

    pub async fn stop_stream(&self) {
        if let Some(token) = self.token.write().await.take() {
            token.cancel();
        }
    }
}
