use velo_ftms::gatt::GattPeripheral;

use crate::{
    bluetooth::{
        device_context::{
            disconnect_best_effort, try_create_context, DeviceContext, DeviceEventSource,
            TrainerConnector,
        },
        fms_provider::FmsProvider,
    },
    commands::workout::WorkoutAppState,
    ride::trainer::Trainer,
};

use super::{
    channels::{AppErrorChannel, RideDataChannel},
    error::{AppError, AppResult},
    state::Slot,
};

const LOGGER_TARGET: &str = "Session";

/**
 * Returns the device context, creating it on first use. If creating it fails (e.g. no
 * adapter), the app keeps running and the next call tries again.
 */
pub async fn get_or_create_context(slot: &Slot<DeviceContext>) -> AppResult<DeviceContext> {
    slot.get_or_try_init(try_create_context)
        .await
        .map_err(AppError::BluetoothUnavailable)
}

/**
 * Returns the FMS provider, creating it (and the device context it needs) on first use.
 */
pub async fn get_or_create_provider(
    slot: &Slot<FmsProvider>,
    device_context: &Slot<DeviceContext>,
) -> AppResult<FmsProvider> {
    slot.get_or_try_init(|| async {
        let device_context = get_or_create_context(device_context).await?;
        Ok::<_, AppError>(FmsProvider::new(device_context))
    })
    .await
}

/**
 * Connects to the named device and makes it the app's trainer. The old trainer is shut down
 * first, which also stops the workout, so nothing writes to the trainer while the new one
 * requests control. A device without an FMS, or one whose setup fails, is disconnected again:
 * the trainer slot is the only record of a connection.
 */
