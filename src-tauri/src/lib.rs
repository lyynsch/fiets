// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bluetooth;
mod commands;
mod ride;
mod workout;

use log::LevelFilter;
use tauri::Manager;
use tauri_plugin_log::{self, Target, TargetKind};

use app::{
    channels::{manage_channels, AppErrorChannel},
    emitters::spawn_emitters,
    session::{get_or_create_context, ConnectedFmsDevice},
    state::Slot,
};
use bluetooth::{device_context::DeviceContext, fms::fms_provider::FmsProvider};
use commands::{
    device::{
        connect_to_device, get_connected_fms_device, get_fms_devices, start_fms_device_listener,
        stop_fms_device_listener,
    },
    trainer::{create_fms_for_connected_device, set_target_power, start_emit_ibd, stop_emit_ibd},
    workout::{
        parse_workout, pause_workout, resume_workout, start_workout, stop_workout,
        WorkoutAppState,
    },
};
use ride::trainer::Trainer;

/**
 * Panics in spawned tasks don't exit the app, they end the task. Log them through the log
 * plugin so they show up in the webview console and log output, not only on stderr.
 */
fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("Panic: {info}");
        default_hook(info);
    }));
}

/*
* TODO:
- add command to disconnect from device
*/
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = fix_path_env::fix();
    install_panic_hook();

    let result = tauri::Builder::default()
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_log::Builder::default()
                .level(LevelFilter::Debug)
                .clear_targets()
                .targets([
                    Target::new(TargetKind::Webview),
                    Target::new(TargetKind::Stdout),
                ])
                .build(),
        )
        .setup(|app| {
            log::debug!("Initializing app state.");
            app.manage(WorkoutAppState::default());
            let receivers = manage_channels(app);

            // Services that can be missing (no Bluetooth adapter, no trainer yet) or replaced
            // live in slots, so commands return an AppError instead of panicking.
            app.manage(Slot::<DeviceContext>::default());
            app.manage(Slot::<FmsProvider>::default());
            app.manage(Slot::<ConnectedFmsDevice>::default());
            app.manage(Slot::<Trainer>::default());

            spawn_emitters(app.handle(), receivers);

            // Set up Bluetooth eagerly. If it fails the app keeps running and the next
            // Bluetooth command tries again.
            let bluetooth_handle = app.handle().clone();
            let bluetooth_errors = app.state::<AppErrorChannel>().sender.clone();
            tauri::async_runtime::spawn(async move {
                let device_context = bluetooth_handle.state::<Slot<DeviceContext>>();
                match get_or_create_context(&device_context).await {
                    Ok(_) => log::info!("Initialized Bluetooth"),
                    Err(e) => {
                        log::error!("{e}");
                        if bluetooth_errors.send(e).await.is_err() {
                            log::warn!("Could not report the error, error channel closed");
                        }
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_fms_devices,
            start_emit_ibd,
            stop_emit_ibd,
            set_target_power,
            connect_to_device,
            get_connected_fms_device,
            start_fms_device_listener,
            stop_fms_device_listener,
            parse_workout,
            start_workout,
            stop_workout,
            pause_workout,
            resume_workout,
            create_fms_for_connected_device
        ])
        .run(tauri::generate_context!());

    if let Err(e) = result {
        log::error!("Error while running tauri application: {e}");
        std::process::exit(1);
    }
}
