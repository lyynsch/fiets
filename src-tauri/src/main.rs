// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Mutex;

use bluetooth::context::{DeviceContext, try_create_context};
use tauri::{AppHandle, Manager};

mod bluetooth;

// Learn more about Tauri commands at https://tauri.app/v1/guides/features/command
#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

struct AppState {
    app_handle: Mutex<AppHandle>,
    device_context: Mutex<Option<DeviceContext>>,
}

pub async fn init_app_state(handle: &AppHandle) {
    log::debug!("Initializing app state.");
    let device_context = try_create_context().await;
    let context = match device_context {
        Ok(context) => Some(context),
        Err(e) => {
            log::error!("Failed to initialize bluetooth context: {e}");
            None
        }
    };

    let app_state = AppState {
        app_handle: Mutex::new(handle.clone()),
        device_context: Mutex::new(context)
    };

    handle.manage(app_state);
}

fn main() {
    tauri::Builder::default()
        .setup(move |app| {
            init_app_state(&app.app_handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![greet])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
