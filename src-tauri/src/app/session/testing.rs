//! The fakes and helpers the session's tests share.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use btleplug::api::Service;
use fiets_ftms::connectivity::ConnectionError;
use fiets_ftms::fitness_machine_service::FitnessMachineService;
use fiets_ftms::gatt::GattPeripheral as _;
use fiets_ftms::link_supervisor::{no_link_drops, LinkDrops};
use fiets_ftms::testing::{fitness_machine_service, heart_rate_service, Call, FakePeripheral};
use fiets_ftms::uuids::FMC_CONTROL_POINT_UUID;
use fiets_store::workout_library::WorkoutLibrary;
use fiets_workout::{
    plan::WorkoutPlan,
    record::Measurement,
    runner::{WorkoutHandle, WorkoutStatus},
    target::TargetSink,
    testing::MemoryJournal,
    workout_parser::{Block, Workout},
};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::{sleep, timeout};
use uuid::Uuid;

use crate::{
    app::{
        channels::{AppErrorChannel, MeasurementChannel},
        error::AppResult,
        state::Slot,
    },
    bluetooth::{
        device_context::DeviceConnector, discovery::DeviceDiscovery, error::BluetoothError,
        testing::FakeDeviceEvents,
    },
    ride::{
        heart_rate_monitor::HeartRateMonitor,
        recordings::{RecorderSetup, Recordings},
        trainer::Trainer,
        workout::{Selection, WorkoutState, WorkoutTrainer},
    },
};

use super::{connect_heart_rate_monitor, connect_trainer};

/**
 * Connects its fake, whatever the id, or one added with `or` that has the id. Each has an FMS
 * and a Heart Rate Service unless `without` or `with_failing_discovery` say otherwise.
 */
pub(crate) struct FakeConnector {
    peripheral: FakePeripheral,
    others: Vec<FakePeripheral>,
    /** None: discovering the services times out */
    services: Option<BTreeSet<Service>>,
    /** What `advertised_lately` answers */
    advertising: Arc<AtomicBool>,
}

impl FakeConnector {
    pub(crate) fn new(peripheral: &FakePeripheral) -> FakeConnector {
        FakeConnector {
            peripheral: peripheral.clone(),
            others: Vec::new(),
            services: Some(BTreeSet::from([
                fitness_machine_service(),
                heart_rate_service(),
            ])),
            advertising: Arc::new(AtomicBool::new(true)),
        }
    }

    /**
     * Whether its devices count as advertising lately (`advertised_lately`), true at first.
     */
    pub(crate) fn set_advertising(&self, advertising: bool) {
        self.advertising.store(advertising, Ordering::SeqCst);
    }

    /**
     * Also connects `peripheral`, for its own id.
     */
    pub(crate) fn or(mut self, peripheral: &FakePeripheral) -> FakeConnector {
        self.others.push(peripheral.clone());
        self
    }

    pub(crate) fn without(mut self, uuid: Uuid) -> FakeConnector {
        if let Some(services) = self.services.as_mut() {
            services.retain(|service| service.uuid != uuid);
        }
        self
    }

    pub(crate) fn with_failing_discovery(self) -> FakeConnector {
        FakeConnector {
            services: None,
            ..self
        }
    }
}

#[async_trait]
impl DeviceConnector for FakeConnector {
    type Peripheral = FakePeripheral;

    async fn connect(&self, device_id: &str) -> Result<FakePeripheral, BluetoothError> {
        let peripheral = self
            .others
            .iter()
            .find(|p| p.id() == device_id)
            .unwrap_or(&self.peripheral);
        peripheral
            .connect()
            .await
            .map_err(|e| BluetoothError::DeviceConnectionFailed(e.to_string()))?;
        Ok(peripheral.clone())
    }

    fn link_drops(&self, _peripheral: &FakePeripheral) -> LinkDrops {
        no_link_drops()
    }

    fn advertised_lately(&self, _device_id: &str) -> bool {
        self.advertising.load(Ordering::SeqCst)
    }

    async fn discover_services(
        &self,
        _peripheral: &FakePeripheral,
    ) -> Result<BTreeSet<Service>, ConnectionError> {
        self.services.clone().ok_or(ConnectionError::Timeout)
    }
}

/**
 * `connect_trainer` through `connector`, without a heart rate monitor, with channels nobody
 * reads.
 */
pub(crate) async fn connect(
    connector: &FakeConnector,
    trainer: &Slot<Trainer<FakePeripheral>>,
    workout_state: &WorkoutState,
) -> AppResult<()> {
    connect_trainer_to(
        "fake-trainer",
        connector,
        trainer,
        &Slot::default(),
        workout_state,
    )
    .await
}

/**
 * `connect_trainer` to `device_id` through `connector`, with channels nobody reads.
 */
pub(crate) async fn connect_trainer_to(
    device_id: &str,
    connector: &FakeConnector,
    trainer: &Slot<Trainer<FakePeripheral>>,
    monitors: &Slot<HeartRateMonitor<FakePeripheral>>,
    workout_state: &WorkoutState,
) -> AppResult<()> {
    let measurements = MeasurementChannel {
        sender: broadcast::channel(8).0,
    };
    let app_errors = AppErrorChannel {
        sender: mpsc::channel(8).0,
    };
    connect_trainer(
        device_id,
        connector,
        trainer,
        monitors,
        workout_state,
        &measurements,
        &app_errors,
    )
    .await
}

