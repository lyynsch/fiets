use tauri::State;
use fliets_store::workout_history::CompletedWorkoutId;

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
 * Fliets, then syncs. `cancel_connect_intervals` stops the wait.
 */
#[tauri::command(async)]
pub async fn connect_intervals(
    intervals: State<'_, IntervalsService>,
) -> AppResult<IntervalsStatusDto> {
    let status = intervals
        .connect(|url| open::that_detached(url).map_err(|e| e.to_string()))
        .await?;
    Ok(IntervalsStatusDto::from(&status))
}

#[tauri::command(async)]
pub async fn cancel_connect_intervals(intervals: State<'_, IntervalsService>) -> AppResult<()> {
    intervals.cancel_connect().await;
    Ok(())
}

/**
 * Ends Fliets's access to intervals.icu and forgets the token. The plans stay.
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
 * Uploads a completed workout soon: one ridden before Fliets was connected, or one that failed.
 */
#[tauri::command(async)]
pub async fn upload_completed_workout(
    id: i64,
    intervals: State<'_, IntervalsService>,
) -> AppResult<()> {
    intervals.upload(CompletedWorkoutId(id)).await?;
    Ok(())
}