pub async fn connect_trainer<C: TrainerConnector>(
    name: &str,
    connector: &C,
    trainer: &Slot<Trainer<C::Peripheral>>,
    workout_state: &WorkoutAppState,
    ride_data: &RideDataChannel,
    app_errors: &AppErrorChannel,
) -> AppResult<()> {
    // It may be the same peripheral, so shut down before connecting.
    replace_trainer(trainer, workout_state, None).await;

    let peripheral = connector.connect_by_name(name).await?;
    log::info!(target: &LOGGER_TARGET, "Connected to {name}.");

    let Some(fms) = connector.find_fms(&peripheral).await else {
        log::debug!(target: &LOGGER_TARGET, "{name} has no fitness machine service");
        disconnect_best_effort(&peripheral).await;
        return Err(AppError::UnsupportedDevice);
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
 */
pub async fn replace_trainer<P: GattPeripheral>(
    slot: &Slot<Trainer<P>>,
    workout_state: &WorkoutAppState,
    new_trainer: Option<Trainer<P>>,
) {
    stop_running_workout(workout_state).await;

    let new_id = new_trainer
        .as_ref()
        .map(|trainer| trainer.fms.peripheral_id());
    let Some(old_trainer) = slot.replace(new_trainer).await else {
        return;
    };

    let same_peripheral = new_id == Some(old_trainer.fms.peripheral_id());
    old_trainer.shutdown(!same_peripheral).await;
}

/**
 * Stops the running workout, if any. It sets targets on the current trainer, so this has to
 * happen before the trainer is replaced.
 */
pub async fn stop_running_workout(workout_state: &WorkoutAppState) {
    let handle = workout_state.lock().await.take_running();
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
    workout_state: &WorkoutAppState,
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

    #[tokio::test(start_paused = true)]
    async fn stopping_the_running_workout_stops_it_and_clears_it() {
        guard(async {
            let (workout_state, status) = running_workout(RecordingSink::new()).await;

            stop_running_workout(&workout_state).await;

            assert_eq!(status.borrow().phase, Phase::Stopped);
            assert!(workout_state.lock().await.take_running().is_none());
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
            let (workout_state, status) = running_workout(slot.get().await.unwrap().targets).await;
            let new_trainer = trainer_on(&new).await;

            replace_trainer(&slot, &workout_state, Some(new_trainer)).await;

            assert_eq!(status.borrow().phase, Phase::Stopped);
            assert_eq!(old.count(&reset()), 1);
            assert_eq!(old.count(&Call::Disconnect), 1);
            assert_eq!(new.count(&Call::Disconnect), 0);
            assert_eq!(
                slot.get().await.unwrap().fms.peripheral_id(),
                "other-trainer"
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_trainer_on_the_same_peripheral_keeps_the_link() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let slot = slot_with(&peripheral).await;
            let new_trainer = trainer_on(&peripheral).await;

            replace_trainer(&slot, &WorkoutAppState::default(), Some(new_trainer)).await;

            assert_eq!(peripheral.count(&reset()), 0);
            assert_eq!(peripheral.count(&Call::Disconnect), 0);
            assert!(peripheral.is_connected().await.unwrap());
            assert!(slot.get().await.unwrap().fms.has_control());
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
                &WorkoutAppState::default(),
            )
            .await
            .unwrap();

            assert_eq!(peripheral.count(&request_control()), 1);
            assert!(slot.get().await.unwrap().fms.has_control());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_reconnect_shuts_the_old_trainer_down_before_connecting() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let connector = FakeConnector::new(&peripheral);
            let slot = Slot::default();
            connect(&connector, &slot, &WorkoutAppState::default())
                .await
                .unwrap();
            let (workout_state, status) = running_workout(slot.get().await.unwrap().targets).await;

            connect(&connector, &slot, &workout_state).await.unwrap();

            let calls = peripheral.calls();
            let reset_at = calls.iter().position(|c| *c == reset()).unwrap();
            let disconnect_at = calls.iter().position(|c| *c == Call::Disconnect).unwrap();
            let reconnect_at = calls.iter().rposition(|c| *c == Call::Connect).unwrap();
            assert!(reset_at < disconnect_at, "{calls:?}");
            assert!(disconnect_at < reconnect_at, "{calls:?}");
            assert_eq!(peripheral.count(&Call::Connect), 2);
            assert_eq!(status.borrow().phase, Phase::Stopped);
            assert!(slot.get().await.unwrap().fms.has_control());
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

            let result = connect(
                &FakeConnector::new(&new),
                &slot,
                &WorkoutAppState::default(),
            )
            .await;

            assert!(
                matches!(
                    result,
                    Err(AppError::Connection(
                        ConnectionError::DeviceConnectionFailed
                    ))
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
                &FakeConnector::new(&peripheral).without_fms(),
                &slot,
                &WorkoutAppState::default(),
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
    async fn a_device_whose_setup_fails_is_disconnected_again() {
        guard(async {
            // Never answers Request Control.
            let peripheral = FakePeripheral::new();
            let slot = Slot::default();

            let result = connect(
                &FakeConnector::new(&peripheral),
                &slot,
                &WorkoutAppState::default(),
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
            let (workout_state, status) = running_workout(slot.get().await.unwrap().targets).await;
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
            assert!(workout_state.lock().await.take_running().is_none());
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

            shutdown(&WorkoutAppState::default(), &no_trainer, &discovery).await;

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
            let workout_state = WorkoutAppState::default();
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
     * Connects its one fake, whatever the name, and finds an FMS on it unless `without_fms`.
     */
    struct FakeConnector {
        peripheral: FakePeripheral,
        has_fms: bool,
    }

    impl FakeConnector {
        fn new(peripheral: &FakePeripheral) -> FakeConnector {
            FakeConnector {
                peripheral: peripheral.clone(),
                has_fms: true,
            }
        }

        fn without_fms(self) -> FakeConnector {
            FakeConnector {
                has_fms: false,
                ..self
            }
        }
    }

    #[async_trait]
    impl TrainerConnector for FakeConnector {
        type Peripheral = FakePeripheral;

        async fn connect_by_name(&self, _name: &str) -> Result<FakePeripheral, ConnectionError> {
            self.peripheral
                .connect()
                .await
                .map_err(|_| ConnectionError::DeviceConnectionFailed)?;
            Ok(self.peripheral.clone())
        }

        async fn find_fms(
            &self,
            peripheral: &FakePeripheral,
        ) -> Option<FitnessMachineService<FakePeripheral>> {
            if !self.has_fms {
                return None;
            }
            FitnessMachineService::new(peripheral.clone(), fitness_machine_service())
        }
    }

    /**
     * `connect_trainer` through `connector`, with channels nobody reads.
     */
    async fn connect(
        connector: &FakeConnector,
        trainer: &Slot<Trainer<FakePeripheral>>,
        workout_state: &WorkoutAppState,
    ) -> AppResult<()> {
        let ride_data = RideDataChannel {
            sender: mpsc::channel(8).0,
        };
        let app_errors = AppErrorChannel {
            sender: mpsc::channel(8).0,
        };
        connect_trainer(
            "Trainer",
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
     * A workout state with a running workout that sets 200 W on `sink`, and its status.
     */
    async fn running_workout(
        sink: Arc<dyn TargetSink>,
    ) -> (WorkoutAppState, watch::Receiver<WorkoutStatus>) {
        let block = Block::SteadyState {
            duration_ms: 600_000,
            power: 1.0,
        };
        let handle = WorkoutHandle::start(WorkoutPlan::new(&[block], 200), sink);
        let status = handle.status();
        let workout_state = WorkoutAppState::default();
        workout_state.lock().await.set_running(handle);
        (workout_state, status)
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
