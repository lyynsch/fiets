//! The devices connected last: remembered on each connect, forgotten on a disconnect, and
//! connected again when the app starts.

use std::future::Future;
use std::time::Duration;

use tokio::time::Instant;
use fiets_store::last_devices::{DeviceRole, LastDevices, RememberedDevices};

use crate::{
    app::{
        channels::{AppErrorChannel, BluetoothStatusChannel, MeasurementChannel},
        error::{AppError, AppResult},
        reconnects::{Reconnects, Search},
        state::Slot,
    },
    bluetooth::{
        device_context::{DeviceConnector, DeviceContext},
        discovery::DeviceKind,
        error::BluetoothError,
        peripheral::BlePeripheral,
    },
};

use super::devices::{
    get_or_create_context, reconnect_heart_rate_monitor, reconnect_trainer, TrainerSlots,
};

const LOGGER_TARGET: &str = "Session";
/**
 * How long the app keeps trying to connect the devices of the last run at startup, so a
 * trainer switched on just after the app still connects, and scanning ends once they are
 * really gone.
 */
const RECONNECT_WINDOW: Duration = Duration::from_secs(120);
/** How long a failed reconnect waits before the next try */
const RECONNECT_INTERVAL: Duration = Duration::from_secs(5);

/**
 * Remembers `device_id` as the device of `kind` to connect at the next start. The connection
 * doesn't depend on it, so a failure is only logged.
 */
pub async fn remember_device(last_devices: &LastDevices, kind: DeviceKind, device_id: &str) {
    if let Err(e) = last_devices.remember(role(kind), device_id).await {
        log::warn!(target: &LOGGER_TARGET, "Could not remember the {kind} {device_id}: {e}");
    }
}

/**
 * Forgets the device of `kind`, so the next start connects none: the rider disconnected it.
 * A failure is only logged.
 */
pub async fn forget_device(last_devices: &LastDevices, kind: DeviceKind) {
    if let Err(e) = last_devices.forget(role(kind)).await {
        log::warn!(target: &LOGGER_TARGET, "Could not forget the {kind}: {e}");
    }
}

/**
 * Connects the trainer and the heart rate monitor of the last run again, at startup, after
 * Bluetooth was set up. Scans meanwhile, since some platforms connect only to a device they
 * saw advertising. Failures are logged, not reported: `reconnects` has how each goes, for the
 * devices page, which also stops one through it.
 */
pub async fn reconnect_last_devices(
    last_devices: &LastDevices,
    reconnects: &Reconnects,
    device_context: &Slot<DeviceContext>,
    status: &BluetoothStatusChannel,
    devices: TrainerSlots<'_, BlePeripheral>,
    measurements: &MeasurementChannel,
    app_errors: &AppErrorChannel,
) {
    let remembered = match last_devices.get().await {
        Ok(remembered) => remembered,
        Err(e) => {
            log::warn!(target: &LOGGER_TARGET, "Could not read the devices to connect again: {e}");
            return;
        }
    };
    if remembered == RememberedDevices::default() {
        return;
    }
    let Ok(context) = get_or_create_context(device_context, status).await else {
        return;
    };

    let scanning = context.start_scan().await;
    if let Err(e) = &scanning {
        log::warn!(target: &LOGGER_TARGET, "Could not scan for the devices to connect again: {e}");
    }
    reconnect(
        &remembered,
        &context,
        devices,
        reconnects,
        measurements,
        app_errors,
    )
    .await;
    if scanning.is_ok() {
        if let Err(e) = context.stop_scan().await {
            log::warn!(target: &LOGGER_TARGET, "Could not stop scanning: {e}");
        }
    }
}

/**
 * Connects the `remembered` devices through `connector`, each one only while its slot is
 * empty, so a device the rider connects meanwhile wins. Tries each every
 * `RECONNECT_INTERVAL` for `RECONNECT_WINDOW`, both at once, and reports each to `reconnects`.
 */
