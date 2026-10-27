use std::future::Future;
use std::path::Path;
use std::time::Duration;

use velo_ftms::gatt::{GattPeripheral, GattService};
use velo_store::workout_library::{LibraryEntry, LibraryWorkout, WorkoutId, WorkoutLibrary};
use velo_workout::recorder::{RecordFallback, RecordingJournal};
use velo_workout::workout_parser::{Workout, WorkoutParser, WorkoutParserError};

use crate::{
    bluetooth::{
        adapter_state::status_after_failed_setup,
        device_context::{
            disconnect_best_effort, try_create_context, DeviceConnector, DeviceContext,
            DeviceEventSource,
        },
        discovery::DeviceDiscovery,
        dto::BluetoothStatus,
        error::BluetoothError,
    },
    ride::{
        connected_devices::ConnectedDevices,
        heart_rate_monitor::HeartRateMonitor,
        recordings::Recordings,
        trainer::Trainer,
        workout::{Selection, WorkoutState, WorkoutTrainer},
    },
};

use super::{
    channels::{AppErrorChannel, BluetoothStatusChannel, MeasurementChannel},
    error::{AppError, AppResult},
    state::Slot,
};

const LOGGER_TARGET: &str = "Session";
/**
 * How long `shutdown` waits for the workouts' records to reach the database before it keeps
 * them in the fallback instead. Within the exit hook's 3 s (`EXIT_TIMEOUT` in lib.rs).
 */
const RECORDINGS_LIMIT: Duration = Duration::from_secs(2);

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
 */
