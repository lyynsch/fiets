// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(debug_assertions, allow(dead_code, unused_imports))]

mod bluetooth;
mod ride;

use bluetooth::commands::list_fms_devices;

use std::{ process::exit, sync::Arc, error::Error };
use log::LevelFilter;
use ride::ride_data::RideData;
use tokio::{ sync::{ Mutex, RwLock }, time::error::Elapsed };

use bluetooth::{
    context::{ DeviceContext, try_create_context },
    fms::{
        uuids::FMC_INDOOR_BIKE_DATA_UUID,
        indoor_bike_data::IndoorBikeData,
        control_point::FMControlPointOpCode,
    },
};
use tauri::{ AppHandle, Manager, State, async_runtime::handle };
use tauri_plugin_log::{ self, LogTarget };
use tokio_util::sync::CancellationToken;

use crate::ride::{ ride_data::RideDataProvider, ride_controller::RideController };



/**
 * POC commands to check if connecting to devices
 * sending commands and receiving notifications works
 */
#[tauri::command(async)]
async fn start_emit_ibd(data_provider: State<'_, RideDataProvider>) -> Result<(), ()> {
    data_provider.start_stream().await;
    Ok(())
}

#[tauri::command(async)]
async fn stop_emit_ibd(data_provider: State<'_, RideDataProvider>) -> Result<(), ()> {
    data_provider.stop_stream().await;
    Ok(())
}

#[tauri::command(async)]
async fn set_target_power(power: i16, controller: State<'_, RideController>) -> Result<(), ()> {
    match controller.set_target_power(power).await {
        Ok(_) => {
            log::info!("Successfully set target power");
            Ok(())
        }
        Err(_) => {
            log::info!("Failed to set target power");
            Ok(())
        }
    }
}

struct BluetoothContext(Arc<Mutex<DeviceContext>>);

struct AppState {
    app_handler: Arc<Mutex<AppHandle>>,
}

struct InitError();
unsafe impl Send for InitError {}

/**
 * TODO: Write non-blocking initialization.
 * Show some kind of indicator when the devices were found
 * and everything is connected.
 */
async fn init_app_state(handle: &AppHandle) -> Result<(), Box<dyn Error>> {
    log::debug!("Initializing app state.");
    let device_context = try_create_context().await;
    let context = match device_context {
        Ok(context) => context,
        Err(e) => {
            log::error!("Failed to initialize bluetooth context: {e}");
            panic!("Could not create device context");
        }
    };

    handle.manage(context.clone());
    
    let provider = RideDataProvider::new(
        Arc::new(Mutex::new(context.clone())),
        Arc::new(Mutex::new(handle.clone()))
    );
    handle.manage(provider);

    let ride_controller = RideController::new(Arc::new(Mutex::new(context.clone())));
    handle.manage(ride_controller);

    handle.manage(AppState {
        app_handler: Arc::new(Mutex::new(handle.clone())),
    });

    Ok(())
}

fn main() {
    tauri::Builder
        ::default()
        .plugin(
            tauri_plugin_log::Builder
                ::default()
                .level(LevelFilter::Debug)
                .targets([LogTarget::Stdout, LogTarget::Webview])
                .build()
        )
        .setup(move |app| {
            let handle = app.handle();
            tauri::async_runtime::spawn(async move {
                match init_app_state(&handle).await {
                    Ok(_) => {
                        log::info!("App initialized");
                        tauri::async_runtime::spawn(async move {
                            let p = handle.state::<RideDataProvider>();
                            let _ = p.intialize().await;
                        });
                    }
                    Err(_) => {
                        log::error!("Could not initialize app.");
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_fms_devices,
            start_emit_ibd, 
            stop_emit_ibd,
            set_target_power
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
