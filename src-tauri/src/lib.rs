// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bluetooth;
mod commands;
mod ride;

use std::time::Duration;

use log::LevelFilter;
use tauri::{AppHandle, Manager, RunEvent};
use tauri_plugin_log::{self, Target, TargetKind};

use app::{
    channels::{manage_channels, AppErrorChannel, BluetoothStatusChannel},
    emitters::spawn_emitters,
    session::{self, get_or_create_context},
    state::Slot,
};
use bluetooth::{device_context::DeviceContext, fms_provider::FmsProvider};
use commands::{
    device::{
        connect_to_device, connect_to_heart_rate_monitor, disconnect_from_device,
        disconnect_from_heart_rate_monitor, get_bluetooth_status, get_connected_fms_device,
        get_fms_devices, start_fms_device_listener, stop_fms_device_listener,
    },
    trainer::set_target_power,
    workout::{
        get_workout_status, parse_workout, pause_workout, resume_workout, set_workout_intensity,
        start_workout, stop_workout,
    },
};
use ride::{heart_rate_monitor::HeartRateMonitor, trainer::Trainer, workout::WorkoutState};

/**
 * How long the exit hook may take to stop the workout, release the trainer and disconnect it
 * and the heart rate monitor.
 */
const EXIT_TIMEOUT: Duration = Duration::from_secs(3);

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
            app.manage(WorkoutState::default());
            let receivers = manage_channels(app);

            // Services that can be missing (no Bluetooth adapter, no trainer yet) or replaced
            // live in slots, so commands return an AppError instead of panicking.
            app.manage(Slot::<DeviceContext>::default());
            app.manage(Slot::<FmsProvider>::default());
            app.manage(Slot::<Trainer>::default());
            app.manage(Slot::<HeartRateMonitor>::default());

            spawn_emitters(app.handle(), receivers);

            // Set up Bluetooth eagerly, which also starts following its status. If it fails
            // the app keeps running and the next Bluetooth command tries again.
            let bluetooth_handle = app.handle().clone();
            let bluetooth_errors = app.state::<AppErrorChannel>().sender.clone();
            tauri::async_runtime::spawn(async move {
                let device_context = bluetooth_handle.state::<Slot<DeviceContext>>();
                let status = bluetooth_handle.state::<BluetoothStatusChannel>();
                match get_or_create_context(&device_context, &status).await {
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
            get_bluetooth_status,
            get_fms_devices,
            set_target_power,
            connect_to_device,
            disconnect_from_device,
            connect_to_heart_rate_monitor,
            disconnect_from_heart_rate_monitor,
            get_connected_fms_device,
            start_fms_device_listener,
            stop_fms_device_listener,
            parse_workout,
            start_workout,
            stop_workout,
            pause_workout,
            resume_workout,
            set_workout_intensity,
            get_workout_status
        ])
        .build(tauri::generate_context!());

    let app = match result {
        Ok(app) => app,
        Err(e) => {
            log::error!("Error while running tauri application: {e}");
            std::process::exit(1);
        }
    };
    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            on_exit(handle);
        }
    });
}

/**
 * Leaves the trainer as another app would expect it: no workout setting targets, out of ERG,
 * not controlled and disconnected. Disconnects the heart rate monitor too. Runs on the main
 * thread, outside the async runtime, so it may block on it. Gives up after `EXIT_TIMEOUT`, so a
 * hanging trainer can't keep the app open.
 */
fn on_exit(handle: &AppHandle) {
    log::info!("Exiting, shutting the session down.");
    let workout_state = handle.state::<WorkoutState>();
    let trainer = handle.state::<Slot<Trainer>>();
    let heart_rate_monitor = handle.state::<Slot<HeartRateMonitor>>();
    let fms_provider = handle.state::<Slot<FmsProvider>>();
    let shutdown = session::shutdown(
        &workout_state,
        &trainer,
        &heart_rate_monitor,
        &fms_provider,
    );

    let result = tauri::async_runtime::block_on(tokio::time::timeout(EXIT_TIMEOUT, shutdown));
    if result.is_err() {
        log::warn!("Shutting the session down timed out");
    }
}
