use tauri::State;

use crate::app::{
    error::{AppError, AppResult},
    pending_errors::PendingAppErrors,
};

/**
 * The APP_ERRORs reported before the frontend listened, oldest first. Call it once, after
 * listening to APP_ERROR: later errors come as events.
 */
#[tauri::command(async)]
pub async fn take_pending_app_errors(
    pending: State<'_, PendingAppErrors>,
) -> AppResult<Vec<AppError>> {
    Ok(pending.take())
}
