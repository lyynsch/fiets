use std::path::PathBuf;

use fiets_store::{
    planned_workouts::PlannedWorkouts, user_profiles::UserProfiles,
    workout_history::WorkoutHistory, workout_library::WorkoutLibrary,
};
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_fs::{FilePath, FsExt, OpenOptions};

use crate::{
    app::{
        error::AppResult,
        export::{export, export_to_path, ExportError, ExportSource},
    },
    ipc::export::{ExportFormatDto, ExportSummaryDto},
};

/**
 * Writes everything the rider has in Fiets to a zip at `file`: a path, or the `content://` URI
 * Android's file picker gives. The workouts are in it as .zwo and the rides as FIT, and all of
 * it in `format`. What this Fiets can't read is left out and counted.
 */
#[tauri::command(async)]
pub async fn export_data<R: Runtime>(
    file: FilePath,
    format: ExportFormatDto,
    app: AppHandle<R>,
    profiles: State<'_, UserProfiles>,
    library: State<'_, WorkoutLibrary>,
    plans: State<'_, PlannedWorkouts>,
    history: State<'_, WorkoutHistory>,
) -> AppResult<ExportSummaryDto> {
    let source = ExportSource {
        profiles: &profiles,
        library: &library,
        plans: &plans,
        history: &history,
    };
    let summary = match local_path(&file) {
        Some(path) => export_to_path(&path, format, source).await?,
        None => {
            let mut options = OpenOptions::new();
            options.write(true).truncate(true);
            let file = tokio::task::spawn_blocking(move || app.fs().open(file, options))
                .await
                .map_err(ExportError::from)?
                .map_err(ExportError::from)?;
            export(file, format, source).await?
        }
    };
    Ok(summary)
}

/** The file's path, None for a `content://` URI */
fn local_path(file: &FilePath) -> Option<PathBuf> {
    match file {
        FilePath::Path(path) => Some(path.clone()),
        FilePath::Url(url) => url.to_file_path().ok(),
    }
}
