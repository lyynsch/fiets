use fiets_store::workout_history::CompletedWorkoutId;
use tauri::{AppHandle, Runtime, State};

use crate::{
    app::{error::AppResult, intervals::IntervalsService},
    ipc::intervals::IntervalsStatusDto,
};

/**
 * The connection to intervals.icu. Changes come as INTERVALS_STATUS.
 */
#[tauri::command]
pub fn get_intervals_status(intervals: State<'_, IntervalsService>) -> IntervalsStatusDto {
    IntervalsStatusDto::from(&intervals.status())
}

/**
 * Opens intervals.icu's sign-in in the browser and waits (up to 5 min) for the rider to allow
 * Fiets, then syncs. `cancel_connect_intervals` stops the wait. Another athlete than the plans
 * are linked to fails as `anotherAthlete`, unless `replace` (the rider said so: their plans
 * are unlinked).
 */
#[tauri::command(async)]
pub async fn connect_intervals<R: Runtime>(
    replace: Option<bool>,
    app: AppHandle<R>,
    intervals: State<'_, IntervalsService>,
) -> AppResult<IntervalsStatusDto> {
    let status = intervals
        .connect(replace.unwrap_or(false), |url| open_in_browser(&app, url))
        .await?;
    Ok(IntervalsStatusDto::from(&status))
}

/**
 * Opens `url` in the rider's browser. Android has no process to start for it: the shell
 * plugin sends the intent from Kotlin there.
 */
// The shell plugin's `open` is deprecated in favour of tauri-plugin-opener, which Fiets doesn't
// use yet.
#[cfg_attr(target_os = "android", allow(deprecated))]
pub(crate) fn open_in_browser<R: Runtime>(app: &AppHandle<R>, url: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        use tauri_plugin_shell::ShellExt;
        app.shell().open(url, None).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        open::that_detached(url).map_err(|e| e.to_string())
    }
}

#[tauri::command(async)]
pub async fn cancel_connect_intervals(intervals: State<'_, IntervalsService>) -> AppResult<()> {
    intervals.cancel_connect().await;
    Ok(())
}

/**
 * Ends Fiets's access to intervals.icu and forgets the token. The plans stay.
 */
#[tauri::command(async)]
pub async fn disconnect_intervals(
    intervals: State<'_, IntervalsService>,
) -> AppResult<IntervalsStatusDto> {
    let status = intervals.disconnect().await?;
    Ok(IntervalsStatusDto::from(&status))
}

/**
 * Uploads the rides due and syncs the plans soon.
 */
#[tauri::command]
pub fn sync_intervals(intervals: State<'_, IntervalsService>) {
    intervals.sync_soon();
}

/**
 * Uploads a completed workout soon: one ridden before Fiets was connected, or one that failed.
 */
#[tauri::command(async)]
pub async fn upload_completed_workout(
    id: i64,
    intervals: State<'_, IntervalsService>,
) -> AppResult<()> {
    intervals.upload(CompletedWorkoutId(id)).await?;
    Ok(())
}
