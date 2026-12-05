//! The workouts: importing and selecting them, starting and stopping the running one.

use std::path::Path;

use fiets_ftms::gatt::GattPeripheral;
use fiets_store::error::StoreError;
use fiets_store::planned_workouts::{PlannedWorkoutId, PlannedWorkouts};
use fiets_store::workout_library::{LibraryEntry, WorkoutId, WorkoutLibrary};
use fiets_workout::recorder::RecordingJournal;
use fiets_store::user_profiles::UserProfiles;
use fiets_workout::workout_file::{read_workout_file, WorkoutFileError};
use fiets_workout::workout_parser::Workout;

use crate::{
    app::{error::AppResult, state::Slot},
    ride::{
        recordings::Recordings,
        trainer::Trainer,
        workout::{Selection, WorkoutState, WorkoutTrainer},
    },
};

const LOGGER_TARGET: &str = "Session";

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
 * Adds a workout file (.zwo, .mrc, .erg or FIT) to the library, or finds it there from an
 * earlier import. The file is read once: the parser and the library get the same bytes, so the
 * library recognizes the file by exactly what was parsed. A file that doesn't parse isn't
 * stored. Without a name of its own the workout is named after the file. Powers in watts
 * become fractions of the profile's FTP, as it is at the import.
 */
pub async fn import_workout(
    file: &Path,
    profiles: &UserProfiles,
    library: &WorkoutLibrary,
) -> AppResult<LibraryEntry> {
    let bytes = tokio::fs::read(file)
        .await
        .map_err(WorkoutFileError::from)?;
    let file_name = file
        .file_stem()
        .map_or_else(|| "Workout".into(), |stem| stem.to_string_lossy());
    let ftp = profiles.get().await?.and_then(|profile| profile.ftp_w);
    let workout = read_workout_file(&bytes, &file_name, ftp)?;

    let entry = library.import(&bytes, &workout).await?;
    log::info!(target: &LOGGER_TARGET, "Imported {} as workout {}", file.display(), entry.id.0);
    Ok(entry)
}

/**
 * Makes a library workout the one the next start runs, and returns the selection. Rejected
 * while a workout is running.
 */
pub async fn select_workout(
    id: WorkoutId,
    library: &WorkoutLibrary,
    workout_state: &WorkoutState,
) -> AppResult<Selection> {
    select(id, None, library, workout_state).await
}

/**
 * Makes a plan's library workout the one the next start runs, ridden for the plan, and returns
 * the selection. A plan whose workout was deleted has nothing to ride. Rejected while a workout
 * is running.
 */
pub async fn select_planned_workout(
    id: PlannedWorkoutId,
    plans: &PlannedWorkouts,
    library: &WorkoutLibrary,
    workout_state: &WorkoutState,
) -> AppResult<Selection> {
    let plan = plans.get(id).await?;
    let workout_id = plan
        .workout_id
        .ok_or(StoreError::PlannedWorkoutDeleted(id.0))?;
    select(workout_id, Some(id), library, workout_state).await
}

