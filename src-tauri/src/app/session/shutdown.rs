//! Ending the session when the app exits.

use std::time::Duration;

use fliets_ftms::gatt::GattPeripheral;
use fliets_workout::recorder::{RecordFallback, RecordingJournal};

use crate::{
    app::state::Slot,
    bluetooth::{device_context::DeviceEventSource, discovery::DeviceDiscovery},
    ride::{
        heart_rate_monitor::HeartRateMonitor, recordings::Recordings, trainer::Trainer,
        workout::WorkoutState,
    },
};

use super::devices::{replace_heart_rate_monitor, replace_trainer};

const LOGGER_TARGET: &str = "Session";
/**
 * How long `shutdown` waits for the workouts' records to reach the database before it keeps
 * them in the fallback instead. Within the exit hook's 3 s (`EXIT_TIMEOUT` in lib.rs).
 */
const RECORDINGS_LIMIT: Duration = Duration::from_secs(2);
/**
 * How long `shutdown` waits for a device that is still connecting, so it can shut it down
 * (`connect_trainer`, `connect_heart_rate_monitor`). Beside the recordings, within the exit
 * hook's 3 s.
 */
const CONNECTS_LIMIT: Duration = Duration::from_secs(2);

/**
 * Ends the session when the app exits: stops the workout, shuts the trainer down (which takes
 * it out of ERG, gives up control and disconnects), and meanwhile disconnects the heart rate
 * monitor and waits for the workout's record to reach the database. Then stops discovery. A
 * record that doesn't make it within `RECORDINGS_LIMIT` goes to `fallback` (a file beside the
 * database in the app), which the next start imports. Both device slots are closed first: no
 * connect starts after that, and one in progress shuts its device down when it is set up,
 * which `shutdown` waits for up to `CONNECTS_LIMIT`.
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
        async {
            close(trainer, "trainer").await;
            replace_trainer(trainer, workout_state, None).await;
        },
        async {
            close(heart_rate_monitor, "heart rate monitor").await;
            replace_heart_rate_monitor(heart_rate_monitor, None).await;
        },
        keep_recordings(recordings, fallback),
    );
    if let Some(discovery) = discovery.get().await {
        discovery.stop().await;
    }
    log::info!(target: &LOGGER_TARGET, "Session shut down.");
}

/**
 * Closes `slot` and waits up to `CONNECTS_LIMIT` for a connect in progress. One that takes
 * longer still shuts its device down if the process lives long enough; otherwise the OS drops
 * the link when it ends.
 */
async fn close<T: Clone>(slot: &Slot<T>, device: &str) {
    if tokio::time::timeout(CONNECTS_LIMIT, slot.close())
        .await
        .is_err()
    {
        log::warn!(target: &LOGGER_TARGET, "The {device} is still connecting, not waiting for it.");
    }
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
    use std::time::Duration;

    use tokio::sync::mpsc;
    use tokio::time::sleep;
    use fliets_ftms::testing::{Call, ConnectBehaviour, FakePeripheral};
    use fliets_workout::{record::RecordEnd, runner::Phase, testing::MemoryJournal};

    use super::*;
    use crate::app::error::AppError;
    use crate::app::session::{start_workout, testing::*};
    use crate::bluetooth::testing::FakeDeviceEvents;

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
    async fn an_exit_waits_for_a_trainer_still_connecting_and_shuts_it_down() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            peripheral.set_connect(ConnectBehaviour::Hang);
            let connector = FakeConnector::new(&peripheral);
            let slot = Slot::default();
            let no_monitor = Slot::default();
            let workout_state = WorkoutState::default();
            let exit = async {
                until(|| peripheral.count(&Call::Connect) == 1).await;
                let release = async {
                    sleep(Duration::from_millis(100)).await;
                    peripheral.release_connect();
                };
                tokio::join!(exit_with(&workout_state, &slot, &no_monitor), release);
                // Before the process would end.
                assert_eq!(peripheral.count(&reset()), 1);
                assert!(!peripheral.is_connected().await.unwrap());
            };

            let (connected, ()) = tokio::join!(connect(&connector, &slot, &workout_state), exit);

            assert!(
                matches!(connected, Err(AppError::ShuttingDown)),
                "{connected:?}"
            );
            assert!(slot.get().await.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_trainer_connecting_longer_than_the_exit_waits_is_shut_down_when_it_is_set_up() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            peripheral.set_connect(ConnectBehaviour::Hang);
            let connector = FakeConnector::new(&peripheral);
            let slot = Slot::default();
            let workout_state = WorkoutState::default();
            let exit = async {
                until(|| peripheral.count(&Call::Connect) == 1).await;
                exit_with(&workout_state, &slot, &Slot::default()).await;
                peripheral.release_connect();
            };

            let (connected, ()) = tokio::join!(connect(&connector, &slot, &workout_state), exit);

            assert!(
                matches!(connected, Err(AppError::ShuttingDown)),
                "{connected:?}"
            );
            assert!(slot.get().await.is_none());
            assert!(!peripheral.is_connected().await.unwrap());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_exit_waits_for_a_heart_rate_monitor_still_connecting_and_disconnects_it() {
        guard(async {
            let hrm = FakePeripheral::new().with_id("fake-hrm");
            hrm.set_connect(ConnectBehaviour::Hang);
            let monitors = Slot::default();
            let (no_trainer, workout_state) = (Slot::default(), WorkoutState::default());
            let exit = async {
                until(|| hrm.count(&Call::Connect) == 1).await;
                let release = async {
                    sleep(Duration::from_millis(100)).await;
                    hrm.release_connect();
                };
                tokio::join!(exit_with(&workout_state, &no_trainer, &monitors), release);
                assert!(!hrm.is_connected().await.unwrap());
            };

            let connector = FakeConnector::new(&hrm);
            let (connected, ()) = tokio::join!(connect_monitor(&connector, &monitors), exit);

            assert!(
                matches!(connected, Err(AppError::ShuttingDown)),
                "{connected:?}"
            );
            assert!(monitors.get().await.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn no_device_connects_after_the_exit() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let connector = FakeConnector::new(&peripheral);
            let (trainers, monitors) = (Slot::default(), Slot::default());
            let workout_state = WorkoutState::default();
            exit_with(&workout_state, &trainers, &monitors).await;

            let trainer = connect(&connector, &trainers, &workout_state).await;
            let monitor = connect_monitor(&connector, &monitors).await;

            assert!(
                matches!(trainer, Err(AppError::ShuttingDown)),
                "{trainer:?}"
            );
            assert!(
                matches!(monitor, Err(AppError::ShuttingDown)),
                "{monitor:?}"
            );
            assert_eq!(peripheral.count(&Call::Connect), 0);
        })
        .await;
    }

    /**
     * `shutdown` without recordings or discovery.
     */
    async fn exit_with(
        workout_state: &WorkoutState,
        trainers: &Slot<Trainer<FakePeripheral>>,
        monitors: &Slot<HeartRateMonitor<FakePeripheral>>,
    ) {
        shutdown(
            workout_state,
            &recorder(),
            trainers,
            monitors,
            &no_discovery(),
            &*MemoryJournal::new(),
        )
        .await;
    }
}
