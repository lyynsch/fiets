use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use fiets_ftms::{
    control_point::ControlPointCommand,
    fitness_machine_service::FitnessMachineService,
    gatt::GattPeripheral,
    link_supervisor::{supervise_link, LinkDrops},
    machine_status::FitnessMachineStatus,
};
use fiets_workout::target::{Target, TargetSink as _};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::bluetooth::peripheral::BlePeripheral;
use super::{
    connected_devices::ConnectedDevice,
    measurement::Measurements,
    ride_controller::{RideController, RideControllerError},
    ride_data_provider::RideDataProvider,
    target::{ErrorSink, TargetWriter},
    tasks::stop_tasks,
};

const LOGGER_TARGET: &str = "Trainer";
const EVENT_BUFFER: usize = 16;
/** How long `shutdown` waits for the trainer to answer Reset. */
const RESET_TIMEOUT: Duration = Duration::from_secs(2);

/**
 * The services for the trainer in use. They are created and replaced together (in a
 * `Slot<Trainer>`), so commands never see a half set up trainer. The app layer uses its
 * methods, not the services themselves.
 */
#[derive(Debug, Clone)]
pub struct Trainer<P: GattPeripheral = BlePeripheral> {
    fms: FitnessMachineService<P>,
    ride_data_provider: RideDataProvider<P>,
    /** Where targets are set. Its task applies them, and applies them again after a reconnect. */
    pub(super) targets: Arc<TargetWriter>,
    events: broadcast::Sender<TrainerEvent>,
    // Stops this trainer's tasks and the ride data stream.
    token: CancellationToken,
    // None once `shutdown` took them. The ride data stream's handle is in the provider.
    tasks: Arc<StdMutex<Option<TrainerTasks>>>,
}

/**
 * The handles of the trainer's tasks, which `shutdown` takes and awaits.
 */
#[derive(Debug)]
struct TrainerTasks {
    /** Reconnects whenever the link drops */
    supervisor: JoinHandle<()>,
    /** Applies the target, and applies it again after a reconnect */
    target_writer: JoinHandle<()>,
    /** Maps the trainer's statuses to `TrainerEvent`s */
    event_mapper: JoinHandle<()>,
}

