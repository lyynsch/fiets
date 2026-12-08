use tauri::{AppHandle, Runtime};

/**
 * Quits the app, also while riding: the exit hook stops the workout and saves its ride. What the
 * frontend calls once the rider confirmed a `QUIT_REQUESTED`.
 */
#[tauri::command]
pub fn quit_app<R: Runtime>(handle: AppHandle<R>) {
    log::info!("Quitting, as the rider confirmed");
    handle.exit(0);
}
