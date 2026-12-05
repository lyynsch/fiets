//! Bluetooth and the devices: the context and discovery, connecting and replacing the
//! trainer and the heart rate monitor.

use std::future::Future;
use std::time::Duration;

use fliets_ftms::gatt::{GattPeripheral, GattService};
use fliets_ftms::link_supervisor::LinkDrops;

use crate::{
    app::{
        channels::{AppErrorChannel, BluetoothStatusChannel, MeasurementChannel},
        error::{AppError, AppResult},
        state::Slot,
    },
    bluetooth::{
        adapter_state::{status_after_failed_setup, BluetoothStatus},
        device_context::{
            disconnect_best_effort, try_create_context, DeviceConnector, DeviceContext,
        },
        discovery::{DeviceDiscovery, DeviceKind},
        error::BluetoothError,
    },
    ride::{
        connected_devices::ConnectedDevices, heart_rate_monitor::HeartRateMonitor,
        trainer::Trainer, workout::WorkoutState,
    },
};

use super::workouts::stop_running_workout;

const LOGGER_TARGET: &str = "Session";
/**
 * How often setting up Bluetooth is tried again while it fails, so the status follows a problem
 * that went away (bluetoothd started, an adapter plugged in) without waiting for a command.
 */
const SETUP_RETRY_INTERVAL: Duration = Duration::from_secs(15);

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
                context.follow_events(status.sender.clone()).await;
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
 * Sets Bluetooth up at startup, and while that fails, tries again every `SETUP_RETRY_INTERVAL`
 * until it works or a command set it up. Only the first failure goes to `report`; the status
 * shows why it still fails.
 */
pub async fn set_up_bluetooth(
    slot: &Slot<DeviceContext>,
    status: &BluetoothStatusChannel,
    report: impl FnOnce(AppError),
) {
    retry_until_ok(
        || get_or_create_context(slot, status),
        SETUP_RETRY_INTERVAL,
        report,
    )
    .await;
    log::info!(target: &LOGGER_TARGET, "Initialized Bluetooth");
}

/**
 * Calls `attempt` until it succeeds, waiting `interval` after each failure. Gives the first
 * error to `report` and logs the later ones.
 */
