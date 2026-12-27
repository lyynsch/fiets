//! The data export: everything the rider has in Fiets as one zip of open formats. The workouts
//! as .zwo and the rides as FIT, for other apps, and all of it as CSV, JSON or XML. Tauri-free.

mod archive;
mod csv;
mod xml;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use fiets_store::{
    error::StoreError, planned_workouts::PlannedWorkouts, user_profiles::UserProfiles,
    workout_history::WorkoutHistory, workout_library::WorkoutLibrary,
};
use thiserror::Error;
use tokio::task::{spawn_blocking, JoinError};
use uuid::Uuid;
use zip::result::ZipError;

use crate::ipc::{
    export::{ExportFormatDto, ExportSummaryDto},
    plan::PlannedWorkoutDto,
    profile::UserProfile,
};
use archive::Archive;

const LOGGER_TARGET: &str = "Export";

#[derive(Debug, Error)]
pub enum ExportError {
    #[error(transparent)]
    Storage(#[from] StoreError),
    #[error("The file could not be written: {0}")]
    File(#[from] io::Error),
    #[error("The file could not be written: {0}")]
    Zip(#[from] ZipError),
    #[error("The data could not be written as JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("The export failed unexpectedly: {0}")]
    Panicked(#[from] JoinError),
}

/** Where the data comes from */
pub struct ExportSource<'a> {
    pub profiles: &'a UserProfiles,
    pub library: &'a WorkoutLibrary,
    pub plans: &'a PlannedWorkouts,
    pub history: &'a WorkoutHistory,
}

/**
 * Exports to the file at `path`. It is written beside it first and moved there once complete,
 * so a failed export leaves an earlier one as it was.
 */
pub async fn export_to_path(
    path: &Path,
    format: ExportFormatDto,
    source: ExportSource<'_>,
) -> Result<ExportSummaryDto, ExportError> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let part = path.with_file_name(format!(".{name}.{}.part", Uuid::new_v4()));
    let result = async {
        let file = File::create_new(&part)?;
        let written = file.try_clone()?;
        let summary = export(file, format, source).await?;
        // On the disk before it replaces an earlier export.
        spawn_blocking(move || written.sync_all()).await??;
        fs::rename(&part, path)?;
        Ok(summary)
    }
    .await;
    if result.is_err() {
        // Nothing to remove if it couldn't be created.
        let _ = fs::remove_file(&part);
    }
    result
}

/**
 * Writes the archive to `file`. A workout or recording this Fiets can't read (a newer one's,
 * synced or before a downgrade) is left out and counted; any other failure ends the export.
 * One ride is in memory at a time. `file` may be a pipe (from a phone's file picker), so it is
 * neither sought in nor synced to the disk.
 */
pub async fn export(
    file: File,
    format: ExportFormatDto,
    source: ExportSource<'_>,
) -> Result<ExportSummaryDto, ExportError> {
    let profile = source.profiles.get().await?.map(UserProfile::from);
    let library = source.library.list().await?;
    let plans = source.plans.list(i64::MIN, i64::MAX).await?;
    let rides = source.history.list().await?;
    let mut summary = ExportSummaryDto {
        plans: plans.len(),
        rides: rides.len(),
        ..ExportSummaryDto::default()
    };

    let in_library: BTreeSet<i64> = library.iter().map(|entry| entry.id.0).collect();
    let outside: BTreeSet<_> = plans
        .iter()
        .filter_map(|plan| plan.workout_id)
        .chain(rides.iter().filter_map(|ride| ride.links.workout_id))
        .map(|id| id.0)
        .filter(|id| !in_library.contains(id))
        .collect();
    let ids = library.iter().map(|entry| entry.id).chain(
        outside
            .into_iter()
            .map(fiets_store::workout_library::WorkoutId),
    );
    let mut workouts = vec![];
    for id in ids {
        if let Some(workout) = readable(source.library.get(id).await, &mut summary)? {
            workouts.push((workout, in_library.contains(&id.0)));
        }
    }
    summary.workouts = workouts.len();

    let plans: Vec<PlannedWorkoutDto> = plans.into_iter().map(Into::into).collect();
    let mut archive = Archive::new(file, format);
    // Encoding and compressing are kept off the async threads, which may be running a ride.
    archive = spawn_blocking(move || {
        archive.add_readme()?;
        archive.add_profile(profile.as_ref())?;
        archive.add_workouts(workouts)?;
        archive.add_plans(&plans)?;
        Ok::<_, ExportError>(archive)
    })
    .await??;
    for ride in rides {
        let recorded = if ride.recorded_here {
            readable(source.history.get(ride.id).await, &mut summary)?
        } else {
            None
        };
        archive = spawn_blocking(move || {
            archive.add_ride(ride, recorded)?;
            Ok::<_, ExportError>(archive)
        })
        .await??;
    }
    spawn_blocking(move || {
        archive.finish()?.flush()?;
        Ok::<_, ExportError>(())
    })
    .await??;
    Ok(summary)
}

/** None for what can't be read, which is counted, and for what was deleted meanwhile */
fn readable<T>(
    result: Result<T, StoreError>,
    summary: &mut ExportSummaryDto,
) -> Result<Option<T>, StoreError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e @ StoreError::Codec(_)) => {
            log::warn!(target: LOGGER_TARGET, "Left out of the export: {e}");
            summary.unreadable += 1;
            Ok(None)
        }
        Err(StoreError::WorkoutNotFound(_) | StoreError::CompletedWorkoutNotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::Read as _;
    use std::path::PathBuf;
    use std::sync::Arc;

    use fiets_store::{workout_library::WorkoutLabels, Store};
    use fiets_workout::{
        record::{
            Measurement, RecordBuilder, RecordEnd, RecordingEvent, RecordingStart,
            TrainerMeasurement,
        },
        recorder::{JournalHeader, RecordingId, RecordingJournal as _},
        runner::{StepAction, StepRef, WorkoutEvent},
        target::Target,
        workout_file::read_workout_file,
        workout_parser::{Block, Cue, Workout},
    };
    use serde_json::Value;

    use super::*;

    const STARTED_AT: i64 = 1_761_475_200_000;

    #[tokio::test]
    async fn json_has_the_library_and_the_ride_with_its_series() {
        let files = exported(ExportFormatDto::Json).await;

        let workouts = json(&files, "workouts.json");
        assert_eq!(workouts[0]["name"], "Sweet <spot>, 2×10");
        assert_eq!(workouts[0]["inLibrary"], true);
        assert_eq!(workouts[0]["tags"], serde_json::json!(["indoor"]));
        let rides = json(&files, "rides.json");
        let file = rides[0]["file"].as_str().unwrap();
        let ride = json(&files, &format!("rides/{file}.json"));
        assert_eq!(ride["riddenWorkout"]["blocks"][0]["type"], "steadyState");
        assert_eq!(
            ride["series"]["power"]["values"],
            serde_json::json!([150, 160])
        );
        assert_eq!(
            ride["series"]["cadence"]["values"],
            serde_json::json!([90.3])
        );
        assert_eq!(&files[&format!("rides/{file}.fit")][8..12], b".FIT");
    }

    #[tokio::test]
    async fn the_zwo_files_read_back_as_the_workouts() {
        let files = exported(ExportFormatDto::Csv).await;

        let (_, zwo) = files
            .iter()
            .find(|(name, _)| name.starts_with("workouts/") && name.ends_with(".zwo"))
            .unwrap();
        let read = read_workout_file(zwo, "file", None).unwrap();

        assert_eq!(read, workout());
    }

    #[tokio::test]
    async fn csv_has_a_table_per_kind_and_a_row_per_moment() {
        let files = exported(ExportFormatDto::Csv).await;

        let workouts = text(&files, "workouts.csv");
        assert!(workouts.contains("\"Sweet <spot>, 2×10\",true,,indoor,600,"));
        let blocks = text(&files, "workout_blocks.csv");
        assert!(blocks.contains(",1,steady,,600,90,,,,,,\r\n"), "{blocks}");
        assert!(text(&files, "workout_cues.csv").contains(",1,5,,Go!\r\n"));
        let events = text(&files, "ride_events.csv");
        assert!(events.contains(",2,,paused_for,3,s\r\n"), "{events}");
        assert!(events.contains(",3,1,extended_by,30,s\r\n"), "{events}");
        let (_, recording) = files
            .iter()
            .find(|(name, _)| name.starts_with("rides/") && name.ends_with(".csv"))
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(recording),
            "elapsed_s,workout_s,power_w,target_power_w,cadence_rpm,speed_kmh,distance_m,heart_rate_bpm\r\n\
             0,0,,225,,,,\r\n\
             1,1,150,225,90.3,,,\r\n\
             6,3,160,225,,,,\r\n"
        );
    }

