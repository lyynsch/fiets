use velo_ftms::gatt::GattPeripheral;

use crate::{
    bluetooth::{
        adapter_state::status_after_failed_setup,
        device_context::{
            disconnect_best_effort, try_create_context, DeviceContext, DeviceEventSource,
            TrainerConnector,
        },
        dto::BluetoothStatus,
        error::BluetoothError,
        fms_provider::FmsProvider,
    },
    ride::{
        trainer::Trainer,
        workout::{WorkoutState, WorkoutTrainer},
    },
};

use super::{
    channels::{AppErrorChannel, BluetoothStatusChannel, RideDataChannel, WorkoutFinishedChannel},
    error::{AppError, AppResult},
    state::Slot,
};

const LOGGER_TARGET: &str = "Session";

/**
 * Returns the device context, creating it on first use. A new context keeps `status` up to
 * date with the adapter's state. If creating it fails (e.g. no adapter), `status` says why,
 * the app keeps running, and the next call tries again.
 */
pub async fn get_or_create_context(
    slot: &Slot<DeviceContext>,
    status: &BluetoothStatusChannel,
) -> AppResult<DeviceContext> {
    slot.get_or_try_init(|| async {
        match try_create_context().await {
            Ok(context) => {
                context.watch_adapter_state(status.sender.clone()).await;
                Ok(context)
            }
            Err(e) => {
                status.sender.send_replace(status_after_failed_setup(&e));
                Err(e)
            }
        }
    })
    .await
    .map_err(AppError::BluetoothUnavailable)
}

/**
 * Returns the device context for a command that uses Bluetooth, creating it on first use.
 * Fails right away while Bluetooth is off or not allowed, instead of letting the command run
 * into a timeout.
 */
pub async fn get_usable_context(
    slot: &Slot<DeviceContext>,
    status: &BluetoothStatusChannel,
) -> AppResult<DeviceContext> {
    let context = get_or_create_context(slot, status).await?;
    check_usable(*status.sender.borrow())?;
    Ok(context)
}

/**
 * Returns the FMS provider, creating it (and the device context it needs) on first use. Fails
 * like `get_usable_context` while Bluetooth is off or not allowed.
 */
pub async fn get_or_create_provider(
    slot: &Slot<FmsProvider>,
    device_context: &Slot<DeviceContext>,
    status: &BluetoothStatusChannel,
) -> AppResult<FmsProvider> {
    let provider = slot
        .get_or_try_init(|| async {
            let device_context = get_or_create_context(device_context, status).await?;
            Ok::<_, AppError>(FmsProvider::new(device_context))
        })
        .await?;
    check_usable(*status.sender.borrow())?;
    Ok(provider)
}

/**
 * Whether a command may use Bluetooth with this status. `Unknown` and `Unavailable` don't
 * stop it: some platforms never report the state, and a missing adapter fails on its own.
 */
fn check_usable(status: BluetoothStatus) -> AppResult<()> {
    match status {
        BluetoothStatus::Off => Err(AppError::BluetoothOff),
        BluetoothStatus::Unauthorized => Err(AppError::BluetoothUnavailable(
            BluetoothError::PermissionDenied,
        )),
        BluetoothStatus::On | BluetoothStatus::Unknown | BluetoothStatus::Unavailable => Ok(()),
    }
}

/**
 * Connects to the device `device_id` and makes it the app's trainer. The old trainer is shut down
 * first, which also stops the workout, so nothing writes to the trainer while the new one
 * requests control. A device without an FMS, one whose services can't be read, or one whose
 * setup fails, is disconnected again: the trainer slot is the only record of a connection.
 */
pub async fn connect_trainer<C: TrainerConnector>(
    device_id: &str,
    connector: &C,
    trainer: &Slot<Trainer<C::Peripheral>>,
    workout_state: &WorkoutState,
    ride_data: &RideDataChannel,
    app_errors: &AppErrorChannel,
) -> AppResult<()> {
    // It may be the same peripheral, so shut down before connecting.
    replace_trainer(trainer, workout_state, None).await;

    let peripheral = connector.connect(device_id).await?;
    log::info!(target: &LOGGER_TARGET, "Connected to {device_id}.");

    let fms = match connector.find_fms(&peripheral).await {
        Ok(Some(fms)) => fms,
        Ok(None) => {
            log::debug!(target: &LOGGER_TARGET, "{device_id} has no fitness machine service");
            disconnect_best_effort(&peripheral).await;
            return Err(AppError::UnsupportedDevice);
        }
        Err(e) => {
            disconnect_best_effort(&peripheral).await;
            return Err(e.into());
        }
    };

    let new_trainer =
        match Trainer::setup(fms, ride_data.sender.clone(), app_errors.trainer_errors()).await {
            Ok(new_trainer) => new_trainer,
            Err(e) => {
                disconnect_best_effort(&peripheral).await;
                return Err(e.into());
            }
        };
    replace_trainer(trainer, workout_state, Some(new_trainer)).await;
    log::debug!(target: &LOGGER_TARGET, "Trainer added to app state.");
    Ok(())
}