async fn reconnect<C: DeviceConnector>(
    remembered: &RememberedDevices,
    connector: &C,
    devices: TrainerSlots<'_, C::Peripheral>,
    reconnects: &Reconnects,
    measurements: &MeasurementChannel,
    app_errors: &AppErrorChannel,
) {
    let trainer = async {
        if let Some(id) = &remembered.trainer {
            let search = reconnects.begin(DeviceKind::Trainer, id);
            let outcome = keep_trying(&search, id, || {
                when_advertising(connector, id, async {
                    reconnect_trainer(id, connector, devices, measurements, app_errors).await
                })
            })
            .await;
            reconnects.end(&search, outcome == Outcome::GaveUp);
        }
    };
    let heart_rate_monitor = async {
        if let Some(id) = &remembered.heart_rate_monitor {
            let search = reconnects.begin(DeviceKind::HeartRateMonitor, id);
            let outcome = keep_trying(&search, id, || {
                when_advertising(connector, id, async {
                    reconnect_heart_rate_monitor(
                        id,
                        connector,
                        devices.heart_rate_monitor,
                        devices.trainer,
                        measurements,
                    )
                    .await
                })
            })
            .await;
            reconnects.end(&search, outcome == Outcome::GaveUp);
        }
    };
    tokio::join!(trainer, heart_rate_monitor);
}

/**
 * Runs `attempt` if `connector` saw the device `device_id` advertising lately, else fails as
 * not found: on Linux a connect to a device that isn't there pauses the scan for up to
 * `CONNECT_TIMEOUT`, and trying both remembered devices every `RECONNECT_INTERVAL` would keep
 * it paused for the whole `RECONNECT_WINDOW`.
 */
async fn when_advertising<C: DeviceConnector>(
    connector: &C,
    device_id: &str,
    attempt: impl Future<Output = AppResult<bool>>,
) -> AppResult<bool> {
    if !connector.advertised_lately(device_id) {
        return Err(AppError::Bluetooth(BluetoothError::DeviceNotFound));
    }
    attempt.await
}

/** How `keep_trying` ended. */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /** It connected, or another device took the slot */
    Done,
    GaveUp,
    /** `Reconnects::stop` */
    Stopped,
}

/**
 * Calls `attempt` until it connected, found its slot taken, failed in a way trying again can't
 * help, `RECONNECT_WINDOW` passed or `search` was stopped, waiting `RECONNECT_INTERVAL` after
 * each failure. A stop ends the wait, not an attempt under way: a half-made connection would
 * be left behind.
 */
async fn keep_trying<Fut>(
    search: &Search,
    device_id: &str,
    mut attempt: impl FnMut() -> Fut,
) -> Outcome
where
    Fut: Future<Output = AppResult<bool>>,
{
    let kind = search.kind();
    let deadline = Instant::now() + RECONNECT_WINDOW;
    loop {
        if search.token.is_cancelled() {
            log::info!(target: &LOGGER_TARGET, "Stopped connecting the {kind} {device_id} again.");
            return Outcome::Stopped;
        }
        match attempt().await {
            Ok(true) => {
                log::info!(target: &LOGGER_TARGET, "Connected the {kind} {device_id} of the last run again.");
                return Outcome::Done;
            }
            Ok(false) => {
                log::info!(target: &LOGGER_TARGET, "Not connecting the {kind} {device_id} again: another one was connected.");
                return Outcome::Done;
            }
            Err(e) if !worth_trying_again(&e) => {
                log::info!(target: &LOGGER_TARGET, "Not connecting the {kind} {device_id} again: {e}");
                return Outcome::GaveUp;
            }
            Err(e) if Instant::now() + RECONNECT_INTERVAL >= deadline => {
                log::info!(target: &LOGGER_TARGET, "Gave up connecting the {kind} {device_id} again after {RECONNECT_WINDOW:?}: {e}");
                return Outcome::GaveUp;
            }
            Err(e) => {
                log::debug!(target: &LOGGER_TARGET, "Connecting the {kind} {device_id} again failed, trying again: {e}");
            }
        }
        tokio::select! {
            () = tokio::time::sleep(RECONNECT_INTERVAL) => {}
            () = search.token.cancelled() => {}
        }
    }
}

/**
 * Whether a reconnect that failed with `error` may work later: the device may be off, out of
 * range or not seen yet. Not when the app exits, the device is the other kind's or isn't one
 * of this kind.
 */
fn worth_trying_again(error: &AppError) -> bool {
    !matches!(
        error,
        AppError::ShuttingDown | AppError::DeviceInUse(_) | AppError::UnsupportedDevice(_)
    )
}

