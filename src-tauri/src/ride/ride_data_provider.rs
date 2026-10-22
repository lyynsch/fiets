use std::sync::Arc;

use btleplug::platform::Peripheral;
use thiserror::Error;
use tokio::sync::{mpsc::Sender, RwLock};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::bluetooth::{
    connectivity::{ConnectionError, SubscriptionError},
    fms::{
        fitness_machine_service::FitnessMachineService, gatt::GattPeripheral,
        indoor_bike_data::IndoorBikeData,
    },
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
pub struct RideDataProvider<P: GattPeripheral = Peripheral> {
    fitness_machine_service: FitnessMachineService<P>,
    sender: Sender<RideData>,
    // Every stream's token is a child of it, so cancelling it stops the stream, also one that
    // starts later.
    parent: CancellationToken,
    stream: Arc<RwLock<Option<RunningStream>>>,
}

#[derive(Debug)]
struct RunningStream {
    token: CancellationToken,
    task: JoinHandle<()>,
}

impl<P: GattPeripheral> RideDataProvider<P> {
    pub fn new(
        fms: FitnessMachineService<P>,
        sender: Sender<RideData>,
        parent: CancellationToken,
    ) -> RideDataProvider<P> {
        RideDataProvider {
            fitness_machine_service: fms,
            sender,
            parent,
            stream: Arc::new(RwLock::new(None)),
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
        let mut stream = self.stream.write().await;
        if stream.is_some() {
            log::error!(target: &LOGGER_TARGET, "Could not start data stream, already streaming.");
            return Err(RideDataProviderError::AlreadyStreaming);
        }

        let token = self.parent.child_token();
        let fms = &self.fitness_machine_service;
        fms.connect().await?;

        let mapper = |data: IndoorBikeData| RideData::from_bike_data(data, unix_time_ms());

        let task = match fms
            .get_indoor_bike_data(mapper, &self.sender, token.child_token())
            .await
        {
            Ok(task) => task,
            Err(e) => {
                log::error!(target: &LOGGER_TARGET, "Could not start data streaming: {e}");
                return Err(e.into());
            }
        };

        *stream = Some(RunningStream { token, task });
        log::info!(target: &LOGGER_TARGET, "Started data streaming.");
        Ok(())
    }

    /**
     * Stops the stream, if one is running, and returns its task, which ends soon after.
     */
    pub async fn stop_stream(&self) -> Option<JoinHandle<()>> {
        let stream = self.stream.write().await.take()?;
        stream.token.cancel();
        Some(stream.task)
    }

    #[cfg(test)]
    pub(super) async fn stream_task(&self) -> Option<tokio::task::AbortHandle> {
        let stream = self.stream.read().await;
        stream.as_ref().map(|stream| stream.task.abort_handle())
    }
}
