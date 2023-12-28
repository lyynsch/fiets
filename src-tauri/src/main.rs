// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(debug_assertions, allow(dead_code, unused_imports))]

use std::process::exit;
use log::LevelFilter;
use tokio::sync::Mutex;

use bluetooth::{context::{DeviceContext, try_create_context}, fms::uuids::FMC_INDOOR_BIKE_DATA_UUID};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_log::{self, LogTarget};

mod bluetooth;

// Learn more about Tauri commands at https://tauri.app/v1/guides/features/command
#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[tauri::command(async)]
async fn connect_fms(state:  State<'_, BluetoothContext>) -> Result<(), ()> {
    println!("Connecting");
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
async fn subscribe_ibd(state:  State<'_, BluetoothContext>) -> Result<(), ()> {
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
async fn unsubscribe_ibd(state:  State<'_, BluetoothContext>) -> Result<(), ()> {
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

pub async fn init_app_state(handle: AppHandle) {
    log::debug!("Initializing app state.");
    let device_context = try_create_context().await;
    let context = match device_context {
        Ok(context) => Some(context),
        Err(e) => {
            log::error!("Failed to initialize bluetooth context: {e}");
            None
        }
    };
    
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
                greet,
                connect_fms,
                disconnect_fms,
                subscribe_ibd,
                unsubscribe_ibd
            ]
        )
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