fn role(kind: DeviceKind) -> DeviceRole {
    match kind {
        DeviceKind::Trainer => DeviceRole::Trainer,
        DeviceKind::HeartRateMonitor => DeviceRole::HeartRateMonitor,
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::{broadcast, mpsc};
    use tokio::time::{sleep, timeout};
    use fiets_ftms::gatt::GattPeripheral as _;
    use fiets_ftms::testing::{Call, ConnectBehaviour, FakePeripheral};
    use fiets_ftms::uuids::FITNESS_MACHINE_SERVICE_UUID;

    use super::*;
    use crate::app::reconnects::{ReconnectState, ReconnectStatus};
    use crate::app::session::testing::*;
    use crate::ride::{
        connected_devices::ConnectedDevice, heart_rate_monitor::HeartRateMonitor, trainer::Trainer,
        workout::WorkoutState,
    };

    #[tokio::test(start_paused = true)]
    async fn the_remembered_trainer_and_heart_rate_monitor_connect_again() {
        guard(async {
            let trainer = FakePeripheral::new().with_control_point_responder();
            let hrm = FakePeripheral::new().with_id("fake-hrm");
            let slots = Slots::default();

            reconnect_through(&FakeConnector::new(&trainer).or(&hrm), &both(), &slots).await;

            assert!(slots.trainer.get().await.unwrap().has_control());
            assert_eq!(slots.reconnects.status(), ReconnectStatus::default());
            assert!(slots
                .monitor
                .get()
                .await
                .unwrap()
                .is_connected_to(&"fake-hrm"));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_remembered_connects_nothing() {
        guard(async {
            let trainer = FakePeripheral::new().with_control_point_responder();
            let slots = Slots::default();

            reconnect_through(
                &FakeConnector::new(&trainer),
                &RememberedDevices::default(),
                &slots,
            )
            .await;

            assert_eq!(trainer.count(&Call::Connect), 0);
            assert!(slots.trainer.get().await.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_that_is_not_there_is_tried_again_for_the_window_only() {
        // Longer than `guard` allows.
        timeout(Duration::from_secs(600), async {
            let trainer = FakePeripheral::new();
            trainer.set_connect(ConnectBehaviour::Fail);
            let started = Instant::now();

            let slots = Slots::default();
            reconnect_through(&FakeConnector::new(&trainer), &trainer_only(), &slots).await;

            assert_eq!(started.elapsed(), Duration::from_secs(115));
            assert_eq!(trainer.count(&Call::Connect), 24);
            let gave_up = slots.reconnects.status().trainer.unwrap();
            assert_eq!(gave_up.state, ReconnectState::GaveUp);
            assert_eq!(gave_up.device_id, "fake-trainer");
        })
        .await
        .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_is_connected_only_once_it_advertises() {
        guard(async {
            let trainer = FakePeripheral::new().with_control_point_responder();
            let slots = Slots::default();
            let connector = FakeConnector::new(&trainer);
            connector.set_advertising(false);
            let switch_on = async {
                sleep(RECONNECT_INTERVAL * 3).await;
                assert_eq!(trainer.count(&Call::Connect), 0, "not while it's silent");
                connector.set_advertising(true);
            };

            let remembered = trainer_only();
            tokio::join!(
                reconnect_through(&connector, &remembered, &slots),
                switch_on
            );

            assert!(slots.trainer.get().await.unwrap().has_control());
            assert_eq!(trainer.count(&Call::Connect), 1);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_switched_on_later_connects_on_the_next_try() {
        guard(async {
            let trainer = FakePeripheral::new().with_control_point_responder();
            trainer.set_connect(ConnectBehaviour::Fail);
            let slots = Slots::default();
            let switch_on = async {
                until(|| trainer.count(&Call::Connect) == 3).await;
                trainer.set_connect(ConnectBehaviour::Succeed);
            };

            let (connector, remembered) = (FakeConnector::new(&trainer), trainer_only());

            tokio::join!(
                reconnect_through(&connector, &remembered, &slots),
                switch_on
            );

            assert_eq!(trainer.count(&Call::Connect), 4);
            assert!(slots.trainer.get().await.unwrap().has_control());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_search_is_reported_and_stops_when_the_rider_stops_it() {
        guard(async {
            let trainer = FakePeripheral::new();
            trainer.set_connect(ConnectBehaviour::Fail);
            let slots = Slots::default();
            let stop = async {
                until(|| trainer.count(&Call::Connect) == 2).await;
                let searching = slots.reconnects.status().trainer.unwrap();
                assert_eq!(searching.state, ReconnectState::Searching);
                slots.reconnects.stop(DeviceKind::Trainer);
            };
            let started = Instant::now();

            let (connector, remembered) = (FakeConnector::new(&trainer), trainer_only());
            tokio::join!(reconnect_through(&connector, &remembered, &slots), stop);

            // Ended in the wait after the second try, not at the end of the window.
            assert!(started.elapsed() < RECONNECT_INTERVAL * 2);
            assert_eq!(trainer.count(&Call::Connect), 2);
            assert_eq!(slots.reconnects.status(), ReconnectStatus::default());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_that_is_not_a_trainer_is_not_tried_again() {
        guard(async {
            let device = FakePeripheral::new();
            let slots = Slots::default();

            reconnect_through(
                &FakeConnector::new(&device).without(FITNESS_MACHINE_SERVICE_UUID),
                &trainer_only(),
                &slots,
            )
            .await;

            assert_eq!(device.count(&Call::Connect), 1);
            assert!(slots.trainer.get().await.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_trainer_connected_already_is_kept() {
        guard(async {
            let chosen = FakePeripheral::new()
                .with_id("chosen-trainer")
                .with_control_point_responder();
            let remembered = FakePeripheral::new().with_control_point_responder();
            let slots = Slots {
                trainer: slot_with(&chosen).await,
                ..Slots::default()
            };

            reconnect_through(&FakeConnector::new(&remembered), &trainer_only(), &slots).await;

            assert_eq!(remembered.count(&Call::Connect), 0);
            assert_eq!(chosen.count(&Call::Disconnect), 0);
            assert_eq!(
                slots.trainer.get().await.unwrap().peripheral_id(),
                "chosen-trainer"
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_trainer_chosen_while_reconnecting_wins_and_the_remembered_one_disconnects() {
        guard(async {
            let remembered = FakePeripheral::new().with_control_point_responder();
            remembered.set_connect(ConnectBehaviour::Hang);
            let chosen = FakePeripheral::new()
                .with_id("chosen-trainer")
                .with_control_point_responder();
            let slots = Slots::default();
            let choose = async {
                until(|| remembered.count(&Call::Connect) == 1).await;
                connect_trainer_to(
                    "chosen-trainer",
                    &FakeConnector::new(&chosen),
                    &slots.trainer,
                    &slots.monitor,
                    &slots.workout_state,
                )
                .await
                .unwrap();
                remembered.release_connect();
            };

            let connector = FakeConnector::new(&remembered);
            let devices = trainer_only();

            tokio::join!(reconnect_through(&connector, &devices, &slots), choose);

            assert_eq!(remembered.count(&Call::Connect), 1);
            assert_eq!(remembered.count(&Call::Disconnect), 1);
            assert!(!remembered.is_connected().await.unwrap());
            assert_eq!(chosen.count(&Call::Disconnect), 0);
            let trainer = slots.trainer.get().await.unwrap();
            assert_eq!(trainer.peripheral_id(), "chosen-trainer");
            assert!(trainer.has_control());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_trainer_s_device_is_not_connected_again_as_the_heart_rate_monitor() {
        guard(async {
            let trainer = FakePeripheral::new()
                .with_id("fake-trainer")
                .with_control_point_responder();
            let slots = Slots {
                trainer: slot_with(&trainer).await,
                ..Slots::default()
            };
            let remembered = RememberedDevices {
                trainer: None,
                heart_rate_monitor: Some("fake-trainer".into()),
            };
            let connects = trainer.count(&Call::Connect);

            reconnect_through(&FakeConnector::new(&trainer), &remembered, &slots).await;

            assert_eq!(trainer.count(&Call::Connect), connects);
            assert_eq!(trainer.count(&Call::Disconnect), 0);
            assert!(slots.monitor.get().await.is_none());
        })
        .await;
    }

    #[derive(Default)]
    struct Slots {
        trainer: Slot<Trainer<FakePeripheral>>,
        monitor: Slot<HeartRateMonitor<FakePeripheral>>,
        workout_state: WorkoutState,
        reconnects: Reconnects,
    }

    /**
     * `reconnect` into `slots`, with channels nobody reads.
     */
    async fn reconnect_through(
        connector: &FakeConnector,
        remembered: &RememberedDevices,
        slots: &Slots,
    ) {
        let measurements = MeasurementChannel {
            sender: broadcast::channel(8).0,
        };
        let app_errors = AppErrorChannel {
            sender: mpsc::channel(8).0,
        };
        let devices = TrainerSlots {
            trainer: &slots.trainer,
            heart_rate_monitor: &slots.monitor,
            workout_state: &slots.workout_state,
        };
        reconnect(
            remembered,
            connector,
            devices,
            &slots.reconnects,
            &measurements,
            &app_errors,
        )
        .await;
    }

    fn both() -> RememberedDevices {
        RememberedDevices {
            trainer: Some("fake-trainer".into()),
            heart_rate_monitor: Some("fake-hrm".into()),
        }
    }

    fn trainer_only() -> RememberedDevices {
        RememberedDevices {
            trainer: Some("fake-trainer".into()),
            heart_rate_monitor: None,
        }
    }
}
