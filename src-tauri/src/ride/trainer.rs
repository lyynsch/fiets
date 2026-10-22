use std::sync::Arc;

use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::{mpsc::Sender, Mutex};
use tokio_util::sync::CancellationToken;

use crate::bluetooth::fms::{
    fitness_machine_service::FitnessMachineService, link_supervisor::supervise_link,
    machine_status::FitnessMachineStatus,
};

use super::{
    ride_controller::{RideController, RideControllerError},
    ride_data::RideData,
    ride_data_provider::RideDataProvider,
    target::{ErrorSink, TargetWriter},
};

const LOGGER_TARGET: &str = "Trainer";
const EVENT_BUFFER: usize = 16;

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
    events: broadcast::Sender<TrainerEvent>,
    // Stops this trainer's tasks: the link supervisor, the target writer and the event mapper.
    tasks: CancellationToken,
}

/**
 * What the rider did on the trainer itself (D3 in BACKEND_PLAN.md).
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainerEvent {
    PausedByUser,
    ResumedByUser,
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

        let events = broadcast::channel(EVENT_BUFFER).0;
        tokio::spawn(forward_events(
            fms.statuses(),
            events.clone(),
            tasks.child_token(),
        ));

        log::debug!(target: &LOGGER_TARGET, "Trainer set up.");
        Ok(Trainer {
            fms,
            ride_data_provider,
            targets: Arc::new(targets),
            events,
            tasks,
        })
    }

    /**
     * Pauses and resumes the rider made on the trainer, until `shutdown`.
     */
    pub fn events(&self) -> broadcast::Receiver<TrainerEvent> {
        self.events.subscribe()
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

impl TrainerEvent {
    /**
     * Stopped or Paused by the User (`0x02`, either parameter) and Stopped by Safety Key
     * (`0x03`) pause, Started or Resumed by the User (`0x04`) resumes. Velo's own control point
     * writes aren't notified back to it (§4.17.1), so this can't loop.
     */
    fn from_status(status: FitnessMachineStatus) -> Option<TrainerEvent> {
        match status {
            FitnessMachineStatus::StoppedOrPausedByUser(_)
            | FitnessMachineStatus::StoppedBySafetyKey => Some(TrainerEvent::PausedByUser),
            FitnessMachineStatus::StartedOrResumedByUser => Some(TrainerEvent::ResumedByUser),
            _ => None,
        }
    }
}

/**
 * Maps the trainer's statuses to `TrainerEvent`s until `token` is cancelled.
 */
async fn forward_events(
    mut statuses: broadcast::Receiver<FitnessMachineStatus>,
    events: broadcast::Sender<TrainerEvent>,
    token: CancellationToken,
) {
    loop {
        let status = tokio::select! {
            _ = token.cancelled() => break,
            status = statuses.recv() => status,
        };
        match status {
            Ok(status) => {
                if let Some(event) = TrainerEvent::from_status(status) {
                    log::info!(target: &LOGGER_TARGET, "{event:?}");
                    // Fails only without subscribers.
                    let _ = events.send(event);
                }
            }
            Err(RecvError::Lagged(missed)) => {
                log::warn!(target: &LOGGER_TARGET, "Missed {missed} trainer statuses");
            }
            Err(RecvError::Closed) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::timeout;

    use super::*;
    use crate::bluetooth::fms::control_point::StopOrPause;

    #[test]
    fn pause_stop_and_safety_key_pause_and_start_resumes() {
        let event = |status| TrainerEvent::from_status(status);

        for status in [
            FitnessMachineStatus::StoppedOrPausedByUser(Some(StopOrPause::Stop)),
            FitnessMachineStatus::StoppedOrPausedByUser(Some(StopOrPause::Pause)),
            FitnessMachineStatus::StoppedOrPausedByUser(None),
            FitnessMachineStatus::StoppedBySafetyKey,
        ] {
            assert_eq!(
                event(status),
                Some(TrainerEvent::PausedByUser),
                "{status:?}"
            );
        }
        assert_eq!(
            event(FitnessMachineStatus::StartedOrResumedByUser),
            Some(TrainerEvent::ResumedByUser)
        );
        assert_eq!(event(FitnessMachineStatus::Reset), None);
        assert_eq!(event(FitnessMachineStatus::TargetPowerChanged(200)), None);
    }

    #[tokio::test]
    async fn statuses_are_forwarded_as_events_until_cancelled() {
        let (statuses, statuses_rx) = broadcast::channel(4);
        let events = broadcast::channel(4).0;
        let mut events_rx = events.subscribe();
        let token = CancellationToken::new();
        let task = tokio::spawn(forward_events(statuses_rx, events, token.clone()));

        statuses
            .send(FitnessMachineStatus::TargetPowerChanged(200))
            .unwrap();
        statuses
            .send(FitnessMachineStatus::StartedOrResumedByUser)
            .unwrap();

        assert_eq!(events_rx.recv().await, Ok(TrainerEvent::ResumedByUser));
        token.cancel();
        timeout(std::time::Duration::from_secs(1), task)
            .await
            .expect("the task didn't end")
            .unwrap();
    }
}