/**
 * Sets the new trainer (or none) and shuts the old one down: stops the workout that drives
 * it, its ride data stream, and disconnects unless the new trainer uses the same peripheral.
 * The workout is stopped while the slot is held, so `start_workout` can't start one on the old
 * trainer after that.
 */
pub async fn replace_trainer<P: GattPeripheral>(
    slot: &Slot<Trainer<P>>,
    workout_state: &WorkoutState,
    new_trainer: Option<Trainer<P>>,
) {
    let new_id = new_trainer.as_ref().map(Trainer::peripheral_id);
    let old_trainer = slot
        .replace_after(new_trainer, stop_running_workout(workout_state))
        .await;
    let Some(old_trainer) = old_trainer else {
        return;
    };

    let same_peripheral = new_id == Some(old_trainer.peripheral_id());
    old_trainer.shutdown(!same_peripheral).await;
}

/**
 * Starts the selected workout on the current trainer. The trainer slot is held meanwhile, so a
 * `replace_trainer` either happens first (the workout runs on the new trainer, or fails without
 * one) or stops this workout.
 */
pub async fn start_workout<P: GattPeripheral>(
    ftp: u16,
    workout_state: &WorkoutState,
    trainer: &Slot<Trainer<P>>,
    workout_finished: &WorkoutFinishedChannel,
) -> AppResult<()> {
    let trainer = trainer.read().await;
    let trainer = trainer.as_ref().map(WorkoutTrainer::from);
    workout_state
        .start(ftp, trainer, workout_finished.sender.clone())
        .await?;
    Ok(())
}

/**
 * Stops the running workout, if any. It sets targets on the current trainer, so this has to
 * happen before the trainer is replaced.
 */
pub async fn stop_running_workout(workout_state: &WorkoutState) {
    let handle = workout_state.take_running().await;
    if let Some(handle) = handle {
        log::info!(target: &LOGGER_TARGET, "Stopping the running workout.");
        handle.stop().await;
    }
}

/**
 * Ends the session when the app exits: stops the workout, shuts the trainer down (which takes
 * it out of ERG, gives up control and disconnects) and stops discovery.
 */