    #[tokio::test]
    async fn csv_has_the_workout_as_ridden_once_the_library_has_not() {
        let (dir, store) = store();
        let labels = WorkoutLabels {
            category: None,
            tags: vec![],
        };
        let entry = store.library.create(&workout(), &labels).await.unwrap();
        ride(&store, entry.id.0).await;
        store.library.delete(entry.id).await.unwrap();
        let path = dir.path().join("export.zip");

        export_to_path(&path, ExportFormatDto::Csv, source(&store))
            .await
            .unwrap();

        let files = unzip(&path);
        let rides = text(&files, "rides.csv");
        assert!(rides.contains(",\"Sweet <spot>, 2×10\",,,"), "{rides}");
        let blocks = text(&files, "ride_workout_blocks.csv");
        assert!(blocks.starts_with("ride_id,position,"), "{blocks}");
        assert!(blocks.contains(",1,steady,,600,90,,,,,,\r\n"), "{blocks}");
        let named = |name: &String| name.starts_with("rides/") && name.contains("Sweet-spot-2-10");
        assert!(files.keys().any(named), "{:?}", files.keys());
    }

    /** What some of Android's document providers give to write to */
    #[cfg(unix)]
    #[tokio::test]
    async fn it_can_be_written_to_a_pipe() {
        let (dir, store) = store();
        let (mut reader, writer) = std::io::pipe().unwrap();
        let read = std::thread::spawn(move || {
            let mut bytes = vec![];
            reader.read_to_end(&mut bytes).map(|_| bytes)
        });
        let file = File::from(std::os::fd::OwnedFd::from(writer));

        export(file, ExportFormatDto::Json, source(&store))
            .await
            .unwrap();

        let path = dir.path().join("export.zip");
        std::fs::write(&path, read.join().unwrap().unwrap()).unwrap();
        assert!(unzip(&path).contains_key("rides.json"));
    }

