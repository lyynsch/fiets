use std::io;
use std::path::Path;

use fiets_store::user_profiles::UserProfiles;
use fiets_store::workout_library::{WorkoutId, WorkoutLabels, WorkoutLibrary};
use fiets_workout::workout_file::WorkoutFileError;
use fiets_workout::workout_parser::{Block, Cue, Workout};
use percent_encoding::percent_decode_str;
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_fs::{FilePath, FsExt};

use crate::{
    app::{error::AppResult, intervals::IntervalsService, session},
    ipc::{
        library::{SelectedWorkout, WorkoutCategoryDto, WorkoutDetail, WorkoutSummary},
        workout::{BlockDto, CueDto},
    },
    ride::workout::WorkoutState,
};

/** A workout without a name of its own whose file's name can't be told. */
const UNNAMED_WORKOUT: &str = "Workout";

/**
 * Adds a workout file (.zwo, .mrc, .erg or FIT) to the library: a path, or the `content://`
 * URI Android's file picker gives, which the fs plugin opens. A file imported before isn't
 * added again; the workout that is already there comes back. Powers in watts need the
 * profile's FTP.
 */
#[tauri::command(async)]
pub async fn import_workout<R: Runtime>(
    file: FilePath,
    app: AppHandle<R>,
    profiles: State<'_, UserProfiles>,
    library: State<'_, WorkoutLibrary>,
) -> AppResult<WorkoutSummary> {
    let file_name = workout_file_name(&file);
    let bytes = tokio::task::spawn_blocking(move || app.fs().read(file))
        .await
        .unwrap_or_else(|e| Err(io::Error::other(e)))
        .map_err(WorkoutFileError::from)?;
    let entry = session::import_workout(&bytes, &file_name, &profiles, &library).await?;
    Ok(entry.into())
}

/**
 * Adds a workout made in the editor. Its name mustn't be empty, its blocks must be ridable as
 * meant (a duration each, powers from 0 to 1000 % of FTP, cadences from 20 to 200 rpm, repeat
 * groups with blocks and none inside another), and it has up to 20 tags of up to 30 characters.
 * Each cue needs a message of up to 500 characters; one its block doesn't hold is dropped.
 */
#[tauri::command(async)]
pub async fn create_workout(
    name: String,
    blocks: Vec<BlockDto>,
    cues: Vec<CueDto>,
    category: Option<WorkoutCategoryDto>,
    tags: Vec<String>,
    library: State<'_, WorkoutLibrary>,
) -> AppResult<WorkoutSummary> {
    let entry = library
        .create(&workout(name, blocks, cues), &labels(category, tags))
        .await?;
    Ok(entry.into())
}

/**
 * Adds a copy of a workout to the library: a plan's own workout from intervals.icu, which isn't
 * in the library, or a library one. The plan keeps its own workout, still kept in step with
 * intervals.icu.
 */
#[tauri::command(async)]
pub async fn copy_workout_to_library(
    id: i64,
    library: State<'_, WorkoutLibrary>,
) -> AppResult<WorkoutSummary> {
    let entry = library.copy_to_library(WorkoutId(id)).await?;
    Ok(entry.into())
}

/**
 * Replaces a library workout's name, blocks, cues, category and tags, under the same rules as
 * `create_workout`. A selected or running workout goes on as it was; its plans ride the new
 * blocks. An imported workout whose blocks change is no longer its file's, so importing the
 * file again adds a new copy.
 */
#[tauri::command(async)]
#[expect(
    clippy::too_many_arguments,
    reason = "Tauri passes each part of the workout and each managed state as its own argument"
)]
pub async fn update_workout(
    id: i64,
    name: String,
    blocks: Vec<BlockDto>,
    cues: Vec<CueDto>,
    category: Option<WorkoutCategoryDto>,
    tags: Vec<String>,
    library: State<'_, WorkoutLibrary>,
    intervals: State<'_, IntervalsService>,
) -> AppResult<WorkoutSummary> {
    let entry = library
        .update(
            WorkoutId(id),
            &workout(name, blocks, cues),
            &labels(category, tags),
        )
        .await?;
    // Its plans on intervals.icu get the new blocks.
    intervals.sync_soon();
    Ok(entry.into())
}

/**
 * Every workout in the library, by name.
 */
