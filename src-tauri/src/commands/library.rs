use std::path::Path;

use tauri::State;
use fiets_store::user_profiles::UserProfiles;
use fiets_store::workout_library::{WorkoutId, WorkoutLabels, WorkoutLibrary};
use fiets_workout::workout_parser::{Block, Workout};

use crate::{
    app::{error::AppResult, intervals::IntervalsService, session},
    ipc::{
        library::{SelectedWorkout, WorkoutCategoryDto, WorkoutDetail, WorkoutSummary},
        workout::BlockDto,
    },
    ride::workout::WorkoutState,
};

/**
 * Adds a workout file (.zwo, .mrc, .erg or FIT) to the library. A file imported before isn't
 * added again; the workout that is already there comes back. Powers in watts need the
 * profile's FTP.
 */
#[tauri::command(async)]
pub async fn import_workout(
    file: &Path,
    profiles: State<'_, UserProfiles>,
    library: State<'_, WorkoutLibrary>,
) -> AppResult<WorkoutSummary> {
    let entry = session::import_workout(file, &profiles, &library).await?;
    Ok(entry.into())
}

/**
 * Adds a workout made in the editor. Its name mustn't be empty, its blocks must be ridable as
 * meant (a duration each, powers from 0 to 1000 % of FTP, cadences from 20 to 200 rpm, repeat
 * groups with blocks and none inside another), and it has up to 20 tags of up to 30 characters.
 */
#[tauri::command(async)]
pub async fn create_workout(
    name: String,
    blocks: Vec<BlockDto>,
    category: Option<WorkoutCategoryDto>,
    tags: Vec<String>,
    library: State<'_, WorkoutLibrary>,
) -> AppResult<WorkoutSummary> {
    let entry = library
        .create(&workout(name, blocks), &labels(category, tags))
        .await?;
    Ok(entry.into())
}

/**
 * Replaces a library workout's name, blocks, category and tags, under the same rules as
 * `create_workout`. A selected or running workout goes on as it was; its plans ride the new
 * blocks. An imported workout whose blocks change is no longer its file's, so importing the
 * file again adds a new copy.
 */
#[tauri::command(async)]
pub async fn update_workout(
    id: i64,
    name: String,
    blocks: Vec<BlockDto>,
    category: Option<WorkoutCategoryDto>,
    tags: Vec<String>,
    library: State<'_, WorkoutLibrary>,
    intervals: State<'_, IntervalsService>,
) -> AppResult<WorkoutSummary> {
    let entry = library
        .update(
            WorkoutId(id),
            &workout(name, blocks),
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

fn workout(name: String, blocks: Vec<BlockDto>) -> Workout {
    Workout {
        name,
        blocks: blocks.into_iter().map(Block::from).collect(),
    }
}
