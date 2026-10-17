use std::sync::Arc;

use tokio::sync::{mpsc::Sender, Mutex};
use tokio_util::sync::CancellationToken;

use crate::bluetooth::fms::{
    fitness_machine_service::FitnessMachineService, link_supervisor::supervise_link,
};

use super::{
    ride_controller::{RideController, RideControllerError},
    ride_data::RideData,
    ride_data_provider::RideDataProvider,
};

const LOGGER_TARGET: &str = "Trainer";

/**
 * The services for the trainer in use. They are created and replaced together (in a
 * `Slot<Trainer>`), so commands never see a half set up trainer.
 */
#[derive(Debug, Clone)]
pub struct Trainer {
    pub fms: FitnessMachineService,
    pub ride_data_provider: RideDataProvider,
    pub ride_controller: Arc<RideController>,
    // Stops the task that reconnects after a link loss.
    link_supervisor: CancellationToken,
}

impl Trainer {
    /**
     * Creates the ride services for a fitness machine, requests control over it, and starts
     * reconnecting automatically whenever the link drops (until `shutdown`).
     */
    pub async fn setup(
        fms: FitnessMachineService,
        ride_data_sender: Sender<RideData>,
    ) -> Result<Trainer, RideControllerError> {
        let ride_data_provider = RideDataProvider::new(
            Arc::new(Mutex::new(fms.clone())),
            Arc::new(Mutex::new(ride_data_sender)),
        );

        let ride_controller = RideController::new(Mutex::new(fms.clone()));
        if let Err(e) = ride_controller.initialize().await {
            log::warn!(target: &LOGGER_TARGET, "Failed to initialize ride controller: {e}");
            return Err(e);
        }

        let link_supervisor = CancellationToken::new();
        tauri::async_runtime::spawn(supervise_link(fms.clone(), link_supervisor.clone()));

        log::debug!(target: &LOGGER_TARGET, "Trainer set up.");
        Ok(Trainer {
            fms,
            ride_data_provider,
            ride_controller: Arc::new(ride_controller),
            link_supervisor,
        })
    }

    /**
     * Stops the ride data stream and disconnects. With `disconnect` false the peripheral stays
     * connected (another trainer uses it now), and only this trainer's tasks stop.
     */
    pub async fn shutdown(&self, disconnect: bool) {
        // Stopped first, or it would reconnect right after the disconnect.
        self.link_supervisor.cancel();
        self.ride_data_provider.stop_stream().await;

        if !disconnect {
            self.fms.release().await;
        } else if let Err(e) = self.fms.disconnect().await {
            log::warn!(target: &LOGGER_TARGET, "Could not disconnect the old trainer: {e}");
        }
        log::debug!(target: &LOGGER_TARGET, "Trainer shut down.");
    }
}