#[tauri::command(async)]
pub async fn list_workouts(library: State<'_, WorkoutLibrary>) -> AppResult<Vec<WorkoutSummary>> {
    let entries = library.list().await?;
    Ok(entries.into_iter().map(WorkoutSummary::from).collect())
}

/**
 * A library workout with its blocks. Unlike `select_workout`, it changes nothing.
 */
#[tauri::command(async)]
pub async fn get_workout(id: i64, library: State<'_, WorkoutLibrary>) -> AppResult<WorkoutDetail> {
    let workout = library.get(WorkoutId(id)).await?;
    Ok(workout.into())
}

/**
 * Renames a library workout, and with it its plans and completed workouts.
 */
#[tauri::command(async)]
pub async fn rename_workout(
    id: i64,
    name: String,
    library: State<'_, WorkoutLibrary>,
    intervals: State<'_, IntervalsService>,
) -> AppResult<WorkoutSummary> {
    let entry = library.rename(WorkoutId(id), &name).await?;
    intervals.sync_soon();
    Ok(entry.into())
}

/**
 * Makes a library workout the one `start_workout` runs, and returns it with its blocks.
 */
#[tauri::command(async)]
pub async fn select_workout(
    id: i64,
    library: State<'_, WorkoutLibrary>,
    workout_state: State<'_, WorkoutState>,
) -> AppResult<SelectedWorkout> {
    let selection = session::select_workout(WorkoutId(id), &library, &workout_state).await?;
    Ok(SelectedWorkout::from(&selection))
}

/**
 * Removes a workout from the library. A selected or running workout goes on as it is; its
 * plans and completed workouts stay, without a name.
 */
#[tauri::command(async)]
pub async fn delete_workout(id: i64, library: State<'_, WorkoutLibrary>) -> AppResult<()> {
    library.delete(WorkoutId(id)).await?;
    Ok(())
}

fn labels(category: Option<WorkoutCategoryDto>, tags: Vec<String>) -> WorkoutLabels {
    WorkoutLabels {
        category: category.map(Into::into),
        tags,
    }
}

fn workout(name: String, blocks: Vec<BlockDto>, cues: Vec<CueDto>) -> Workout {
    Workout {
        name,
        blocks: blocks.into_iter().map(Block::from).collect(),
        cues: cues.into_iter().map(Cue::from).collect(),
    }
}

/**
 * The name a workout without a name of its own gets: its file's, without the extension. A `content://`
 * URI may end in the file's path (`primary:Download/sweet-spot.zwo`) or in an id
 * (`msf:1234`); only a name with an extension is taken as the file's.
 */
fn workout_file_name(file: &FilePath) -> String {
    let stem = |path: &Path| {
        path.file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
    };
    let name = match file {
        FilePath::Path(path) => stem(path),
        FilePath::Url(url) => match url.to_file_path() {
            Ok(path) => stem(&path),
            Err(()) => url
                .path_segments()
                .and_then(|mut segments| segments.next_back())
                .map(|segment| percent_decode_str(segment).decode_utf8_lossy().into_owned())
                .and_then(|segment| {
                    let file = segment.rsplit('/').next().unwrap_or_default();
                    let (stem, _extension) = file.rsplit_once('.')?;
                    Some(stem.to_string())
                }),
        },
    };
    name.filter(|name| !name.is_empty())
        .unwrap_or_else(|| UNNAMED_WORKOUT.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name_of(file: &str) -> String {
        workout_file_name(&file.parse().unwrap())
    }

    #[test]
    fn a_path_names_the_workout_after_the_file() {
        assert_eq!(name_of("/home/rider/workouts/sweet-spot.zwo"), "sweet-spot");
        assert_eq!(name_of("file:///home/rider/sweet%20spot.zwo"), "sweet spot");
    }

    #[test]
    fn a_content_uri_names_it_after_the_file_it_ends_in() {
        assert_eq!(
            name_of("content://com.android.externalstorage.documents/document/primary%3ADownload%2Fsweet-spot.zwo"),
            "sweet-spot"
        );
    }

    #[test]
    fn a_content_uri_without_a_file_name_names_it_workout() {
        assert_eq!(
            name_of("content://com.android.providers.downloads.documents/document/msf%3A1234"),
            UNNAMED_WORKOUT
        );
    }
}