async fn select(
    id: WorkoutId,
    planned_id: Option<PlannedWorkoutId>,
    library: &WorkoutLibrary,
    workout_state: &WorkoutState,
) -> AppResult<Selection> {
    let workout = library.get(id).await?;
    let selection = Selection {
        library_id: Some(id.0),
        planned_id: planned_id.map(|id| id.0),
        workout: Workout {
            name: workout.entry.name,
            blocks: workout.blocks,
        },
    };
    workout_state.select(selection.clone()).await?;
    Ok(selection)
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::{broadcast, mpsc};
    use tokio::time::sleep;
    use fiets_ftms::testing::FakePeripheral;
    use fiets_ftms::uuids::FMC_INDOOR_BIKE_DATA_UUID;
    use fiets_store::user_profiles::{DateFormat, UserProfile, WeightUnit};
    use fiets_workout::{
        runner::Phase,
        testing::{MemoryJournal, RecordingSink},
        workout_parser::{Block, WorkoutParser},
    };

    use super::*;
    use crate::app::channels::{AppErrorChannel, MeasurementChannel};
    use crate::app::error::AppError;
    use crate::app::session::{connect_trainer, replace_trainer, testing::*};
    use crate::ride::workout::WorkoutError;

    const SAMPLE: &str = include_str!("../../../../assets/workouts/sample.xml");

    #[tokio::test]
    async fn importing_a_file_adds_it_to_the_library_once() {
        let (dir, store) = store();
        let file = workout_file(&dir, "sweet-spot.zwo", SAMPLE);

        let first = import_workout(&file, &store.profiles, &store.library)
            .await
            .unwrap();
        let again = import_workout(&file, &store.profiles, &store.library)
            .await
            .unwrap();

        assert_eq!(first.name, "sweet-spot", "the sample has an empty <name/>");
        assert_eq!(again, first);
        assert_eq!(store.library.list().await.unwrap(), vec![first]);
    }

    #[tokio::test]
    async fn an_erg_files_watts_are_a_fraction_of_the_profiles_ftp() {
        let (dir, store) = store();
        let file = workout_file(
            &dir,
            "threshold.erg",
            "[COURSE HEADER]\nMINUTES WATTS\n[END COURSE HEADER]\n\
             [COURSE DATA]\n0 250\n10 250\n[END COURSE DATA]\n",
        );

        let error = import_workout(&file, &store.profiles, &store.library)
            .await
            .unwrap_err();
        assert_eq!(error.kind(), "workoutFile", "no FTP yet");

        store
            .profiles
            .save(&UserProfile {
                name: String::new(),
                weight_g: None,
                ftp_w: Some(200),
                date_format: DateFormat::System,
                weight_unit: WeightUnit::Kg,
            })
            .await
            .unwrap();
        let entry = import_workout(&file, &store.profiles, &store.library)
            .await
            .unwrap();

        assert_eq!(entry.name, "threshold");
        assert_eq!(
            store.library.get(entry.id).await.unwrap().blocks,
            vec![Block::SteadyState {
                duration_ms: 600_000,
                power: 1.25,
                cadence: None
            }]
        );
    }

    #[tokio::test]
    async fn a_file_that_does_not_parse_is_not_stored() {
        let (dir, store) = store();
        let file = workout_file(&dir, "broken.zwo", "<workout_file><workout>");

        let error = import_workout(&file, &store.profiles, &store.library)
            .await
            .unwrap_err();

        assert_eq!(error.kind(), "workoutFile");
        assert!(store.library.list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_missing_file_is_a_read_error() {
        let (dir, store) = store();

        let gone = dir.path().join("gone.zwo");
        let error = import_workout(&gone, &store.profiles, &store.library)
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            AppError::WorkoutFile(WorkoutFileError::ReadFailed(_))
        ));
    }

    #[tokio::test]
    async fn a_selected_workout_is_the_one_the_next_start_runs() {
        let (dir, store) = store();
        let library = &store.library;
        let entry = import_workout(
            &workout_file(&dir, "sample.zwo", SAMPLE),
            &store.profiles,
            library,
        )
        .await
        .unwrap();
        let workout_state = WorkoutState::default();

        let selected = select_workout(entry.id, library, &workout_state)
            .await
            .unwrap();

        assert_eq!(
            (selected.library_id, selected.planned_id),
            (Some(entry.id.0), None)
        );
        assert_eq!(selected.workout.name, entry.name);
        assert_eq!(selected.workout.blocks.len(), 9);
        assert_eq!(workout_state.selected().await, Some(selected));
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

    #[tokio::test]
    async fn a_planned_workout_is_ridden_for_its_plan() {
        guard(async {
            // The store in real time (see fiets-store), the trainer in paused time.
            let (_dir, store) = store();
            let entry = sample_in(&store).await;
            let plan = store.plans.plan(entry.id, 0, None).await.unwrap();
            let workout_state = WorkoutState::default();
            let selected =
                select_planned_workout(plan.id, &store.plans, &store.library, &workout_state)
                    .await
                    .unwrap();
            tokio::time::pause();
            let journal = MemoryJournal::new();
            let recorder = recorder_into(journal.clone());
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let slot = slot_with(&peripheral).await;

            start_workout(200, &workout_state, &slot, &recorder)
                .await
                .unwrap();
            until(|| !journal.recording_ids().is_empty()).await;

            assert_eq!(
                (selected.library_id, selected.planned_id),
                (Some(entry.id.0), Some(plan.id.0))
            );
            let ids = journal.recording_ids();
            let header = journal.header(&ids[0]).unwrap();
            assert_eq!(
                (header.library_id, header.planned_id),
                (Some(entry.id.0), Some(plan.id.0))
            );
            stop_running_workout(&workout_state).await;
        })
        .await;
    }

    #[tokio::test]
    async fn a_plan_whose_workout_was_deleted_keeps_the_selection() {
        let (_dir, store) = store();
        let entry = sample_in(&store).await;
        let plan = store.plans.plan(entry.id, 0, None).await.unwrap();
        store.library.delete(entry.id).await.unwrap();
        let workout_state = selected_workout().await;

        let error = select_planned_workout(plan.id, &store.plans, &store.library, &workout_state)
            .await
            .unwrap_err();

        assert!(
            matches!(
                error,
                AppError::Storage(StoreError::PlannedWorkoutDeleted(id)) if id == plan.id.0
            ),
            "{error}"
        );
        assert!(matches!(
            workout_state.start(200, None, &recorder()).await,
            Err(WorkoutError::NoTrainer)
        ));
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
                &Slot::default(),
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

    async fn sample_in(store: &fiets_store::Store) -> LibraryEntry {
        let workout = WorkoutParser::new().parse(SAMPLE, "sample").unwrap();
        store
            .library
            .import(SAMPLE.as_bytes(), &workout)
            .await
            .unwrap()
    }
}
