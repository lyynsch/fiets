use std::time::Duration;

use fiets_ftms::gatt::GattPeripheral;
use tauri::{AppHandle, Emitter as _, Manager as _, Runtime};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{mpsc::Receiver, watch};
use tokio::time::{interval, Instant, MissedTickBehavior};

use crate::{
    bluetooth::discovery::{DiscoveredDevice, DiscoveryEvent},
    ipc::{
        device::{BluetoothDevice, BluetoothStatusDto, ReconnectStatusDto},
        intervals::IntervalsStatusDto,
        sync::SyncStatusDto,
        recording::RecordingUpdate,
        ride::MeasurementEvent,
        workout::WorkoutProgressDto,
    },
    ride::{
        connected_devices::ConnectedDevice, heart_rate_monitor::HeartRateMonitor,
        measurement::unix_time_ms, trainer::Trainer, workout::WorkoutState,
    },
};

use super::{
    channels::{DeviceListChannel, Receivers},
    device_list::{DeviceList, ScanClock},
    events::{
        APP_ERROR, BLUETOOTH_STATUS, DEVICES_UPDATED, HEART_RATE, INTERVALS_STATUS,
        RECONNECT_STATUS, RECORDING_UPDATE, RIDE_DATA, SYNC_STATUS, WORKOUT_STATUS,
    },
    intervals::IntervalsService,
    pending_errors::PendingAppErrors,
    session::connected_devices,
    state::Slot,
    sync::SyncService,
};

/**
 * Emits the intervals.icu connection's status whenever it changes, until the app exits.
 */
pub fn spawn_intervals_emitter<R: Runtime>(handle: &AppHandle<R>, intervals: &IntervalsService) {
    let mut status = intervals.subscribe();
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        while status.changed().await.is_ok() {
            let dto = IntervalsStatusDto::from(&*status.borrow_and_update());
            if let Err(e) = handle.emit(INTERVALS_STATUS, dto) {
                log::error!("Failed to emit the intervals.icu status: {e}");
            }
        }
    });
}

/**
 * Emits the sync status whenever it changes, until the app exits.
 */
pub fn spawn_sync_emitter<R: Runtime>(handle: &AppHandle<R>, sync: &SyncService) {
    let mut status = sync.subscribe();
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        while status.changed().await.is_ok() {
            let dto = SyncStatusDto::from(&*status.borrow_and_update());
            if let Err(e) = handle.emit(SYNC_STATUS, dto) {
                log::error!("Failed to emit the sync status: {e}");
            }
        }
    });
}

/** How often the device list looks for devices that went unseen for too long */
const UNSEEN_CHECK_INTERVAL: Duration = Duration::from_secs(5);

/**
 * Starts one task per channel that emits what it receives to the frontend. They run until
 * the app exits. Called from `setup`, which has no runtime context, hence
 * `tauri::async_runtime::spawn`.
 */