/**
 * What the rider did on the trainer itself.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainerEvent {
    PausedByUser,
    ResumedByUser,
}

impl<P: GattPeripheral> Trainer<P> {
    /**
     * Creates the ride services for a fitness machine, requests control over it, publishes its
     * Indoor Bike Data to `measurements`, and starts reconnecting automatically whenever the
     * link drops, which a check finds or `drops` reports (until `shutdown`). `errors` receives the target writer's failures. If
     * requesting control fails, the FMS is closed, which ends the notification session the
     * connect started. Disconnecting is the caller's job. A trainer without Indoor Bike Data is
     * set up all the same.
     */
    pub async fn setup(
        fms: FitnessMachineService<P>,
        drops: LinkDrops,
        measurements: Measurements,
        errors: ErrorSink,
    ) -> Result<Trainer<P>, RideControllerError> {
        let token = CancellationToken::new();
        let ride_data_provider =
            RideDataProvider::new(fms.clone(), measurements, token.child_token());

        let ride_controller = Arc::new(RideController::new(fms.clone()));
        if let Err(e) = ride_controller.initialize().await {
            log::warn!(target: &LOGGER_TARGET, "Failed to initialize ride controller: {e}");
            fms.close();
            return Err(e);
        }

        let supervisor = tokio::spawn(supervise_link(fms.clone(), drops, token.child_token()));
        let (targets, writer) = TargetWriter::start(
            ride_controller,
            fms.link_changes(),
            fms.control_revocations(),
            errors,
            token.child_token(),
        );

        let events = broadcast::channel(EVENT_BUFFER).0;
        let event_mapper = tokio::spawn(forward_events(
            fms.statuses(),
            events.clone(),
            token.child_token(),
        ));

        // Runs until `shutdown`, also across reconnects.
        if let Err(e) = ride_data_provider.start_stream().await {
            log::warn!(target: &LOGGER_TARGET, "No ride data from the trainer: {e}");
        }

        log::debug!(target: &LOGGER_TARGET, "Trainer set up.");
        Ok(Trainer {
            fms,
            ride_data_provider,
            targets: Arc::new(targets),
            events,
            token,
            tasks: Arc::new(StdMutex::new(Some(TrainerTasks {
                supervisor,
                target_writer: writer,
                event_mapper,
            }))),
        })
    }

    /**
     * Pauses and resumes the rider made on the trainer, until `shutdown`.
     */
    pub fn events(&self) -> broadcast::Receiver<TrainerEvent> {
        self.events.subscribe()
    }

    pub fn peripheral_id(&self) -> P::Id {
        self.fms.peripheral_id()
    }

    /**
     * The trainer's peripheral, connected or not (`ConnectedDevice::is_link_up` tells).
     */
    pub fn peripheral(&self) -> &P {
        self.fms.peripheral()
    }

    /**
     * Sets the target and returns at once. The target writer applies it and reports failures
     * to the `ErrorSink`.
     */
    pub fn set_target(&self, target: Target) {
        self.targets.set(target);
    }

    #[cfg(test)]
    pub fn has_control(&self) -> bool {
        self.fms.has_control()
    }

    /**
     * Stops the trainer's tasks and the ride data stream, waits for them (at most
     * `TASK_STOP_TIMEOUT`), releases the trainer, closes the FMS and disconnects. With
     * `disconnect` false the peripheral stays connected and keeps its target (another trainer
     * uses it now). Afterwards nothing connects or streams through this trainer, also through
     * clones taken earlier.
     */
    pub async fn shutdown(&self, disconnect: bool) {
        // Stopped first, or they would reconnect right after the disconnect, and the target
        // writer would apply a target after the Reset.
        self.token.cancel();
        let tasks = self.tasks().take().map(TrainerTasks::into_handles);
        let ride_data_stream = self.ride_data_provider.stop_stream().await;
        stop_tasks(tasks.into_iter().flatten().chain(ride_data_stream)).await;

        if disconnect {
            self.release().await;
        }
        self.fms.close();
        if disconnect {
            if let Err(e) = self.fms.disconnect().await {
                log::warn!(target: &LOGGER_TARGET, "Could not disconnect the old trainer: {e}");
            }
        }
        log::debug!(target: &LOGGER_TARGET, "Trainer shut down.");
    }

    /**
     * Sends Reset, the only place Fiets does (on exit, a disconnect, or a switch to another
     * trainer). It takes the trainer out of ERG and gives up
     * control, so another app can take over. Skipped without control: then no target of Fiets's
     * is active, and requesting control just to reset could take it from another app. Waits at
     * most `RESET_TIMEOUT`.
     */
    async fn release(&self) {
        if !self.fms.has_control() {
            log::debug!(target: &LOGGER_TARGET, "No control over the trainer, not resetting it.");
            return;
        }
        let reset = self.fms.send_command(&ControlPointCommand::Reset);
        match timeout(RESET_TIMEOUT, reset).await {
            Ok(Ok(_)) => log::debug!(target: &LOGGER_TARGET, "Trainer reset."),
            Ok(Err(e)) => log::warn!(target: &LOGGER_TARGET, "Could not reset the trainer: {e}"),
            Err(_) => log::warn!(target: &LOGGER_TARGET, "The trainer didn't answer Reset in time"),
        }
    }

    fn tasks(&self) -> MutexGuard<'_, Option<TrainerTasks>> {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<P: GattPeripheral> ConnectedDevice for Trainer<P> {
    type Id = P::Id;

    fn is_connected_to(&self, id: &P::Id) -> bool {
        self.fms.peripheral_id() == *id && self.fms.is_link_up()
    }

    fn link_up_changes(&self) -> watch::Receiver<bool> {
        self.fms.link_up_changes()
    }
}

impl TrainerTasks {
    fn into_handles(self) -> [JoinHandle<()>; 3] {
        [self.supervisor, self.target_writer, self.event_mapper]
    }
}