    #[tokio::test]
    async fn xml_is_well_formed_and_escaped() {
        let files = exported(ExportFormatDto::Xml).await;

        assert!(text(&files, "workouts.xml").contains("<name>Sweet &lt;spot&gt;, 2×10</name>"));
        let (_, ride) = files
            .iter()
            .find(|(name, _)| name.starts_with("rides/") && name.ends_with(".xml"))
            .unwrap();
        assert!(String::from_utf8_lossy(ride).contains("<item>90.3</item>"));
        for name in ["profile.xml", "plans.xml", "rides.xml"] {
            assert!(files.contains_key(name), "{name}");
        }
    }

    #[tokio::test]
    async fn an_empty_app_exports_too() {
        let (dir, store) = store();
        let path = dir.path().join("export.zip");

        let summary = export_to_path(&path, ExportFormatDto::Json, source(&store))
            .await
            .unwrap();

        assert_eq!(summary, ExportSummaryDto::default());
        assert_eq!(json(&unzip(&path), "rides.json"), serde_json::json!([]));
    }

    #[tokio::test]
    async fn a_failed_export_leaves_the_earlier_file_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("export.zip");
        std::fs::write(&path, "earlier").unwrap();
        let store = Store::unavailable("no folder");

        let result = export_to_path(&path, ExportFormatDto::Json, source(&store)).await;