pub fn spawn_emitters<R: Runtime>(handle: &AppHandle<R>, receivers: Receivers) {
    let Receivers {
        mut measurements,
        discovered,
        mut app_errors,
        mut bluetooth_status,
        mut reconnect_status,
        mut recording_updates,
    } = receivers;

    // Held until the frontend listens and takes them (`PendingAppErrors`), emitted after that.
    let app_error_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(app_error) = app_errors.recv().await {
            let pending = app_error_handle.state::<PendingAppErrors>();
            let Some(app_error) = pending.hold_or_pass(app_error) else {
                continue;
            };
            if let Err(e) = app_error_handle.emit(APP_ERROR, &app_error) {
                log::error!("Failed to emit app error '{app_error}': {e}");
            }
        }
    });

    // A watch, like the Bluetooth status: progress that comes in faster than it's emitted is
    // skipped, the latest is always emitted.
    let workout_handle = handle.clone();
    let mut workout_progress = handle.state::<WorkoutState>().progress_changes();
    tauri::async_runtime::spawn(async move {
        while workout_progress.changed().await.is_ok() {
            let Some(progress) = workout_progress.borrow_and_update().clone() else {
                continue;
            };
            let progress = WorkoutProgressDto::from(&progress);
            if let Err(e) = workout_handle.emit(WORKOUT_STATUS, progress) {
                log::error!("Failed to emit the workout status: {e}");
            }
        }
    });

    // A watch only keeps the latest status, so a quick off and on can reach the frontend as
    // just "on". That is all it needs to show.
    let bluetooth_status_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        while bluetooth_status.changed().await.is_ok() {
            let status = BluetoothStatusDto::from(*bluetooth_status.borrow_and_update());
            if let Err(e) = bluetooth_status_handle.emit(BLUETOOTH_STATUS, status) {
                log::error!("Failed to emit the Bluetooth status: {e}");
            }
        }
    });

    let reconnect_status_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        while reconnect_status.changed().await.is_ok() {
            let status = ReconnectStatusDto::from(&*reconnect_status.borrow_and_update());
            if let Err(e) = reconnect_status_handle.emit(RECONNECT_STATUS, status) {
                log::error!("Failed to emit the reconnect status: {e}");
            }
        }
    });

    // The recorder subscribes to the measurements on its own, so this task only feeds the
    // frontend.
    let measurement_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let measurement = match measurements.recv().await {
                Ok(measurement) => measurement,
                Err(RecvError::Lagged(missed)) => {
                    log::warn!("Skipped {missed} measurements for the frontend");
                    continue;
                }
                Err(RecvError::Closed) => break,
            };
            let emitted = match MeasurementEvent::new(&measurement, unix_time_ms()) {
                MeasurementEvent::RideData(data) => measurement_handle.emit(RIDE_DATA, data),
                MeasurementEvent::HeartRate(data) => measurement_handle.emit(HEART_RATE, data),
            };
            if let Err(e) = emitted {
                log::error!("Failed to emit a measurement: {e}");
            }
        }
    });

    let recording_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(update) = recording_updates.recv().await {
            if let Err(e) = recording_handle.emit(RECORDING_UPDATE, RecordingUpdate::from(update)) {
                log::error!("Failed to emit a recording update: {e}");
            }
        }
    });

    let devices_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let trainers = devices_handle.state::<Slot<Trainer>>();
        let monitors = devices_handle.state::<Slot<HeartRateMonitor>>();
        let device_list = devices_handle.state::<DeviceListChannel>();
        follow_devices(discovered, &trainers, &monitors, |devices| {
            // Before the event, so a page that reads it after the event has this list or a
            // newer one.
            device_list.sender.send_replace(devices.clone());
            if let Err(e) = devices_handle.emit(DEVICES_UPDATED, devices) {
                log::error!("Failed to emit device info: {e}");
            }
        })
        .await;
    });
}

/**
 * Keeps the list of discovered devices and passes it to `emit` whenever discovery reports a
 * device or something new about it, whenever a device leaves it, unseen for `MAX_UNSEEN`
 * while discovery ran (the devices in use stay), and whenever the trainer or the heart rate
 * monitor is replaced or its link goes up or down, even if no listed device changed: the
 * device in use may not be listed (`get_devices_in_use`). Runs until `discovered` closes.
 */