async fn retry_until_ok<T, E: std::fmt::Display, Fut>(
    mut attempt: impl FnMut() -> Fut,
    interval: Duration,
    report: impl FnOnce(E),
) -> T
where
    Fut: Future<Output = Result<T, E>>,
{
    let mut report = Some(report);
    loop {
        match attempt().await {
            Ok(value) => return value,
            Err(e) => match report.take() {
                Some(report) => {
                    log::error!(target: &LOGGER_TARGET, "{e} Trying again every {interval:?}.");
                    report(e);
                }
                None => log::debug!(target: &LOGGER_TARGET, "Still failing: {e}"),
            },
        }
        tokio::time::sleep(interval).await;
    }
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
 * Returns device discovery, creating it (and the device context it needs) on first use. Fails
 * like `get_usable_context` while Bluetooth is off or not allowed.
 */
pub async fn get_or_create_discovery(
    slot: &Slot<DeviceDiscovery>,
    device_context: &Slot<DeviceContext>,
    status: &BluetoothStatusChannel,
) -> AppResult<DeviceDiscovery> {
    let discovery = slot
        .get_or_try_init(|| async {
            let device_context = get_or_create_context(device_context, status).await?;
            Ok::<_, AppError>(DeviceDiscovery::new(device_context))
        })
        .await?;
    check_usable(*status.sender.borrow())?;
    Ok(discovery)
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
 * The heart rate monitor's device is refused before anything changes, so its link stays up.
 * A trainer set up after the exit closed the slot is shut down instead (see `shutdown`).
 */
pub async fn connect_trainer<C: DeviceConnector>(
    device_id: &str,
    connector: &C,
    trainer: &Slot<Trainer<C::Peripheral>>,
    heart_rate_monitor: &Slot<HeartRateMonitor<C::Peripheral>>,
    workout_state: &WorkoutState,
    measurements: &MeasurementChannel,
    app_errors: &AppErrorChannel,
) -> AppResult<()> {
    let devices = TrainerSlots {
        trainer,
        heart_rate_monitor,
        workout_state,
    };
    connect_trainer_as(
        ConnectMode::Replace,
        device_id,
        connector,
        devices,
        measurements,
        app_errors,
    )
    .await?;
    Ok(())
}

/**
 * Like `connect_trainer`, but only while there is no trainer: connects again to the trainer
 * remembered from the last run. Returns false, and leaves the slot alone, if it has a trainer
 * already or got one (or lost one) while connecting, which the rider chose meanwhile.
 */
pub async fn reconnect_trainer<C: DeviceConnector>(
    device_id: &str,
    connector: &C,
    devices: TrainerSlots<'_, C::Peripheral>,
    measurements: &MeasurementChannel,
    app_errors: &AppErrorChannel,
) -> AppResult<bool> {
    connect_trainer_as(
        ConnectMode::IfEmpty,
        device_id,
        connector,
        devices,
        measurements,
        app_errors,
    )
    .await
}

/**
 * What connecting the trainer needs besides the connector and the channels.
 */
pub struct TrainerSlots<'a, P: GattPeripheral> {
    pub trainer: &'a Slot<Trainer<P>>,
    pub heart_rate_monitor: &'a Slot<HeartRateMonitor<P>>,
    pub workout_state: &'a WorkoutState,
}

impl<P: GattPeripheral> Clone for TrainerSlots<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: GattPeripheral> Copy for TrainerSlots<'_, P> {}

/**
 * Whether a connect replaces the device in the slot (the rider asked for it) or leaves a slot
 * alone that has a device or changed while connecting (a reconnect at startup).
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnectMode {
    Replace,
    IfEmpty,
}

/**
 * `connect_trainer` or `reconnect_trainer`. True if the new trainer is in the slot.
 */
async fn connect_trainer_as<C: DeviceConnector>(
    mode: ConnectMode,
    device_id: &str,
    connector: &C,
    devices: TrainerSlots<'_, C::Peripheral>,
    measurements: &MeasurementChannel,
    app_errors: &AppErrorChannel,
) -> AppResult<bool> {
    let TrainerSlots {
        trainer,
        heart_rate_monitor,
        workout_state,
    } = devices;
    let change = trainer
        .begin_change(device_id)
        .await
        .ok_or(AppError::ShuttingDown)?;
    refuse_in_use(
        device_id,
        heart_rate_monitor.get().await.map(|m| m.peripheral_id()),
        heart_rate_monitor.is_changing_to(device_id),
        DeviceKind::HeartRateMonitor,
    )?;
    let changes = trainer.changes();
    match mode {
        // It may be the same peripheral, so shut down before connecting.
        ConnectMode::Replace => replace_trainer(trainer, workout_state, None).await,
        ConnectMode::IfEmpty => {
            if trainer.get().await.is_some() {
                return Ok(false);
            }
        }
    }

    let new_trainer = connect_and_set_up(device_id, connector, |fms, drops| {
        Trainer::setup(
            fms,
            drops,
            measurements.sender.clone(),
            app_errors.trainer_errors(),
        )
    })
    .await?;
    if change.is_closed() {
        log::info!(target: &LOGGER_TARGET, "Exiting, shutting the new trainer down.");
        new_trainer.shutdown(true).await;
        return Err(AppError::ShuttingDown);
    }
    if mode == ConnectMode::IfEmpty && changes.has_changed().unwrap_or(true) {
        log::info!(target: &LOGGER_TARGET, "Another trainer was chosen meanwhile, shutting {device_id} down.");
        let in_use = trainer.get().await.map(|t| t.peripheral_id());
        new_trainer
            .shutdown(in_use != Some(new_trainer.peripheral_id()))
            .await;
        return Ok(false);
    }
    replace_trainer(trainer, workout_state, Some(new_trainer)).await;
    log::debug!(target: &LOGGER_TARGET, "Trainer added to app state.");
    Ok(true)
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
 * Connects to the device `device_id` and makes it the app's heart rate monitor, replacing the
 * old one. The trainer and the workout aren't affected. A device without a Heart Rate Service,
 * one whose services can't be read, or one that can't be subscribed to, is disconnected again:
 * the slot is the only record of the connection. The trainer's device is refused before
 * anything changes, so its link stays up. A monitor set up after the exit closed the slot is
 * shut down instead (see `shutdown`).
 */
pub async fn connect_heart_rate_monitor<C: DeviceConnector>(
    device_id: &str,
    connector: &C,
    monitor: &Slot<HeartRateMonitor<C::Peripheral>>,
    trainer: &Slot<Trainer<C::Peripheral>>,
    measurements: &MeasurementChannel,
) -> AppResult<()> {
    connect_heart_rate_monitor_as(
        ConnectMode::Replace,
        device_id,
        connector,
        monitor,
        trainer,
        measurements,
    )
    .await?;
    Ok(())
}

/**
 * Like `connect_heart_rate_monitor`, but only while there is no monitor: connects again to the
 * monitor remembered from the last run. Returns false, and leaves the slot alone, if it has a
 * monitor already or got one (or lost one) while connecting.
 */
pub async fn reconnect_heart_rate_monitor<C: DeviceConnector>(
    device_id: &str,
    connector: &C,
    monitor: &Slot<HeartRateMonitor<C::Peripheral>>,
    trainer: &Slot<Trainer<C::Peripheral>>,
    measurements: &MeasurementChannel,
) -> AppResult<bool> {
    connect_heart_rate_monitor_as(
        ConnectMode::IfEmpty,
        device_id,
        connector,
        monitor,
        trainer,
        measurements,
    )
    .await
}

/**
 * `connect_heart_rate_monitor` or `reconnect_heart_rate_monitor`. True if the new monitor is
 * in the slot.
 */
async fn connect_heart_rate_monitor_as<C: DeviceConnector>(
    mode: ConnectMode,
    device_id: &str,
    connector: &C,
    monitor: &Slot<HeartRateMonitor<C::Peripheral>>,
    trainer: &Slot<Trainer<C::Peripheral>>,
    measurements: &MeasurementChannel,
) -> AppResult<bool> {
    let change = monitor
        .begin_change(device_id)
        .await
        .ok_or(AppError::ShuttingDown)?;
    refuse_in_use(
        device_id,
        trainer.get().await.map(|t| t.peripheral_id()),
        trainer.is_changing_to(device_id),
        DeviceKind::Trainer,
    )?;
    let changes = monitor.changes();
    match mode {
        // It may be the same peripheral, so shut down before connecting.
        ConnectMode::Replace => replace_heart_rate_monitor(monitor, None).await,
        ConnectMode::IfEmpty => {
            if monitor.get().await.is_some() {
                return Ok(false);
            }
        }
    }

    let new_monitor = connect_and_set_up(device_id, connector, |hrs, drops| {
        HeartRateMonitor::setup(hrs, drops, measurements.sender.clone())
    })
    .await?;
    if change.is_closed() {
        log::info!(target: &LOGGER_TARGET, "Exiting, shutting the new heart rate monitor down.");
        new_monitor.shutdown(true).await;
        return Err(AppError::ShuttingDown);
    }
    if mode == ConnectMode::IfEmpty && changes.has_changed().unwrap_or(true) {
        log::info!(target: &LOGGER_TARGET, "Another heart rate monitor was chosen meanwhile, shutting {device_id} down.");
        let in_use = monitor.get().await.map(|m| m.peripheral_id());
        new_monitor
            .shutdown(in_use != Some(new_monitor.peripheral_id()))
            .await;
        return Ok(false);
    }
    replace_heart_rate_monitor(monitor, Some(new_monitor)).await;
    log::debug!(target: &LOGGER_TARGET, "Heart rate monitor added to app state.");
    Ok(true)
}

/**
 * Refuses to connect `device_id` when it is the peripheral `in_use`, which the app uses as
 * `kind`, or the other kind is `connecting` to it. Connecting it as the other kind would find
 * the wrong service and disconnect it. The caller began its own change first, so of two
 * connects to one device as both kinds at once, at least one sees the other.
 */
fn refuse_in_use(
    device_id: &str,
    in_use: Option<impl std::fmt::Display>,
    connecting: bool,
    kind: DeviceKind,
) -> AppResult<()> {
    if connecting || in_use.is_some_and(|id| id.to_string() == device_id) {
        return Err(AppError::DeviceInUse(kind));
    }
    Ok(())
}

/**
 * Connects to the device `device_id`, finds its service `S` and sets it up with `set_up`,
 * which also gets the adapter's reports that the device disconnected, taken before the setup
 * so none is missed. A
 * device without a usable `S`, one whose services can't be read, or one whose setup fails, is
 * disconnected again: only a slot records a connection, and the caller fills it with what this
 * returns.
 */
async fn connect_and_set_up<C, S, T, E, Fut>(
    device_id: &str,
    connector: &C,
    set_up: impl FnOnce(S, LinkDrops) -> Fut,
) -> AppResult<T>
where
    C: DeviceConnector,
    S: GattService<C::Peripheral>,
    Fut: Future<Output = Result<T, E>>,
    AppError: From<E>,
{
    let peripheral = connector.connect(device_id).await?;
    log::info!(target: &LOGGER_TARGET, "Connected to {device_id}.");
    let drops = connector.link_drops(&peripheral);

    let set_up_device = async {
        let services = connector.discover_services(&peripheral).await?;
        let Some(service) = S::find(&peripheral, services) else {
            log::debug!(target: &LOGGER_TARGET, "{device_id} has no {}", S::KIND);
            return Err(AppError::UnsupportedDevice(S::KIND));
        };
        Ok(set_up(service, drops).await?)
    };
    let result = set_up_device.await;
    if result.is_err() {
        disconnect_best_effort(&peripheral).await;
    }
    result
}

/**
 * Sets the new heart rate monitor (or none) and shuts the old one down, which disconnects it
 * unless the new monitor uses the same peripheral.
 */
pub async fn replace_heart_rate_monitor<P: GattPeripheral>(
    slot: &Slot<HeartRateMonitor<P>>,
    new_monitor: Option<HeartRateMonitor<P>>,
) {
    let new_id = new_monitor.as_ref().map(HeartRateMonitor::peripheral_id);
    let Some(old_monitor) = slot.replace_after(new_monitor, async {}).await else {
        return;
    };

    let same_peripheral = new_id == Some(old_monitor.peripheral_id());
    old_monitor.shutdown(!same_peripheral).await;
}

/**
 * The current trainer and heart rate monitor, to mark the discovered devices that are connected
 * (`ConnectedDevices::is_connected`).
 */
pub async fn connected_devices<P: GattPeripheral>(
    trainer: &Slot<Trainer<P>>,
    heart_rate_monitor: &Slot<HeartRateMonitor<P>>,
) -> ConnectedDevices<P> {
    ConnectedDevices {
        trainer: trainer.get().await,
        heart_rate_monitor: heart_rate_monitor.get().await,
    }
}

#[cfg(test)]
mod tests {
    use fliets_ftms::connectivity::ConnectionError;
    use fliets_ftms::gatt::ServiceKind;
    use fliets_ftms::testing::{Call, ConnectBehaviour, FakePeripheral};
    use fliets_ftms::uuids::{
        FITNESS_MACHINE_SERVICE_UUID, HEART_RATE_SERVICE_UUID, HRC_MEASUREMENT_UUID,
    };
    use fliets_workout::runner::Phase;

    use super::*;
    use crate::app::session::testing::*;
    use crate::ride::connected_devices::ConnectedDevice;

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

    #[tokio::test(start_paused = true)]
    async fn setup_is_tried_again_until_it_works_and_reports_the_first_failure_only() {
        let started = tokio::time::Instant::now();
        let mut attempts = 0;
        let mut reported = Vec::new();

        let value = retry_until_ok(
            || {
                attempts += 1;
                let attempt = attempts;
                async move {
                    if attempt < 3 {
                        Err(format!("failure {attempt}"))
                    } else {
                        Ok(attempt)
                    }
                }
            },
            Duration::from_secs(15),
            |e| reported.push(e),
        )
        .await;

        assert_eq!(value, 3);
        assert_eq!(reported, ["failure 1"]);
        assert_eq!(started.elapsed(), Duration::from_secs(30));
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
                &FakeConnector::new(&peripheral).without(FITNESS_MACHINE_SERVICE_UUID),
                &slot,
                &WorkoutState::default(),
            )
            .await;

            assert!(
                matches!(
                    result,
                    Err(AppError::UnsupportedDevice(ServiceKind::FitnessMachine))
                ),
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
                &FakeConnector::new(&peripheral).with_failing_discovery(),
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
    async fn connecting_a_heart_rate_monitor_leaves_the_trainer_and_the_workout_alone() {
        guard(async {
            let trainer = FakePeripheral::new().with_control_point_responder();
            let slot = slot_with(&trainer).await;
            // Kept until the end: dropping the state would abort the workout.
            let (_workout_state, status) = running_workout(targets_of(&slot).await).await;
            let hrm = FakePeripheral::new().with_id("fake-hrm");
            let monitors = Slot::default();

            connect_monitor(&FakeConnector::new(&hrm), &monitors)
                .await
                .unwrap();

            assert_eq!(hrm.count(&Call::Subscribe(HRC_MEASUREMENT_UUID)), 1);
            assert!(monitors.get().await.unwrap().is_connected_to(&"fake-hrm"));
            assert_eq!(status.borrow().phase, Phase::Running);
            assert_eq!(trainer.count(&Call::Disconnect), 0);
            assert!(slot.get().await.unwrap().has_control());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn connecting_a_trainer_leaves_the_heart_rate_monitor_connected() {
        guard(async {
            let hrm = FakePeripheral::new().with_id("fake-hrm");
            let monitors = Slot::default();
            connect_monitor(&FakeConnector::new(&hrm), &monitors)
                .await
                .unwrap();
            let trainer = FakePeripheral::new().with_control_point_responder();

            connect(
                &FakeConnector::new(&trainer),
                &Slot::default(),
                &WorkoutState::default(),
            )
            .await
            .unwrap();

            assert_eq!(hrm.count(&Call::Disconnect), 0);
            assert!(monitors.get().await.unwrap().is_connected_to(&"fake-hrm"));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn another_heart_rate_monitor_replaces_and_disconnects_the_old_one() {
        guard(async {
            let old = FakePeripheral::new().with_id("fake-hrm");
            let new = FakePeripheral::new().with_id("other-hrm");
            let monitors = Slot::default();
            connect_monitor(&FakeConnector::new(&old), &monitors)
                .await
                .unwrap();

            connect_monitor(&FakeConnector::new(&new), &monitors)
                .await
                .unwrap();

            assert_eq!(old.count(&Call::Disconnect), 1);
            assert_eq!(new.count(&Call::Disconnect), 0);
            assert_eq!(monitors.get().await.unwrap().peripheral_id(), "other-hrm");
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_heart_rate_monitor_s_device_is_refused_as_the_trainer_and_stays_connected() {
        guard(async {
            let hrm = FakePeripheral::new().with_id("fake-hrm");
            let monitors = Slot::default();
            connect_monitor(&FakeConnector::new(&hrm), &monitors)
                .await
                .unwrap();
            let trainer = FakePeripheral::new().with_control_point_responder();
            let trainers = slot_with(&trainer).await;

            let result = connect_trainer_to(
                "fake-hrm",
                &FakeConnector::new(&hrm).without(FITNESS_MACHINE_SERVICE_UUID),
                &trainers,
                &monitors,
                &WorkoutState::default(),
            )
            .await;

            assert!(
                matches!(
                    result,
                    Err(AppError::DeviceInUse(DeviceKind::HeartRateMonitor))
                ),
                "{result:?}"
            );
            assert_eq!(hrm.count(&Call::Connect), 1);
            assert_eq!(hrm.count(&Call::Disconnect), 0);
            assert!(monitors.get().await.unwrap().is_connected_to(&"fake-hrm"));
            assert_eq!(trainer.count(&Call::Disconnect), 0);
            assert!(trainers.get().await.unwrap().has_control());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_trainer_s_device_is_refused_as_the_heart_rate_monitor_and_stays_connected() {
        guard(async {
            let trainer = FakePeripheral::new()
                .with_id("fake-trainer")
                .with_control_point_responder();
            let trainers = slot_with(&trainer).await;
            let hrm = FakePeripheral::new().with_id("fake-hrm");
            let monitors = Slot::default();
            connect_monitor(&FakeConnector::new(&hrm), &monitors)
                .await
                .unwrap();

            let result = connect_monitor_to(
                "fake-trainer",
                &FakeConnector::new(&trainer),
                &monitors,
                &trainers,
            )
            .await;

            assert!(
                matches!(result, Err(AppError::DeviceInUse(DeviceKind::Trainer))),
                "{result:?}"
            );
            assert_eq!(trainer.count(&Call::Disconnect), 0);
            assert!(trainers.get().await.unwrap().has_control());
            assert_eq!(hrm.count(&Call::Disconnect), 0);
            assert!(monitors.get().await.unwrap().is_connected_to(&"fake-hrm"));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_still_connecting_as_one_kind_is_refused_as_the_other() {
        guard(async {
            let device = FakePeripheral::new().with_control_point_responder();
            device.set_connect(ConnectBehaviour::Hang);
            let connector = FakeConnector::new(&device);
            let (trainers, monitors) = (Slot::default(), Slot::default());
            let workout_state = WorkoutState::default();
            let as_monitor = async {
                until(|| device.count(&Call::Connect) == 1).await;
                let refused =
                    connect_monitor_to("fake-trainer", &connector, &monitors, &trainers).await;
                device.release_connect();
                refused
            };

            let (as_trainer, as_monitor) = tokio::join!(
                connect_trainer_to(
                    "fake-trainer",
                    &connector,
                    &trainers,
                    &monitors,
                    &workout_state
                ),
                as_monitor
            );

            assert!(
                matches!(as_monitor, Err(AppError::DeviceInUse(DeviceKind::Trainer))),
                "{as_monitor:?}"
            );
            as_trainer.unwrap();
            assert_eq!(device.count(&Call::Connect), 1);
            assert_eq!(device.count(&Call::Disconnect), 0);
            assert!(monitors.get().await.is_none());
            assert!(trainers.get().await.unwrap().has_control());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_without_a_heart_rate_service_is_disconnected_again() {
        guard(async {
            let peripheral = FakePeripheral::new();
            let monitors = Slot::default();

            let result = connect_monitor(
                &FakeConnector::new(&peripheral).without(HEART_RATE_SERVICE_UUID),
                &monitors,
            )
            .await;

            assert!(
                matches!(
                    result,
                    Err(AppError::UnsupportedDevice(ServiceKind::HeartRate))
                ),
                "{result:?}"
            );
            assert_eq!(peripheral.count(&Call::Disconnect), 1);
            assert!(monitors.get().await.is_none());
        })
        .await;
    }
}
