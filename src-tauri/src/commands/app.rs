use tauri::{AppHandle, Runtime, State};

use crate::app::quit_requests::QuitRequests;

/**
 * Quits the app, also while riding: the exit hook stops the workout and saves its ride. What the
 * frontend calls once the rider confirmed a `QUIT_REQUESTED`.
 */
#[tauri::command]
pub fn quit_app<R: Runtime>(handle: AppHandle<R>) {
    log::info!("Quitting, as the rider confirmed");
    handle.exit(0);
}

/**
 * The frontend shows the rider the question a `QUIT_REQUESTED` asks, so the next quit while
 * riding is asked about too (see `QuitRequests`).
 */
#[tauri::command]
pub fn quit_request_shown(quit_requests: State<'_, QuitRequests>) {
    quit_requests.seen();
}