/**
 * `connect_heart_rate_monitor` through `connector`, without a trainer, with a channel nobody
 * reads.
 */
pub(crate) async fn connect_monitor(
    connector: &FakeConnector,
    monitors: &Slot<HeartRateMonitor<FakePeripheral>>,
) -> AppResult<()> {
    connect_monitor_to("fake-hrm", connector, monitors, &Slot::default()).await
}

/**
 * `connect_heart_rate_monitor` to `device_id` through `connector`, with a channel nobody reads.
 */
pub(crate) async fn connect_monitor_to(
    device_id: &str,
    connector: &FakeConnector,
    monitors: &Slot<HeartRateMonitor<FakePeripheral>>,
    trainers: &Slot<Trainer<FakePeripheral>>,
) -> AppResult<()> {
    let measurements = MeasurementChannel {
        sender: broadcast::channel(8).0,
    };
    connect_heart_rate_monitor(device_id, connector, monitors, trainers, &measurements).await
}

/**
 * A trainer set up on `peripheral`, which has to answer the control point.
 */
pub(crate) async fn trainer_on(peripheral: &FakePeripheral) -> Trainer<FakePeripheral> {
    let fms = FitnessMachineService::new(peripheral.clone(), fitness_machine_service()).unwrap();
    Trainer::setup(
        fms,
        no_link_drops(),
        broadcast::channel(8).0,
        Arc::new(|_| {}),
    )
    .await
    .unwrap()
}

pub(crate) fn no_discovery() -> Slot<DeviceDiscovery<FakeDeviceEvents>> {
    Slot::default()
}

pub(crate) async fn slot_with(peripheral: &FakePeripheral) -> Slot<Trainer<FakePeripheral>> {
    let slot = Slot::default();
    slot.replace(Some(trainer_on(peripheral).await)).await;
    slot
}

/**
 * Where a workout on the trainer in `slot` sets its targets.
 */
pub(crate) async fn targets_of(slot: &Slot<Trainer<FakePeripheral>>) -> Arc<dyn TargetSink> {
    WorkoutTrainer::from(&slot.get().await.unwrap()).sink
}

/**
 * A workout state with a running workout that sets 200 W on `sink`, and its status.
 */
pub(crate) async fn running_workout(
    sink: Arc<dyn TargetSink>,
) -> (WorkoutState, watch::Receiver<WorkoutStatus>) {
    let block = Block::SteadyState {
        duration_ms: 600_000,
        power: 1.0,
        cadence: None,
    };
    let handle = WorkoutHandle::start(WorkoutPlan::new(&[block], 200), sink);
    let status = handle.status();
    let workout_state = WorkoutState::default();
    workout_state.set_running(handle).await;
    (workout_state, status)
}

/**
 * A library in a new database in a temp dir. Real time: the database runs on a thread.
 */
pub(crate) fn library() -> (tempfile::TempDir, WorkoutLibrary) {
    let (dir, store) = store();
    (dir, store.library)
}

pub(crate) fn store() -> (tempfile::TempDir, fiets_store::Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = fiets_store::Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
    (dir, store)
}

/**
 * Records into a `MemoryJournal`, without measurements.
 */
pub(crate) fn recorder() -> Recordings<MemoryJournal> {
    recorder_into(MemoryJournal::new())
}

pub(crate) fn recorder_into(journal: Arc<MemoryJournal>) -> Recordings<MemoryJournal> {
    recorder_of(journal, broadcast::channel(16).0)
}

pub(crate) fn recorder_of(
    journal: Arc<MemoryJournal>,
    measurements: broadcast::Sender<Measurement>,
) -> Recordings<MemoryJournal> {
    Recordings::new(RecorderSetup {
        journal,
        measurements,
        errors: Arc::new(|_| {}),
        live_updates: mpsc::channel(64).0,
    })
}

/**
 * A workout state with a 10 minute workout selected at 100 % FTP, not started.
 */
pub(crate) async fn selected_workout() -> WorkoutState {
    let workout_state = WorkoutState::default();
    let block = Block::SteadyState {
        duration_ms: 600_000,
        power: 1.0,
        cadence: None,
    };
    let selection = Selection {
        library_id: None,
        planned_id: None,
        workout: Workout {
            name: "Ten minutes".into(),
            blocks: vec![block],
            cues: vec![],
        },
    };
    workout_state.select(selection).await.unwrap();
    workout_state
}

pub(crate) fn request_control() -> Call {
    Call::Write(FMC_CONTROL_POINT_UUID, vec![0x00])
}

pub(crate) fn reset() -> Call {
    Call::Write(FMC_CONTROL_POINT_UUID, vec![0x01])
}

pub(crate) fn set_power_200() -> Call {
    Call::Write(FMC_CONTROL_POINT_UUID, vec![0x05, 0xC8, 0x00])
}

pub(crate) async fn until(condition: impl Fn() -> bool) {
    while !condition() {
        sleep(Duration::from_millis(10)).await;
    }
}

/**
 * Fails a test that deadlocks instead of hanging the suite.
 */
pub(crate) async fn guard(test: impl std::future::Future<Output = ()>) {
    timeout(Duration::from_secs(60), test)
        .await
        .expect("deadlock or hang");
}