        assert!(matches!(result, Err(ExportError::Storage(_))));
        assert_eq!(std::fs::read(&path).unwrap(), b"earlier");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    /** The files of an export of one workout and one ride of it */
    async fn exported(format: ExportFormatDto) -> BTreeMap<String, Vec<u8>> {
        let (dir, store) = store();
        let labels = WorkoutLabels {
            category: None,
            tags: vec!["indoor".into()],
        };
        let entry = store.library.create(&workout(), &labels).await.unwrap();
        ride(&store, entry.id.0).await;
        let path = dir.path().join("export.zip");

        let summary = export_to_path(&path, format, source(&store)).await.unwrap();

        assert_eq!((summary.workouts, summary.rides), (1, 1));
        assert_eq!(summary.unreadable, 0);
        unzip(&path)
    }

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
        (dir, store)
    }

    fn source(store: &Store) -> ExportSource<'_> {
        ExportSource {
            profiles: &store.profiles,
            library: &store.library,
            plans: &store.plans,
            history: &store.history,
        }
    }

    fn workout() -> Workout {
        Workout {
            name: "Sweet <spot>, 2×10".into(),
            blocks: vec![Block::SteadyState {
                duration_ms: 600_000,
                power: 0.9,
                cadence: None,
            }],
            cues: vec![Cue {
                block: 0,
                offset_ms: 5_000,
                message: "Go!".into(),
                duration_ms: None,
            }],
        }
    }

    async fn ride(store: &Store, library_id: i64) {
        let header = JournalHeader {
            recording_id: RecordingId::random(),
            library_id: Some(library_id),
            planned_id: None,
            workout_name: workout().name,
            started_at: STARTED_AT,
        };
        let mut builder = RecordBuilder::new(RecordingStart {
            workout: workout(),
            ftp_w: 250,
            started_at: STARTED_AT,
        });
        let measured = |power, cadence| {
            RecordingEvent::Measurement(Measurement::Trainer(TrainerMeasurement {
                power_w: Some(power),
                cadence_rpm: cadence,
                ..TrainerMeasurement::default()
            }))
        };
        for (t_ms, event) in [
            (
                0,
                RecordingEvent::Workout(WorkoutEvent::TargetChanged(Target::Power(225))),
            ),
            (1_000, measured(150, Some(90.3))),
            (2_000, RecordingEvent::Workout(WorkoutEvent::Paused)),
            (5_000, RecordingEvent::Workout(WorkoutEvent::Resumed)),
            (6_000, measured(160, None)),
            (
                6_000,
                RecordingEvent::Workout(WorkoutEvent::StepChanged {
                    step: StepRef {
                        planned: 0,
                        start_ms: 0,
                    },
                    action: StepAction::Extended { by_ms: 30_000 },
                }),
            ),
        ] {
            builder.apply(t_ms, &event);
        }
        store.journal.begin(&header).await.unwrap();
        store
            .journal
            .finish(
                &header.recording_id,
                &builder.finish(RecordEnd::Finished, 7_000),
            )
            .await
            .unwrap();
    }

    fn unzip(path: &PathBuf) -> BTreeMap<String, Vec<u8>> {
        let mut archive = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
        (0..archive.len())
            .map(|index| {
                let mut entry = archive.by_index(index).unwrap();
                let mut bytes = vec![];
                entry.read_to_end(&mut bytes).unwrap();
                (entry.name().unwrap().into_owned(), bytes)
            })
            .collect()
    }

    fn text(files: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
        String::from_utf8(files[name].clone()).unwrap()
    }

    fn json(files: &BTreeMap<String, Vec<u8>>, name: &str) -> Value {
        serde_json::from_slice(&files[name]).unwrap()
    }
}