pub async fn shutdown<P: GattPeripheral, E: DeviceEventSource>(
    workout_state: &WorkoutState,
    trainer: &Slot<Trainer<P>>,
    fms_provider: &Slot<FmsProvider<E>>,
) {
    replace_trainer(trainer, workout_state, None).await;
    if let Some(fms_provider) = fms_provider.get().await {
        fms_provider.stop_fms_discovery().await;
    }
    log::info!(target: &LOGGER_TARGET, "Session shut down.");
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use async_trait::async_trait;
    use tokio::sync::{mpsc, watch};
    use tokio::time::{sleep, timeout};
    use velo_ftms::connectivity::ConnectionError;
    use velo_ftms::fitness_machine_service::FitnessMachineService;
    use velo_ftms::testing::{fitness_machine_service, Call, ConnectBehaviour, FakePeripheral};
    use velo_ftms::uuids::FMC_CONTROL_POINT_UUID;
    use velo_workout::{
        plan::WorkoutPlan,
        runner::{Phase, WorkoutHandle, WorkoutStatus},
        target::TargetSink,
        testing::RecordingSink,
        workout_parser::Block,
    };

    use super::*;
    use crate::bluetooth::testing::FakeDeviceEvents;

    #[test]
    fn bluetooth_that_is_off_or_not_allowed_is_not_usable() {
        assert!(matches!(
            check_usable(BluetoothStatus::Off),
            Err(AppError::BluetoothOff)
        ));
        assert!(matches!(
            check_usable(BluetoothStatus::Unauthorized),
            Err(AppError::BluetoothUnavailable(
                BluetoothError::PermissionDenied
            ))
        ));
    }

    #[test]
    fn bluetooth_in_any_other_status_is_tried() {
        for status in [
            BluetoothStatus::On,
            BluetoothStatus::Unknown,
            BluetoothStatus::Unavailable,
        ] {
            assert!(check_usable(status).is_ok(), "{status:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_the_running_workout_stops_it_and_clears_it() {
        guard(async {
            let (workout_state, status) = running_workout(RecordingSink::new()).await;

            stop_running_workout(&workout_state).await;

            assert_eq!(status.borrow().phase, Phase::Stopped);
            assert!(workout_state.take_running().await.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_workout_starts_on_the_current_trainer() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let slot = slot_with(&peripheral).await;
            let workout_state = selected_workout().await;

            start_workout(200, &workout_state, &slot, &workout_finished())
                .await
                .unwrap();

            until(|| peripheral.count(&set_power_200()) == 1).await;
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_workout_started_on_a_trainer_being_replaced_is_stopped() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let slot = slot_with(&peripheral).await;
            let workout_state = selected_workout().await;
            // What `start_workout` holds: the trainer it read from the slot.
            let read_trainer = slot.read().await;
            let start_on_it = async {
                // The replace below is waiting for the slot by now.
                sleep(Duration::from_millis(10)).await;
                let trainer = read_trainer.as_ref().map(WorkoutTrainer::from);
                workout_state
                    .start(200, trainer, mpsc::channel(1).0)
                    .await
                    .unwrap();
                drop(read_trainer);
            };

            tokio::join!(replace_trainer(&slot, &workout_state, None), start_on_it);

            assert!(workout_state.take_running().await.is_none());
            assert!(slot.get().await.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_trainer_on_another_peripheral_shuts_the_old_one_down() {
        guard(async {
            let old = FakePeripheral::new().with_control_point_responder();
            let new = FakePeripheral::new()
                .with_id("other-trainer")
                .with_control_point_responder();
            let slot = slot_with(&old).await;
            let (workout_state, status) = running_workout(targets_of(&slot).await).await;
            let new_trainer = trainer_on(&new).await;

            replace_trainer(&slot, &workout_state, Some(new_trainer)).await;

            assert_eq!(status.borrow().phase, Phase::Stopped);
            assert_eq!(old.count(&reset()), 1);
            assert_eq!(old.count(&Call::Disconnect), 1);
            assert_eq!(new.count(&Call::Disconnect), 0);
            assert_eq!(slot.get().await.unwrap().peripheral_id(), "other-trainer");
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_trainer_on_the_same_peripheral_keeps_the_link() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let slot = slot_with(&peripheral).await;
            let new_trainer = trainer_on(&peripheral).await;

            replace_trainer(&slot, &WorkoutState::default(), Some(new_trainer)).await;

            assert_eq!(peripheral.count(&reset()), 0);
            assert_eq!(peripheral.count(&Call::Disconnect), 0);
            assert!(peripheral.is_connected().await.unwrap());
            assert!(slot.get().await.unwrap().has_control());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn connecting_sets_up_the_trainer() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let slot = Slot::default();

            connect(
                &FakeConnector::new(&peripheral),
                &slot,
                &WorkoutState::default(),
            )
            .await
            .unwrap();

            assert_eq!(peripheral.count(&request_control()), 1);
            assert!(slot.get().await.unwrap().has_control());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_reconnect_shuts_the_old_trainer_down_before_connecting() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let connector = FakeConnector::new(&peripheral);
            let slot = Slot::default();
            connect(&connector, &slot, &WorkoutState::default())
                .await
                .unwrap();
            let (workout_state, status) = running_workout(targets_of(&slot).await).await;

            connect(&connector, &slot, &workout_state).await.unwrap();

            let calls = peripheral.calls();
            let reset_at = calls.iter().position(|c| *c == reset()).unwrap();
            let disconnect_at = calls.iter().position(|c| *c == Call::Disconnect).unwrap();
            let reconnect_at = calls.iter().rposition(|c| *c == Call::Connect).unwrap();
            assert!(reset_at < disconnect_at, "{calls:?}");
            assert!(disconnect_at < reconnect_at, "{calls:?}");
            assert_eq!(peripheral.count(&Call::Connect), 2);
            assert_eq!(status.borrow().phase, Phase::Stopped);
            assert!(slot.get().await.unwrap().has_control());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_connect_returns_the_error_after_the_old_trainer_is_shut_down() {
        guard(async {
            let old = FakePeripheral::new().with_control_point_responder();
            let slot = slot_with(&old).await;
            let new = FakePeripheral::new().with_id("other-trainer");
            new.set_connect(ConnectBehaviour::Fail);

            let result = connect(&FakeConnector::new(&new), &slot, &WorkoutState::default()).await;

            assert!(
                matches!(
                    result,
                    Err(AppError::Bluetooth(BluetoothError::DeviceConnectionFailed(
                        _
                    )))
                ),
                "{result:?}"
            );
            assert_eq!(old.count(&Call::Disconnect), 1);
            assert!(slot.get().await.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_without_an_fms_is_disconnected_again() {
        guard(async {
            let peripheral = FakePeripheral::new();
            let slot = Slot::default();

            let result = connect(
                &FakeConnector::new(&peripheral).with_fms(FindFms::NotFound),
                &slot,
                &WorkoutState::default(),
            )
            .await;

            assert!(
                matches!(result, Err(AppError::UnsupportedDevice)),
                "{result:?}"
            );
            assert_eq!(peripheral.count(&Call::Disconnect), 1);
            assert!(!peripheral.is_connected().await.unwrap());
            assert!(slot.get().await.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_service_discovery_is_returned_and_disconnects() {
        guard(async {
            let peripheral = FakePeripheral::new();
            let slot = Slot::default();

            let result = connect(
                &FakeConnector::new(&peripheral).with_fms(FindFms::Fails),
                &slot,
                &WorkoutState::default(),
            )
            .await;

            assert!(
                matches!(result, Err(AppError::Connection(ConnectionError::Timeout))),
                "{result:?}"
            );
            assert_eq!(peripheral.count(&Call::Disconnect), 1);
            assert!(slot.get().await.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_whose_setup_fails_is_disconnected_again() {
        guard(async {
            // Never answers Request Control.
            let peripheral = FakePeripheral::new();
            let slot = Slot::default();

            let result = connect(
                &FakeConnector::new(&peripheral),
                &slot,
                &WorkoutState::default(),
            )
            .await;

            assert!(
                matches!(result, Err(AppError::RideController(_))),
                "{result:?}"
            );
            assert_eq!(peripheral.count(&Call::Disconnect), 1);
            assert!(!peripheral.is_connected().await.unwrap());
            assert!(slot.get().await.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_stops_the_workout_then_resets_and_disconnects_the_trainer() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let slot = slot_with(&peripheral).await;
            let (workout_state, status) = running_workout(targets_of(&slot).await).await;
            until(|| peripheral.count(&set_power_200()) == 1).await;

            shutdown(&workout_state, &slot, &no_discovery()).await;

            let calls = peripheral.calls();
            let reset_at = calls.iter().position(|c| *c == reset()).unwrap();
            let after_reset = &calls[reset_at + 1..];
            assert!(
                !after_reset.iter().any(|c| matches!(c, Call::Write(..))),
                "{calls:?}"
            );
            assert!(after_reset.contains(&Call::Disconnect), "{calls:?}");
            assert_eq!(status.borrow().phase, Phase::Stopped);
            assert!(workout_state.take_running().await.is_none());
            assert!(slot.get().await.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_stops_discovery() {
        guard(async {
            let events = FakeDeviceEvents::new();
            let provider = FmsProvider::new(events.clone());
            provider
                .start_fms_discovery(mpsc::channel(8).0)
                .await
                .unwrap();
            let discovery = Slot::default();
            discovery.replace(Some(provider)).await;
            let no_trainer = Slot::<Trainer<FakePeripheral>>::default();

            shutdown(&WorkoutState::default(), &no_trainer, &discovery).await;

            assert_eq!(events.stops(), 1);
            assert!(!events.is_listening());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    #[ignore = "KNOWN_ISSUES: An exit during `connect_to_device` can leave the new link up"]
    async fn an_exit_during_a_connect_leaves_no_trainer_and_no_link() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            peripheral.set_connect(ConnectBehaviour::Hang);
            let connector = FakeConnector::new(&peripheral);
            let slot = Slot::default();
            let workout_state = WorkoutState::default();
            let exit = async {
                until(|| peripheral.count(&Call::Connect) == 1).await;
                shutdown(&workout_state, &slot, &no_discovery()).await;
                peripheral.release_connect();
            };

            let (_connected, ()) = tokio::join!(connect(&connector, &slot, &workout_state), exit);

            assert!(slot.get().await.is_none());
            assert!(!peripheral.is_connected().await.unwrap());
        })
        .await;
    }

    /**
     * Connects its one fake, whatever the id, and finds an FMS on it as `with_fms` says.
     */
    struct FakeConnector {
        peripheral: FakePeripheral,
        fms: FindFms,
    }

    /**
     * What `FakeConnector::find_fms` finds.
     */
    #[derive(Debug, Clone, Copy)]
    enum FindFms {
        Found,
        NotFound,
        /** Discovering the services times out */
        Fails,
    }

    impl FakeConnector {
        fn new(peripheral: &FakePeripheral) -> FakeConnector {
            FakeConnector {
                peripheral: peripheral.clone(),
                fms: FindFms::Found,
            }
        }

        fn with_fms(self, fms: FindFms) -> FakeConnector {
            FakeConnector { fms, ..self }
        }
    }

    #[async_trait]
    impl TrainerConnector for FakeConnector {
        type Peripheral = FakePeripheral;

        async fn connect(&self, _device_id: &str) -> Result<FakePeripheral, BluetoothError> {
            self.peripheral
                .connect()
                .await
                .map_err(|e| BluetoothError::DeviceConnectionFailed(e.to_string()))?;
            Ok(self.peripheral.clone())
        }

        async fn find_fms(
            &self,
            peripheral: &FakePeripheral,
        ) -> Result<Option<FitnessMachineService<FakePeripheral>>, ConnectionError> {
            match self.fms {
                FindFms::Found => Ok(FitnessMachineService::new(
                    peripheral.clone(),
                    fitness_machine_service(),
                )),
                FindFms::NotFound => Ok(None),
                FindFms::Fails => Err(ConnectionError::Timeout),
            }
        }
    }

    /**
     * `connect_trainer` through `connector`, with channels nobody reads.
     */
    async fn connect(
        connector: &FakeConnector,
        trainer: &Slot<Trainer<FakePeripheral>>,
        workout_state: &WorkoutState,
    ) -> AppResult<()> {
        let ride_data = RideDataChannel {
            sender: mpsc::channel(8).0,
        };
        let app_errors = AppErrorChannel {
            sender: mpsc::channel(8).0,
        };
        connect_trainer(
            "fake-trainer",
            connector,
            trainer,
            workout_state,
            &ride_data,
            &app_errors,
        )
        .await
    }

    /**
     * A trainer set up on `peripheral`, which has to answer the control point.
     */
    async fn trainer_on(peripheral: &FakePeripheral) -> Trainer<FakePeripheral> {
        let fms =
            FitnessMachineService::new(peripheral.clone(), fitness_machine_service()).unwrap();
        Trainer::setup(fms, mpsc::channel(8).0, Arc::new(|_| {}))
            .await
            .unwrap()
    }

    fn no_discovery() -> Slot<FmsProvider<FakeDeviceEvents>> {
        Slot::default()
    }

    async fn slot_with(peripheral: &FakePeripheral) -> Slot<Trainer<FakePeripheral>> {
        let slot = Slot::default();
        slot.replace(Some(trainer_on(peripheral).await)).await;
        slot
    }

    /**
     * Where a workout on the trainer in `slot` sets its targets.
     */
    async fn targets_of(slot: &Slot<Trainer<FakePeripheral>>) -> Arc<dyn TargetSink> {
        WorkoutTrainer::from(&slot.get().await.unwrap()).sink
    }

    /**
     * A workout state with a running workout that sets 200 W on `sink`, and its status.
     */
    async fn running_workout(
        sink: Arc<dyn TargetSink>,
    ) -> (WorkoutState, watch::Receiver<WorkoutStatus>) {
        let block = Block::SteadyState {
            duration_ms: 600_000,
            power: 1.0,
        };
        let handle = WorkoutHandle::start(WorkoutPlan::new(&[block], 200), sink);
        let status = handle.status();
        let workout_state = WorkoutState::default();
        workout_state.set_running(handle).await;
        (workout_state, status)
    }

    /**
     * A workout state with a 10 minute workout selected at 100 % FTP, not started.
     */
    async fn selected_workout() -> WorkoutState {
        let workout_state = WorkoutState::default();
        let block = Block::SteadyState {
            duration_ms: 600_000,
            power: 1.0,
        };
        workout_state.select(vec![block]).await.unwrap();
        workout_state
    }

    fn workout_finished() -> WorkoutFinishedChannel {
        WorkoutFinishedChannel {
            sender: mpsc::channel(4).0,
        }
    }

    fn request_control() -> Call {
        Call::Write(FMC_CONTROL_POINT_UUID, vec![0x00])
    }

    fn reset() -> Call {
        Call::Write(FMC_CONTROL_POINT_UUID, vec![0x01])
    }

    fn set_power_200() -> Call {
        Call::Write(FMC_CONTROL_POINT_UUID, vec![0x05, 0xC8, 0x00])
    }

    async fn until(condition: impl Fn() -> bool) {
        while !condition() {
            sleep(Duration::from_millis(10)).await;
        }
    }

    /**
     * Fails a test that deadlocks instead of hanging the suite.
     */
    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(60), test)
            .await
            .expect("deadlock or hang");
    }
}