async fn follow_devices<P: GattPeripheral>(
    mut discovered: Receiver<DiscoveryEvent<P::Id>>,
    trainers: &Slot<Trainer<P>>,
    monitors: &Slot<HeartRateMonitor<P>>,
    emit: impl Fn(Vec<BluetoothDevice>),
) {
    let mut devices = DeviceList::new();
    let mut clock = ScanClock::default();
    let mut unseen_checks = interval(UNSEEN_CHECK_INTERVAL);
    unseen_checks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut trainer = Followed::new(trainers).await;
    let mut monitor = Followed::new(monitors).await;
    loop {
        let change = tokio::select! {
            event = discovered.recv() => match event {
                Some(DiscoveryEvent::Seen(device)) => DeviceChange::Seen(device),
                Some(DiscoveryEvent::Stopped) => {
                    clock.stop(Instant::now());
                    continue;
                }
                None => break,
            },
            _ = unseen_checks.tick() => DeviceChange::Check,
            changed = trainer.changed() => match changed {
                Ok(()) => DeviceChange::InUse,
                Err(_) => break,
            },
            changed = monitor.changed() => match changed {
                Ok(()) => DeviceChange::InUse,
                Err(_) => break,
            },
        };

        let connected = connected_devices(trainers, monitors).await;
        let mut changed = false;
        match change {
            DeviceChange::Seen(found) => {
                let now = Instant::now();
                clock.run(now);
                let is_connected = connected.is_connected(found.kind, &found.info.id);
                let device = BluetoothDevice::from_discovered(&found, is_connected);
                changed |= devices.update(found.info.id, found.kind, device, clock.now(now));
            }
            DeviceChange::Check => {
                changed |= devices.remove_unseen(clock.now(Instant::now()), |kind, id| {
                    connected.is_connected(kind, id)
                });
            }
            // A device in use changed.
            DeviceChange::InUse => changed = true,
        }
        changed |= devices.set_connected(|kind, id| connected.is_connected(kind, id));
        if changed {
            emit(devices.devices());
        }
    }
}

/**
 * What `follow_devices` woke up for.
 */
enum DeviceChange<Id> {
    Seen(DiscoveredDevice<Id>),
    /** Time to look for devices that went unseen */
    Check,
    InUse,
}

/**
 * A slot `follow_devices` follows: when its device is replaced, and when the device's link goes
 * up or down.
 */
struct Followed<'a, T> {
    slot: &'a Slot<T>,
    changes: watch::Receiver<u64>,
    // The current device's, None without one.
    link_up: Option<watch::Receiver<bool>>,
    // The slot changed, but `link_up` is still the old device's.
    replaced: bool,
}

