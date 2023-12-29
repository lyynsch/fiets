// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(debug_assertions, allow(dead_code, unused_imports))]

use std::process::exit;
use log::LevelFilter;
use tokio::sync::{Mutex, RwLock};

use bluetooth::{context::{DeviceContext, try_create_context}, fms::{uuids::FMC_INDOOR_BIKE_DATA_UUID, indoor_bike_data::IndoorBikeData}};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_log::{self, LogTarget};
use tokio_util::sync::CancellationToken;

mod bluetooth;

#[tauri::command(async)]
async fn start_emit_ibd(app: State<'_, AppState>, device_ctx: State<'_, BluetoothContext>) -> Result<(), ()> {
    let ctx_opt = device_ctx.0.lock().await;
    let Some(ctx) = ctx_opt.as_ref() else {
        log::error!("Bluetooth context is none");
        return Ok(());
    };
    
    let fms_opt = ctx.fitness_machine_service.lock().await;
    let Some(fms) = fms_opt.as_ref() else {
        log::error!("FMS is none");
        return Ok(());
    };

    let new_token = CancellationToken::new();

    let mut token = app.ibd_token.write().await;
    *token = Some(new_token.clone());

    let app_handle = app.app_handler.lock().await.clone();

    let data_consumer = move |data: IndoorBikeData| {
        app_handle.emit_all("indoor_bike_data", data).unwrap();
    };

    let Ok(_) = fms.get_indoor_bike_data(data_consumer, new_token.child_token()).await else {
        log::error!("Could not subscribe to IDB.");
        return Ok(());
    };

    Ok(())
}


#[tauri::command(async)]
async fn stop_emit_ibd(app: State<'_, AppState>) -> Result<(), ()> {
    let token = app.ibd_token.read().await;
    match token.as_ref() {
        Some(t) => {
            t.cancel();
            let mut token_writer =  app.ibd_token.write().await;
            *token_writer = None;
        },
        None => {
            log::info!("No idb emission in progress.");
        }
    }
    Ok(())
}

#[tauri::command(async)]
async fn connect_fms(state:  State<'_, BluetoothContext>) -> Result<(), ()> {
    let ctx_opt = state.0.lock().await;
    let Some(ctx) = ctx_opt.as_ref() else {
        log::error!("Bluetooth context is none");
        return Ok(());
    };
    
    let fms_opt = ctx.fitness_machine_service.lock().await;
    let Some(fms) = fms_opt.as_ref() else {
        log::error!("FMS is none");
        return Ok(());
    };


    match fms.connect().await {
        Ok(_) =>  {
            log::info!("Successfully connected");
            Ok(())
        },
        Err(_) => {
            log::info!("Failed to connect");
            Ok(())
        }
    }
}

#[tauri::command]
async fn disconnect_fms(state:  State<'_, BluetoothContext>) -> Result<(), ()> {
    let ctx_opt = state.0.lock().await;
    let Some(ctx) = ctx_opt.as_ref() else {
        log::error!("Bluetooth context is none");
        return Ok(());
    };
    
    let fms_opt = ctx.fitness_machine_service.lock().await;
    let Some(fms) = fms_opt.as_ref() else {
        log::error!("FMS is none");
        return Ok(());
    };


    match fms.disconnect().await {
        Ok(_) =>  {
            log::info!("Successfully disconnected");
            Ok(())
        },
        Err(_) => {
            log::info!("Failed to disconnect");
            Ok(())
        }
    }
}

#[tauri::command]
async fn subscribe_ibd(state: State<'_, BluetoothContext>) -> Result<(), ()> {
    let ctx_opt = state.0.lock().await;
    let Some(ctx) = ctx_opt.as_ref() else {
        log::error!("Bluetooth context is none");
        return Ok(());
    };
    
    let fms_opt = ctx.fitness_machine_service.lock().await;
    let Some(fms) = fms_opt.as_ref() else {
        log::error!("FMS is none");
        return Ok(());
    };


    match fms.subscribe(FMC_INDOOR_BIKE_DATA_UUID).await {
        Ok(_) =>  {
            log::info!("Successfully subscribed");
            Ok(())
        },
        Err(_) => {
            log::info!("Failed to subscribe");
            Ok(())
        }
    }
}

#[tauri::command]
async fn unsubscribe_ibd(state: State<'_, BluetoothContext>) -> Result<(), ()> {
    let ctx_opt = state.0.lock().await;
    let Some(ctx) = ctx_opt.as_ref() else {
        log::error!("Bluetooth context is none");
        return Ok(());
    };
    
    let fms_opt = ctx.fitness_machine_service.lock().await;
    let Some(fms) = fms_opt.as_ref() else {
        log::error!("FMS is none");
        return Ok(());
    };


    match fms.unsubscribe(FMC_INDOOR_BIKE_DATA_UUID).await {
        Ok(_) =>  {
            log::info!("Successfully unsubscribed");
            Ok(())
        },
        Err(_) => {
            log::info!("Failed to unsubscribe");
            Ok(())
        },
    }
}

struct BluetoothContext(Mutex<Option<DeviceContext>>);

struct AppState {
    app_handler: Mutex<AppHandle>,
    ibd_token: RwLock<Option<CancellationToken>>
}

async fn init_app_state(handle: AppHandle) {
    log::debug!("Initializing app state.");
    let device_context = try_create_context().await;
    let context = match device_context {
        Ok(context) => Some(context),
        Err(e) => {
            log::error!("Failed to initialize bluetooth context: {e}");
            None
        }
    };
    
    handle.manage(AppState { app_handler: Mutex::new(handle.clone()), ibd_token: RwLock::new(None) });
    handle.manage(BluetoothContext(Mutex::new(context)));
}


fn main() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::default()
                .level(LevelFilter::Debug)
                .targets([LogTarget::Stdout, LogTarget::Webview])
                .build(),
        )
        .setup(move |app| {
            match tauri::async_runtime::block_on(
                tauri::async_runtime::spawn(init_app_state(app.app_handle()))
            ) {
                Ok(_) => Ok(()),
                Err(e) => {
                    log::error!("Failed to initialize app state, {e}");
                    exit(1);
                }
            }
        })
        .invoke_handler(
            tauri::generate_handler![
                connect_fms,
                disconnect_fms,
                subscribe_ibd,
                unsubscribe_ibd,
                start_emit_ibd,
                stop_emit_ibd
            ]
        )
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