pub async fn connect_trainer<C: DeviceConnector>(
    device_id: &str,
    connector: &C,
    trainer: &Slot<Trainer<C::Peripheral>>,
    workout_state: &WorkoutState,
    measurements: &MeasurementChannel,
    app_errors: &AppErrorChannel,
) -> AppResult<()> {
    // It may be the same peripheral, so shut down before connecting.
    replace_trainer(trainer, workout_state, None).await;

    let new_trainer = connect_and_set_up(device_id, connector, |fms| {
        Trainer::setup(
            fms,
            measurements.sender.clone(),
            app_errors.trainer_errors(),
        )
    })
    .await?;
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
 * Connects to the device `device_id` and makes it the app's heart rate monitor, replacing the
 * old one. The trainer and the workout aren't affected. A device without a Heart Rate Service,
 * one whose services can't be read, or one that can't be subscribed to, is disconnected again:
 * the slot is the only record of the connection.
 */
pub async fn connect_heart_rate_monitor<C: DeviceConnector>(
    device_id: &str,
    connector: &C,
    monitor: &Slot<HeartRateMonitor<C::Peripheral>>,
    measurements: &MeasurementChannel,
) -> AppResult<()> {
    // It may be the same peripheral, so shut down before connecting.
    replace_heart_rate_monitor(monitor, None).await;

    let new_monitor = connect_and_set_up(device_id, connector, |hrs| {
        HeartRateMonitor::setup(hrs, measurements.sender.clone())
    })
    .await?;
    replace_heart_rate_monitor(monitor, Some(new_monitor)).await;
    log::debug!(target: &LOGGER_TARGET, "Heart rate monitor added to app state.");
    Ok(())
}

/**
 * Connects to the device `device_id`, finds its service `S` and sets it up with `set_up`. A
 * device without a usable `S`, one whose services can't be read, or one whose setup fails, is
 * disconnected again: only a slot records a connection, and the caller fills it with what this
 * returns.
 */
async fn connect_and_set_up<C, S, T, E, Fut>(
    device_id: &str,
    connector: &C,
    set_up: impl FnOnce(S) -> Fut,
) -> AppResult<T>
where
    C: DeviceConnector,
    S: GattService<C::Peripheral>,
    Fut: Future<Output = Result<T, E>>,
    AppError: From<E>,
{
    let peripheral = connector.connect(device_id).await?;
    log::info!(target: &LOGGER_TARGET, "Connected to {device_id}.");

    let set_up_device = async {
        let services = connector.discover_services(&peripheral).await?;
        let Some(service) = S::find(&peripheral, services) else {
            log::debug!(target: &LOGGER_TARGET, "{device_id} has no {}", S::KIND);
            return Err(AppError::UnsupportedDevice(S::KIND));
        };
        Ok(set_up(service).await?)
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

/**
 * Starts the selected workout on the current trainer, recorded in `recordings`. The trainer slot
 * is held meanwhile, so a `replace_trainer` either happens first (the workout runs on the new
 * trainer, or fails without one) or stops this workout. The workout starts whether or not the
 * database works.
 */
pub async fn start_workout<P: GattPeripheral, J: RecordingJournal>(
    ftp: u16,
    workout_state: &WorkoutState,
    trainer: &Slot<Trainer<P>>,
    recordings: &Recordings<J>,
) -> AppResult<()> {
    let trainer = trainer.read().await;
    let trainer = trainer.as_ref().map(WorkoutTrainer::from);
    workout_state.start(ftp, trainer, recordings).await?;
    Ok(())
}

/**
 * Adds a workout file to the library, or finds it there from an earlier import. The file is
 * read once: the parser and the library get the same bytes, so the library recognizes the file
 * by exactly what was parsed. A file that doesn't parse isn't stored. Without a `<name>` the
 * workout is named after the file.
 */
pub async fn import_workout(file: &Path, library: &WorkoutLibrary) -> AppResult<LibraryEntry> {
    let xml = tokio::fs::read_to_string(file)
        .await
        .map_err(WorkoutParserError::from)?;
    let file_name = file
        .file_stem()
        .map_or_else(|| "Workout".into(), |stem| stem.to_string_lossy());
    let workout = WorkoutParser::new().parse(&xml, &file_name)?;

    let entry = library.import(xml.as_bytes(), &workout).await?;
    log::info!(target: &LOGGER_TARGET, "Imported {} as workout {}", file.display(), entry.id.0);
    Ok(entry)
}

/**
 * Makes a library workout the one the next start runs, and returns it. Rejected while a
 * workout is running.
 */
pub async fn select_workout(
    id: WorkoutId,
    library: &WorkoutLibrary,
    workout_state: &WorkoutState,
) -> AppResult<LibraryWorkout> {
    let workout = library.get(id).await?;
    let selection = Selection {
        library_id: Some(id.0),
        workout: Workout {
            name: workout.entry.name.clone(),
            blocks: workout.blocks.clone(),
        },
    };
    workout_state.select(selection).await?;
    Ok(workout)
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
 * it out of ERG, gives up control and disconnects), and meanwhile disconnects the heart rate
 * monitor and waits for the workout's record to reach the database. Then stops discovery. A
 * record that doesn't make it within `RECORDINGS_LIMIT` goes to `fallback` (a file beside the
 * database in the app), which the next start imports.
 */
pub async fn shutdown<
    P: GattPeripheral,
    E: DeviceEventSource,
    J: RecordingJournal,
    F: RecordFallback,
>(
    workout_state: &WorkoutState,
    recordings: &Recordings<J>,
    trainer: &Slot<Trainer<P>>,
    heart_rate_monitor: &Slot<HeartRateMonitor<P>>,
    discovery: &Slot<DeviceDiscovery<E>>,
    fallback: &F,
) {
    // At the same time, to stay within the exit hook's limit.
    tokio::join!(
        replace_trainer(trainer, workout_state, None),
        replace_heart_rate_monitor(heart_rate_monitor, None),
        keep_recordings(recordings, fallback),
    );
    if let Some(discovery) = discovery.get().await {
        discovery.stop().await;
    }
    log::info!(target: &LOGGER_TARGET, "Session shut down.");
}

/**
 * Waits for the workouts' records, and keeps the ones the database didn't take in time.
 */
async fn keep_recordings<J: RecordingJournal, F: RecordFallback>(
    recordings: &Recordings<J>,
    fallback: &F,
) {
    for unsaved in recordings.finished(RECORDINGS_LIMIT).await {
        if let Err(e) = fallback.keep(&unsaved) {
            log::error!(
                target: &LOGGER_TARGET,
                "Could not keep the record of {:?}; the next start recovers its journal: {e}",
                unsaved.header.workout_name
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::time::Duration;

    use async_trait::async_trait;
    use btleplug::api::Service;
    use tokio::sync::{broadcast, mpsc, watch};
    use tokio::time::{sleep, timeout};
    use uuid::Uuid;
    use velo_ftms::connectivity::ConnectionError;
    use velo_ftms::fitness_machine_service::FitnessMachineService;
    use velo_ftms::gatt::ServiceKind;
    use velo_ftms::testing::{
        fitness_machine_service, heart_rate_service, Call, ConnectBehaviour, FakePeripheral,
    };
    use velo_ftms::uuids::{
        FITNESS_MACHINE_SERVICE_UUID, FMC_CONTROL_POINT_UUID, FMC_INDOOR_BIKE_DATA_UUID,
        HEART_RATE_SERVICE_UUID, HRC_MEASUREMENT_UUID,
    };
    use velo_workout::{
        plan::WorkoutPlan,
        record::{Measurement, RecordEnd},
        runner::{Phase, WorkoutHandle, WorkoutStatus},
        target::TargetSink,
        testing::{MemoryJournal, RecordingSink},
        workout_parser::Block,
    };

    use super::*;
    use crate::bluetooth::testing::FakeDeviceEvents;
    use crate::ride::connected_devices::ConnectedDevice;
    use crate::ride::recordings::RecorderSetup;
    use crate::ride::workout::WorkoutError;

    #[tokio::test]
    async fn importing_a_file_adds_it_to_the_library_once() {
        let (dir, library) = library();
        let file = workout_file(&dir, "sweet-spot.zwo", SAMPLE);

        let first = import_workout(&file, &library).await.unwrap();
        let again = import_workout(&file, &library).await.unwrap();

        assert_eq!(first.name, "sweet-spot", "the sample has an empty <name/>");
        assert_eq!(again, first);
        assert_eq!(library.list().await.unwrap(), vec![first]);
    }

    #[tokio::test]
    async fn a_file_that_does_not_parse_is_not_stored() {
        let (dir, library) = library();
        let file = workout_file(&dir, "broken.zwo", "<workout_file><workout>");

        let error = import_workout(&file, &library).await.unwrap_err();

        assert_eq!(error.kind(), "workoutParser");
        assert!(library.list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_missing_file_is_a_read_error() {
        let (dir, library) = library();

        let error = import_workout(&dir.path().join("gone.zwo"), &library)
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            AppError::WorkoutParser(WorkoutParserError::ReadFailed(_))
        ));
    }

    #[tokio::test]
    async fn a_selected_workout_is_the_one_the_next_start_runs() {
        let (dir, library) = library();
        let entry = import_workout(&workout_file(&dir, "sample.zwo", SAMPLE), &library)
            .await
            .unwrap();
        let workout_state = WorkoutState::default();

        let selected = select_workout(entry.id, &library, &workout_state)
            .await
            .unwrap();

        assert_eq!(selected.entry, entry);
        assert_eq!(selected.blocks.len(), 9);
        assert!(
            matches!(
                workout_state.start(200, None, &recorder()).await,
                Err(WorkoutError::NoTrainer)
            ),
            "selected, so only the trainer is missing"
        );
    }

    #[tokio::test]
    async fn selecting_a_workout_that_is_gone_keeps_the_selection() {
        let (_dir, library) = library();
        let workout_state = selected_workout().await;

        let error = select_workout(WorkoutId(7), &library, &workout_state)
            .await
            .unwrap_err();

        assert_eq!(error.kind(), "storage");
        assert!(matches!(
            workout_state.start(200, None, &recorder()).await,
            Err(WorkoutError::NoTrainer)
        ));
    }

    const SAMPLE: &str = include_str!("../../../assets/workouts/sample.xml");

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

            start_workout(200, &workout_state, &slot, &recorder())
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
                    .start(200, trainer, &recorder())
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
    async fn a_connected_trainer_s_measurements_are_recorded() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let slot = Slot::default();
            let workout_state = selected_workout().await;
            let measurements = MeasurementChannel {
                sender: broadcast::channel(16).0,
            };
            let app_errors = AppErrorChannel {
                sender: mpsc::channel(8).0,
            };
            let connector = FakeConnector::new(&peripheral);
            connect_trainer(
                "fake-trainer",
                &connector,
                &slot,
                &workout_state,
                &measurements,
                &app_errors,
            )
            .await
            .unwrap();
            let journal = MemoryJournal::new();
            let recorder = recorder_of(journal.clone(), measurements.sender.clone());
            start_workout(200, &workout_state, &slot, &recorder)
                .await
                .unwrap();

            // More Data 0, speed 10 km/h, power 180 W
            peripheral.notify(
                FMC_INDOOR_BIKE_DATA_UUID,
                &[0x40, 0x00, 0xE8, 0x03, 0xB4, 0x00],
            );
            sleep(Duration::from_secs(1)).await;
            workout_state.stop().await.unwrap();
            recorder.finished(Duration::from_secs(5)).await;

            let ids = journal.recording_ids();
            let record = journal.record(&ids[0]).unwrap();
            assert_eq!(record.recording.series.power_w.values(), [180]);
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
    async fn shutdown_stops_the_workout_then_resets_and_disconnects_the_trainer() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let slot = slot_with(&peripheral).await;
            let (workout_state, status) = running_workout(targets_of(&slot).await).await;
            until(|| peripheral.count(&set_power_200()) == 1).await;

            shutdown(
                &workout_state,
                &recorder(),
                &slot,
                &Slot::default(),
                &no_discovery(),
                &*MemoryJournal::new(),
            )
            .await;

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
    async fn shutdown_waits_for_the_workout_s_record() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let slot = slot_with(&peripheral).await;
            let workout_state = selected_workout().await;
            let journal = MemoryJournal::new();
            let recordings = recorder_into(journal.clone());
            start_workout(200, &workout_state, &slot, &recordings)
                .await
                .unwrap();
            sleep(Duration::from_secs(3)).await;

            shutdown(
                &workout_state,
                &recordings,
                &slot,
                &Slot::default(),
                &no_discovery(),
                &*MemoryJournal::new(),
            )
            .await;

            let ids = journal.recording_ids();
            assert_eq!(ids.len(), 1);
            let record = journal
                .record(&ids[0])
                .expect("recorded before shutdown returned");
            assert_eq!(record.end, RecordEnd::Stopped);
            assert_eq!(record.recording.workout.name, "Ten minutes");
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_keeps_a_record_the_database_does_not_take_in_time() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let slot = slot_with(&peripheral).await;
            let workout_state = selected_workout().await;
            let journal = MemoryJournal::new();
            journal.fail(true);
            let recordings = recorder_into(journal.clone());
            start_workout(200, &workout_state, &slot, &recordings)
                .await
                .unwrap();
            sleep(Duration::from_secs(3)).await;
            let exit = tokio::time::Instant::now();

            shutdown(
                &workout_state,
                &recordings,
                &slot,
                &Slot::default(),
                &no_discovery(),
                &*journal,
            )
            .await;

            assert!(
                exit.elapsed() < Duration::from_secs(3),
                "within the exit limit"
            );
            let kept = journal.kept();
            assert_eq!(kept.len(), 1);
            assert_eq!(kept[0].record.end, RecordEnd::Stopped);
            assert_eq!(kept[0].record.recording.workout.name, "Ten minutes");
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_stops_discovery() {
        guard(async {
            let events = FakeDeviceEvents::new();
            let started = DeviceDiscovery::new(events.clone());
            started.start(mpsc::channel(8).0).await.unwrap();
            let discovery = Slot::default();
            discovery.replace(Some(started)).await;
            let no_trainer = Slot::<Trainer<FakePeripheral>>::default();

            shutdown(
                &WorkoutState::default(),
                &recorder(),
                &no_trainer,
                &Slot::default(),
                &discovery,
                &*MemoryJournal::new(),
            )
            .await;

            assert_eq!(events.stops(), 1);
            assert!(!events.is_listening());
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

    #[tokio::test(start_paused = true)]
    async fn shutdown_disconnects_the_heart_rate_monitor() {
        guard(async {
            let hrm = FakePeripheral::new().with_id("fake-hrm");
            let monitors = Slot::default();
            connect_monitor(&FakeConnector::new(&hrm), &monitors)
                .await
                .unwrap();
            let no_trainer = Slot::<Trainer<FakePeripheral>>::default();

            shutdown(
                &WorkoutState::default(),
                &recorder(),
                &no_trainer,
                &monitors,
                &no_discovery(),
                &*MemoryJournal::new(),
            )
            .await;

            assert_eq!(hrm.count(&Call::Disconnect), 1);
            assert!(monitors.get().await.is_none());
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
                shutdown(
                    &workout_state,
                    &recorder(),
                    &slot,
                    &Slot::default(),
                    &no_discovery(),
                    &*MemoryJournal::new(),
                )
                .await;
                peripheral.release_connect();
            };

            let (_connected, ()) = tokio::join!(connect(&connector, &slot, &workout_state), exit);

            assert!(slot.get().await.is_none());
            assert!(!peripheral.is_connected().await.unwrap());
        })
        .await;
    }

    /**
     * Connects its one fake, whatever the id, which has an FMS and a Heart Rate Service unless
     * `without` or `with_failing_discovery` say otherwise.
     */
    struct FakeConnector {
        peripheral: FakePeripheral,
        /** None: discovering the services times out */
        services: Option<BTreeSet<Service>>,
    }

    impl FakeConnector {
        fn new(peripheral: &FakePeripheral) -> FakeConnector {
            FakeConnector {
                peripheral: peripheral.clone(),
                services: Some(BTreeSet::from([
                    fitness_machine_service(),
                    heart_rate_service(),
                ])),
            }
        }

        fn without(mut self, uuid: Uuid) -> FakeConnector {
            if let Some(services) = self.services.as_mut() {
                services.retain(|service| service.uuid != uuid);
            }
            self
        }

        fn with_failing_discovery(self) -> FakeConnector {
            FakeConnector {
                services: None,
                ..self
            }
        }
    }

    #[async_trait]
    impl DeviceConnector for FakeConnector {
        type Peripheral = FakePeripheral;

        async fn connect(&self, _device_id: &str) -> Result<FakePeripheral, BluetoothError> {
            self.peripheral
                .connect()
                .await
                .map_err(|e| BluetoothError::DeviceConnectionFailed(e.to_string()))?;
            Ok(self.peripheral.clone())
        }

        async fn discover_services(
            &self,
            _peripheral: &FakePeripheral,
        ) -> Result<BTreeSet<Service>, ConnectionError> {
            self.services.clone().ok_or(ConnectionError::Timeout)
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
        let measurements = MeasurementChannel {
            sender: broadcast::channel(8).0,
        };
        let app_errors = AppErrorChannel {
            sender: mpsc::channel(8).0,
        };
        connect_trainer(
            "fake-trainer",
            connector,
            trainer,
            workout_state,
            &measurements,
            &app_errors,
        )
        .await
    }

    /**
     * `connect_heart_rate_monitor` through `connector`, with a channel nobody reads.
     */
    async fn connect_monitor(
        connector: &FakeConnector,
        monitors: &Slot<HeartRateMonitor<FakePeripheral>>,
    ) -> AppResult<()> {
        let measurements = MeasurementChannel {
            sender: broadcast::channel(8).0,
        };
        connect_heart_rate_monitor("fake-hrm", connector, monitors, &measurements).await
    }

    /**
     * A trainer set up on `peripheral`, which has to answer the control point.
     */
    async fn trainer_on(peripheral: &FakePeripheral) -> Trainer<FakePeripheral> {
        let fms =
            FitnessMachineService::new(peripheral.clone(), fitness_machine_service()).unwrap();
        Trainer::setup(fms, broadcast::channel(8).0, Arc::new(|_| {}))
            .await
            .unwrap()
    }

    fn no_discovery() -> Slot<DeviceDiscovery<FakeDeviceEvents>> {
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
     * A library in a new database in a temp dir. Real time: the database runs on a thread.
     */
    fn library() -> (tempfile::TempDir, WorkoutLibrary) {
        let dir = tempfile::tempdir().unwrap();
        let store = velo_store::Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
        (dir, store.library)
    }

    fn workout_file(dir: &tempfile::TempDir, file_name: &str, xml: &str) -> std::path::PathBuf {
        let path = dir.path().join(file_name);
        std::fs::write(&path, xml).unwrap();
        path
    }

    /**
     * Records into a `MemoryJournal`, without measurements.
     */
    fn recorder() -> Recordings<MemoryJournal> {
        recorder_into(MemoryJournal::new())
    }

    fn recorder_into(journal: Arc<MemoryJournal>) -> Recordings<MemoryJournal> {
        recorder_of(journal, broadcast::channel(16).0)
    }

    fn recorder_of(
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
    async fn selected_workout() -> WorkoutState {
        let workout_state = WorkoutState::default();
        let block = Block::SteadyState {
            duration_ms: 600_000,
            power: 1.0,
        };
        let selection = Selection {
            library_id: None,
            workout: Workout {
                name: "Ten minutes".into(),
                blocks: vec![block],
            },
        };
        workout_state.select(selection).await.unwrap();
        workout_state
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