impl<'a, T: ConnectedDevice + Clone> Followed<'a, T> {
    async fn new(slot: &'a Slot<T>) -> Followed<'a, T> {
        let changes = slot.changes();
        let link_up = slot.get().await.map(|device| device.link_up_changes());
        Followed {
            slot,
            changes,
            link_up,
            replaced: false,
        }
    }

    /**
     * Waits until the device is replaced, or its link goes up or down. An error once the slot
     * is gone. Cancel safe: a replacement noticed by a cancelled call is reported by the next.
     */
    async fn changed(&mut self) -> Result<(), watch::error::RecvError> {
        if !self.replaced {
            tokio::select! {
                changed = self.changes.changed() => {
                    changed?;
                    self.replaced = true;
                }
                () = link_change(&mut self.link_up) => return Ok(()),
            }
        }
        self.link_up = self.slot.get().await.map(|device| device.link_up_changes());
        self.replaced = false;
        Ok(())
    }
}

/**
 * Waits until the device's link goes up or down. Never ready without a device, or once its
 * service is gone.
 */
async fn link_change(link_up: &mut Option<watch::Receiver<bool>>) {
    let Some(receiver) = link_up else {
        return std::future::pending().await;
    };
    if receiver.changed().await.is_err() {
        *link_up = None;
        std::future::pending::<()>().await;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use btleplug::api::BDAddr;
    use fiets_ftms::fitness_machine_service::FitnessMachineService;
    use fiets_ftms::heart_rate_service::HeartRateService;
    use fiets_ftms::link_supervisor::no_link_drops;
    use fiets_ftms::testing::{fitness_machine_service, heart_rate_service, FakePeripheral};
    use fiets_ftms::uuids::{FITNESS_MACHINE_SERVICE_UUID, HEART_RATE_SERVICE_UUID};
    use tokio::sync::{broadcast, mpsc};
    use tokio::time::{sleep, timeout};
    use uuid::Uuid;

    use super::*;
    use crate::app::device_list::MAX_UNSEEN;
    use crate::bluetooth::device_context::DeviceInfo;
    use crate::ipc::device::DeviceKindDto;

    /** Every list `follow_devices` emitted. */
    type Emitted = Arc<Mutex<Vec<Vec<BluetoothDevice>>>>;

    #[tokio::test(start_paused = true)]
    async fn the_trainer_s_device_is_connected_while_the_trainer_s_link_is_up() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let trainers = Arc::new(Slot::default());
            let (infos, emitted) = follow(&trainers, &Arc::default());

            infos.send(advertising(peripheral.id())).await.unwrap();
            until(|| connected(&emitted) == Some(false)).await;

            trainers.replace(Some(trainer_on(&peripheral).await)).await;
            until(|| connected(&emitted) == Some(true)).await;

            // After the supervisor's first check, which would reconnect right away.
            sleep(Duration::from_millis(10)).await;
            peripheral.drop_link();
            until(|| connected(&emitted) == Some(false)).await;
            until(|| connected(&emitted) == Some(true)).await;

            trainers.replace(None).await;
            until(|| connected(&emitted) == Some(false)).await;
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn another_device_is_not_connected() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let trainers = Arc::new(Slot::default());
            trainers.replace(Some(trainer_on(&peripheral).await)).await;
            let (infos, emitted) = follow(&trainers, &Arc::default());

            infos.send(advertising("other-trainer")).await.unwrap();

            until(|| connected(&emitted) == Some(false)).await;
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_heart_rate_monitor_s_device_is_connected_while_its_link_is_up() {
        guard(async {
            let peripheral = FakePeripheral::new().with_id("fake-hrm");
            let monitors = Arc::new(Slot::default());
            let (infos, emitted) = follow(&Arc::default(), &monitors);

            infos
                .send(advertising_service("fake-hrm", HEART_RATE_SERVICE_UUID))
                .await
                .unwrap();
            until(|| connected(&emitted) == Some(false)).await;
            assert_eq!(kind(&emitted), Some(DeviceKindDto::HeartRateMonitor));

            monitors.replace(Some(monitor_on(&peripheral).await)).await;
            until(|| connected(&emitted) == Some(true)).await;

            peripheral.end_streams();
            until(|| connected(&emitted) == Some(false)).await;

            // A monitor that isn't in the slot doesn't count, even after its supervisor
            // subscribed again (within one 2 s check).
            monitors.replace(None).await;
            sleep(Duration::from_secs(3)).await;
            infos
                .send(advertising_service("fake-hrm", HEART_RATE_SERVICE_UUID))
                .await
                .unwrap();
            sleep(Duration::from_millis(10)).await;
            assert_eq!(connected(&emitted), Some(false));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_in_use_that_isn_t_listed_still_sends_the_list() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let trainers = Arc::new(Slot::default());
            let (_infos, emitted) = follow(&trainers, &Arc::default());

            trainers.replace(Some(trainer_on(&peripheral).await)).await;
            until(|| !emitted.lock().unwrap().is_empty()).await;
            trainers.replace(None).await;
            until(|| emitted.lock().unwrap().len() >= 2).await;

            assert!(emitted.lock().unwrap().iter().all(Vec::is_empty));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_unseen_while_discovery_runs_leaves_the_list() {
        guard(async {
            let (infos, emitted) = follow(&Arc::default(), &Arc::default());
            infos.send(advertising("kickr")).await.unwrap();
            until(|| connected(&emitted) == Some(false)).await;

            sleep(Duration::from_secs(40)).await;
            infos.send(advertising("kickr")).await.unwrap();
            sleep(Duration::from_secs(40)).await;
            assert_eq!(
                emitted.lock().unwrap().last().unwrap().len(),
                1,
                "seen again"
            );

            sleep(MAX_UNSEEN).await;
            assert!(emitted.lock().unwrap().last().unwrap().is_empty());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_stays_while_discovery_is_stopped() {
        guard(async {
            let (infos, emitted) = follow(&Arc::default(), &Arc::default());
            infos.send(advertising("kickr")).await.unwrap();
            infos.send(DiscoveryEvent::Stopped).await.unwrap();

            sleep(MAX_UNSEEN * 10).await;
            assert_eq!(emitted.lock().unwrap().last().unwrap().len(), 1);

            infos.send(advertising("other")).await.unwrap();
            sleep(MAX_UNSEEN + UNSEEN_CHECK_INTERVAL * 2).await;
            assert!(
                emitted.lock().unwrap().last().unwrap().is_empty(),
                "unseen since"
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_trainer_in_use_stays_listed_unseen() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let trainers = Arc::new(Slot::default());
            trainers.replace(Some(trainer_on(&peripheral).await)).await;
            let (infos, emitted) = follow(&trainers, &Arc::default());
            infos.send(advertising(peripheral.id())).await.unwrap();
            until(|| connected(&emitted) == Some(true)).await;

            sleep(MAX_UNSEEN * 2).await;

            assert_eq!(connected(&emitted), Some(true));
        })
        .await;
    }

    /**
     * Runs `follow_devices` on `trainers`. Returns where to send device infos, and every list
     * it emitted.
     */
    fn follow(
        trainers: &Arc<Slot<Trainer<FakePeripheral>>>,
        monitors: &Arc<Slot<HeartRateMonitor<FakePeripheral>>>,
    ) -> (mpsc::Sender<DiscoveryEvent<&'static str>>, Emitted) {
        let (infos, infos_rx) = mpsc::channel(8);
        let emitted = Arc::new(Mutex::new(vec![]));
        let (trainers, monitors, sink) = (trainers.clone(), monitors.clone(), emitted.clone());
        tokio::spawn(async move {
            follow_devices(infos_rx, &trainers, &monitors, |devices| {
                sink.lock().unwrap().push(devices)
            })
            .await;
        });
        (infos, emitted)
    }

    /**
     * Whether the one device in the last emitted list is connected.
     */
    fn connected(emitted: &Mutex<Vec<Vec<BluetoothDevice>>>) -> Option<bool> {
        let emitted = emitted.lock().unwrap();
        let devices = emitted.last()?;
        assert_eq!(devices.len(), 1, "{devices:?}");
        Some(devices[0].is_connected)
    }

    /**
     * The kind of the one device in the last emitted list.
     */
    fn kind(emitted: &Mutex<Vec<Vec<BluetoothDevice>>>) -> Option<DeviceKindDto> {
        let emitted = emitted.lock().unwrap();
        Some(emitted.last()?.first()?.kind)
    }

    /**
     * A trainer as discovery reports it: it advertises the FTMS UUID, without service data.
     */
    fn advertising(id: &'static str) -> DiscoveryEvent<&'static str> {
        advertising_service(id, FITNESS_MACHINE_SERVICE_UUID)
    }

    /**
     * A device that advertises `service`, which discovery must pass on.
     */
    fn advertising_service(id: &'static str, service: Uuid) -> DiscoveryEvent<&'static str> {
        let device = DiscoveredDevice::classify(DeviceInfo {
            id,
            name: Some(String::from("KICKR")),
            address: BDAddr::default(),
            services: vec![service],
            service_data: HashMap::new(),
        })
        .unwrap();
        DiscoveryEvent::Seen(device)
    }

    async fn trainer_on(peripheral: &FakePeripheral) -> Trainer<FakePeripheral> {
        let fms =
            FitnessMachineService::new(peripheral.clone(), fitness_machine_service()).unwrap();
        Trainer::setup(
            fms,
            no_link_drops(),
            broadcast::channel(8).0,
            Arc::new(|_| {}),
        )
        .await
        .unwrap()
    }

    async fn monitor_on(peripheral: &FakePeripheral) -> HeartRateMonitor<FakePeripheral> {
        let hrs = HeartRateService::new(peripheral.clone(), heart_rate_service()).unwrap();
        HeartRateMonitor::setup(hrs, no_link_drops(), broadcast::channel(8).0)
            .await
            .unwrap()
    }

    async fn until(condition: impl Fn() -> bool) {
        while !condition() {
            sleep(Duration::from_millis(10)).await;
        }
    }

    /**
     * Fails a test that deadlocks instead of hanging the suite (paused time jumps to it).
     */
    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(3_600), test)
            .await
            .expect("deadlock or hang");
    }
}