impl TrainerEvent {
    /**
     * Stopped or Paused by the User (`0x02`, either parameter) and Stopped by Safety Key
     * (`0x03`) pause, Started or Resumed by the User (`0x04`) resumes. Fiets's own control point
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
    use fiets_ftms::connectivity::ConnectionError;
    use fiets_ftms::control_point::{ControlPointError, StopOrPause};
    use fiets_ftms::link_supervisor::no_link_drops;
    use fiets_ftms::testing::{fitness_machine_service, Call, FakePeripheral};
    use fiets_ftms::uuids::{FMC_CONTROL_POINT_UUID, FMC_INDOOR_BIKE_DATA_UUID, FMC_STATUS_UUID};
    use fiets_workout::record::{Measurement, TrainerMeasurement};
    use fiets_workout::target::{Target, TargetSink};
    use tokio::task::AbortHandle;
    use tokio::time::{sleep, timeout, Instant};

    use super::*;
    use crate::ride::ride_data_provider::RideDataProviderError;
    use crate::ride::tasks::TASK_STOP_TIMEOUT;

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

    #[tokio::test(start_paused = true)]
    async fn is_connected_to_its_own_peripheral_while_the_link_is_up() {
        guard(async {
            let (trainer, peripheral) = set_up().await;
            let id = peripheral.id();

            assert!(trainer.is_connected_to(&id));
            assert!(!trainer.is_connected_to(&"other-trainer"));

            // After the supervisor's first check, which would reconnect right away.
            sleep(Duration::from_millis(10)).await;
            peripheral.drop_link();
            until(|| !trainer.is_connected_to(&id)).await;
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn setup_publishes_the_trainer_s_measurements() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let fms =
                FitnessMachineService::new(peripheral.clone(), fitness_machine_service()).unwrap();
            let (measurements, mut received) = broadcast::channel(8);
            let _trainer = Trainer::setup(fms, no_link_drops(), measurements, Arc::new(|_| {}))
                .await
                .unwrap();

            // More Data 0, speed 10 km/h, power 200 W
            peripheral.notify(
                FMC_INDOOR_BIKE_DATA_UUID,
                &[0x40, 0x00, 0xE8, 0x03, 0xC8, 0x00],
            );

            assert_eq!(
                received.recv().await.unwrap(),
                Measurement::Trainer(TrainerMeasurement {
                    power_w: Some(200),
                    speed_kmh: Some(10.0),
                    ..TrainerMeasurement::default()
                })
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_trainer_without_indoor_bike_data_is_set_up() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let mut service = fitness_machine_service();
            service
                .characteristics
                .retain(|c| c.uuid != FMC_INDOOR_BIKE_DATA_UUID);
            let fms = FitnessMachineService::new(peripheral.clone(), service).unwrap();

            let trainer = Trainer::setup(
                fms,
                no_link_drops(),
                broadcast::channel(8).0,
                Arc::new(|_| {}),
            )
            .await;

            assert!(trainer.is_ok());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_setup_closes_the_fms_and_ends_its_session() {
        guard(async {
            // Never answers Request Control.
            let peripheral = FakePeripheral::new();
            let fms =
                FitnessMachineService::new(peripheral.clone(), fitness_machine_service()).unwrap();
            let earlier_clone = fms.clone();

            let result = Trainer::setup(
                fms,
                no_link_drops(),
                broadcast::channel(8).0,
                Arc::new(|_| {}),
            )
            .await;

            assert!(result.is_err());
            assert_eq!(earlier_clone.connect().await, Err(ConnectionError::Closed));
            until(|| peripheral.open_notification_streams() == 0).await;
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_clone_cannot_connect_after_shutdown() {
        guard(async {
            let (trainer, peripheral) = set_up().await;
            let stale = trainer.clone();

            trainer.shutdown(true).await;
            let connects = peripheral.count(&Call::Connect);

            assert_eq!(stale.fms.connect().await, Err(ConnectionError::Closed));
            assert_eq!(
                stale
                    .fms
                    .send_command(&ControlPointCommand::SetTargetPower(200))
                    .await,
                Err(ControlPointError::Connection(ConnectionError::Closed))
            );
            assert!(matches!(
                stale.ride_data_provider.start_stream().await,
                Err(RideDataProviderError::Connection(ConnectionError::Closed))
            ));
            assert_eq!(peripheral.count(&Call::Connect), connects);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_stops_every_task_and_nothing_reconnects() {
        guard(async {
            let (trainer, peripheral) = set_up().await;
            let tasks = task_handles(&trainer).await;
            assert_eq!(tasks.len(), 4);

            trainer.shutdown(true).await;

            assert!(tasks.iter().all(AbortHandle::is_finished));
            // The supervisor would have reconnected within a few seconds.
            sleep(Duration::from_secs(60)).await;
            let calls = peripheral.calls();
            let disconnect = calls.iter().rposition(|c| *c == Call::Disconnect).unwrap();
            assert!(!calls[disconnect..].contains(&Call::Connect), "{calls:?}");
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_without_disconnect_leaves_the_link_up() {
        guard(async {
            let (trainer, peripheral) = set_up().await;

            trainer.shutdown(false).await;

            assert_eq!(peripheral.count(&Call::Disconnect), 0);
            assert_eq!(peripheral.count(&reset()), 0);
            assert!(trainer.fms.is_connected().await);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_resets_the_trainer_before_disconnecting() {
        guard(async {
            let (trainer, peripheral) = set_up().await;
            trainer.targets.set(Target::Power(200));
            let set_power = Call::Write(FMC_CONTROL_POINT_UUID, vec![0x05, 0xC8, 0x00]);
            until(|| peripheral.count(&set_power) == 1).await;

            trainer.shutdown(true).await;

            let calls = peripheral.calls();
            let reset_at = calls.iter().position(|c| *c == reset()).unwrap();
            let disconnect_at = calls.iter().position(|c| *c == Call::Disconnect).unwrap();
            assert!(reset_at < disconnect_at, "{calls:?}");
            assert_eq!(peripheral.count(&reset()), 1);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_gives_up_on_an_unanswered_reset_and_disconnects() {
        guard(async {
            let (trainer, peripheral) = set_up().await;
            peripheral.stop_answering_control_point();
            let start = Instant::now();

            trainer.shutdown(true).await;

            assert_eq!(start.elapsed(), RESET_TIMEOUT);
            assert_eq!(peripheral.count(&reset()), 1);
            assert_eq!(peripheral.count(&Call::Disconnect), 1);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_does_not_reset_a_trainer_it_has_no_control_over() {
        guard(async {
            let (trainer, peripheral) = set_up().await;
            // Control Permission Lost, e.g. another app took over.
            peripheral.notify(FMC_STATUS_UUID, &[0xFF]);
            until(|| !trainer.fms.has_control()).await;

            trainer.shutdown(true).await;

            assert_eq!(peripheral.count(&reset()), 0);
            assert_eq!(peripheral.count(&Call::Disconnect), 1);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_supervisor_adopts_a_link_restored_by_the_os() {
        guard(async {
            let (trainer, peripheral) = set_up().await;
            trainer.targets.set(Target::Power(200));
            let set_power = Call::Write(FMC_CONTROL_POINT_UUID, vec![0x05, 0xC8, 0x00]);
            until(|| peripheral.count(&set_power) == 1).await;

            peripheral.drop_link();
            sleep(Duration::from_millis(10)).await;
            peripheral.restore_link_silently();
            until(|| peripheral.count(&set_power) == 2).await;

            assert_eq!(peripheral.count(&Call::Connect), 1);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_link_restored_by_the_os_gets_the_target_and_data_again() {
        guard(async {
            let (trainer, peripheral) = set_up().await;
            trainer.targets.set(Target::Power(200));
            let set_power = Call::Write(FMC_CONTROL_POINT_UUID, vec![0x05, 0xC8, 0x00]);
            until(|| peripheral.count(&set_power) == 1).await;

            peripheral.drop_link();
            sleep(Duration::from_millis(10)).await;
            peripheral.restore_link_silently();
            // The supervisor's next check adopts the link.
            until(|| peripheral.count(&set_power) == 2).await;
            until(|| peripheral.count(&Call::Subscribe(FMC_INDOOR_BIKE_DATA_UUID)) == 2).await;

            assert_eq!(peripheral.count(&Call::Connect), 1);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_aborts_a_task_that_does_not_stop() {
        guard(async {
            let (trainer, _peripheral) = set_up().await;
            let hanging = tokio::spawn(std::future::pending::<()>());
            let hanging_handle = hanging.abort_handle();
            // Replaces the event mapper's handle. The mapper itself stops when cancelled.
            trainer.tasks().as_mut().unwrap().event_mapper = hanging;
            let start = Instant::now();

            trainer.shutdown(true).await;

            assert_eq!(start.elapsed(), TASK_STOP_TIMEOUT);
            assert!(hanging_handle.is_finished());
        })
        .await;
    }

    /**
     * A trainer on a connected fake that answers every control point write with success.
     */
    async fn set_up() -> (Trainer<FakePeripheral>, FakePeripheral) {
        let peripheral = FakePeripheral::new().with_control_point_responder();
        let fms =
            FitnessMachineService::new(peripheral.clone(), fitness_machine_service()).unwrap();
        let trainer = Trainer::setup(
            fms,
            no_link_drops(),
            broadcast::channel(8).0,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        (trainer, peripheral)
    }

    fn reset() -> Call {
        Call::Write(FMC_CONTROL_POINT_UUID, vec![0x01])
    }

    async fn task_handles(trainer: &Trainer<FakePeripheral>) -> Vec<AbortHandle> {
        let mut handles: Vec<AbortHandle> = {
            let tasks = trainer.tasks();
            let tasks = tasks.as_ref().unwrap();
            [&tasks.supervisor, &tasks.target_writer, &tasks.event_mapper]
                .into_iter()
                .map(JoinHandle::abort_handle)
                .collect()
        };
        handles.extend(trainer.ride_data_provider.stream_task().await);
        handles
    }

    async fn until(condition: impl Fn() -> bool) {
        while !condition() {
            sleep(Duration::from_millis(10)).await;
        }
    }

    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(60 * 60), test)
            .await
            .expect("deadlock or hang");
    }
}
