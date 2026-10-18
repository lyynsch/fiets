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
    target::{ErrorSink, TargetWriter},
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
    /** Where targets are set. Its task applies them, and applies them again after a reconnect. */
    pub targets: Arc<TargetWriter>,
    // Stops this trainer's tasks: the link supervisor and the target writer.
    tasks: CancellationToken,
}

impl Trainer {
    /**
     * Creates the ride services for a fitness machine, requests control over it, and starts
     * reconnecting automatically whenever the link drops (until `shutdown`). `errors` receives
     * the target writer's failures.
     */
    pub async fn setup(
        fms: FitnessMachineService,
        ride_data_sender: Sender<RideData>,
        errors: ErrorSink,
    ) -> Result<Trainer, RideControllerError> {
        let ride_data_provider = RideDataProvider::new(
            Arc::new(Mutex::new(fms.clone())),
            Arc::new(Mutex::new(ride_data_sender)),
        );

        let ride_controller = Arc::new(RideController::new(Mutex::new(fms.clone())));
        if let Err(e) = ride_controller.initialize().await {
            log::warn!(target: &LOGGER_TARGET, "Failed to initialize ride controller: {e}");
            return Err(e);
        }

        let tasks = CancellationToken::new();
        tokio::spawn(supervise_link(fms.clone(), tasks.child_token()));
        // T2.3 keeps the handle to await the task on shutdown.
        let (targets, _) = TargetWriter::start(
            ride_controller,
            fms.link_changes(),
            fms.control_revocations(),
            errors,
            tasks.child_token(),
        );

        log::debug!(target: &LOGGER_TARGET, "Trainer set up.");
        Ok(Trainer {
            fms,
            ride_data_provider,
            targets: Arc::new(targets),
            tasks,
        })
    }

    /**
     * Stops the ride data stream and disconnects. With `disconnect` false the peripheral stays
     * connected (another trainer uses it now), and only this trainer's tasks stop.
     */
    pub async fn shutdown(&self, disconnect: bool) {
        // Stopped first, or they would reconnect right after the disconnect.
        self.tasks.cancel();
        self.ride_data_provider.stop_stream().await;

        if !disconnect {
            self.fms.release().await;
        } else if let Err(e) = self.fms.disconnect().await {
            log::warn!(target: &LOGGER_TARGET, "Could not disconnect the old trainer: {e}");
        }
        log::debug!(target: &LOGGER_TARGET, "Trainer shut down.");
    }
}
