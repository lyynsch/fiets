use std::sync::Arc;

use thiserror::Error;
use tokio::sync::RwLock;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use fiets_ftms::{
    connectivity::{ConnectionError, SubscriptionError},
    fitness_machine_service::FitnessMachineService,
    gatt::GattPeripheral,
};

use crate::bluetooth::peripheral::BlePeripheral;
use super::measurement::{trainer_measurement, Measurements};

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

#[derive(Debug, Clone)]
pub struct RideDataProvider<P: GattPeripheral = BlePeripheral> {
    fitness_machine_service: FitnessMachineService<P>,
    measurements: Measurements,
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
        measurements: Measurements,
        parent: CancellationToken,
    ) -> RideDataProvider<P> {
        RideDataProvider {
            fitness_machine_service: fms,
            measurements,
            parent,
            stream: Arc::new(RwLock::new(None)),
        }
    }

    /**
     * Connects if needed, subscribes to Indoor Bike Data and publishes every record to the
     * measurements until `stop_stream`.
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

        // Nobody listening is fine.
        let measurements = self.measurements.clone();
        let publish = move |data| {
            let _ = measurements.send(trainer_measurement(&data));
        };

        let task = match fms.get_indoor_bike_data(publish, token.child_token()).await {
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
