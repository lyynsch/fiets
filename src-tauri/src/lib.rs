// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(debug_assertions, allow(dead_code, unused_imports))]

mod bluetooth;
mod error;
mod events;
mod ride;
mod state;
mod workout;

use std::sync::Arc;

use bluetooth::{
    commands::{
        connect_to_device, create_fms_for_connected_device, get_connected_fms_device,
        get_fms_devices, replace_trainer, start_fms_device_listener, stop_fms_device_listener,
        ConnectedFmsDevice,
    },
    device_context::{get_or_create_context, DeviceContext, DeviceInfo},
    device_list::DeviceList,
    dto::BluetoothDevice,
    fms::{fitness_machine_service::find_fitness_machine_service, fms_provider::FmsProvider},
};
use error::{AppError, AppResult};
use events::{APP_ERROR, DEVICE_INFO, RIDE_DATA, WORKOUT_FINISHED};
use log::LevelFilter;
use ride::{
    ride_data::RideData,
    target::{ErrorSink, TargetSink as _},
    trainer::Trainer,
};
use state::Slot;
use tokio::sync::{
    mpsc::{channel, Sender},
    Mutex,
};

use btleplug::{api::Peripheral as _, platform::PeripheralId};
use tauri::{Emitter as _, Manager, State};
use tauri_plugin_log::{self, Target, TargetKind};

use workout::commands::{
    parse_workout, pause_workout, resume_workout, start_workout, stop_running_workout,
    stop_workout, WorkoutAppState, WorkoutAppStateInner,
};

/**
 * POC commands to check if connecting to devices
 * sending commands and receiving notifications works
 */
#[tauri::command(async)]
async fn start_emit_ibd(trainer: State<'_, Slot<Trainer>>) -> AppResult<()> {
    let trainer = trainer.get().await.ok_or(AppError::NoTrainer)?;
    trainer.ride_data_provider.start_stream().await?;
    Ok(())
}

#[tauri::command(async)]
async fn stop_emit_ibd(trainer: State<'_, Slot<Trainer>>) -> AppResult<()> {
    if let Some(trainer) = trainer.get().await {
        trainer.ride_data_provider.stop_stream().await;
    }
    Ok(())
}

/**
 * Sets the target power and returns at once. The trainer's target writer applies it, and
 * failures arrive as APP_ERROR.
 */
#[tauri::command(async)]
async fn set_target_power(power: u16, trainer: State<'_, Slot<Trainer>>) -> AppResult<()> {
    let trainer = trainer.get().await.ok_or(AppError::NoTrainer)?;
    trainer.targets.set(ride::target::Target::Power(power));
    Ok(())
}

/**
 * Looks for a fitness machine among the known peripherals and sets it up as the trainer.
 */
#[tauri::command(async)]
async fn init_fms(
    device_context: State<'_, Slot<DeviceContext>>,
    ride_data: State<'_, RideDataChannel>,
    app_errors: State<'_, AppErrorChannel>,
    trainer: State<'_, Slot<Trainer>>,
    workout_state: State<'_, WorkoutAppState>,
) -> AppResult<()> {
    let device_context = get_or_create_context(&device_context).await?;
    let fms = find_fitness_machine_service(&device_context).await?;

    // Stopped first, so the workout doesn't set targets while the new trainer requests control.
    // Its final Free target can still overlap the setup (KNOWN_ISSUES).
    stop_running_workout(&workout_state).await;
    let new_trainer = Trainer::setup(
        fms,
        ride_data.sender.clone(),
        app_errors.trainer_errors(),
    )
    .await?;
    replace_trainer(&trainer, &workout_state, Some(new_trainer)).await;
    log::info!("Successfully initialized fms");
    Ok(())
}

//*************************************
// App state structs
// ************************************
struct RideDataChannel {
    sender: Sender<RideData>,
}

struct DeviceInfoChannel {
    sender: Sender<DeviceInfo>,
}

/**
 * Errors from background tasks, emitted to the frontend as APP_ERROR
 */
struct AppErrorChannel {
    sender: Sender<AppError>,
}

impl AppErrorChannel {
    /**
     * Reports a trainer's background errors (the target writer's) as APP_ERROR.
     */
    fn trainer_errors(&self) -> ErrorSink {
        let sender = self.sender.clone();
        Arc::new(move |e| {
            if let Err(e) = sender.try_send(AppError::from(e)) {
                log::warn!("Could not report a trainer error: {e}");
            }
        })
    }
}

/**
 * Sent when a workout ran all its blocks, emitted to the frontend as WORKOUT_FINISHED
 */
struct WorkoutFinishedChannel {
    sender: Sender<()>,
}

/**
 * Whether the peripheral is the one the trainer is connected to.
 */
async fn is_trainer_device(trainer: Option<&Trainer>, id: &PeripheralId) -> bool {
    let Some(trainer) = trainer else {
        return false;
    };

    match trainer.fms.get_connected_device().await {
        Some(device) => device.id() == *id,
        None => false,
    }
}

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
    let (ride_data_sender, mut ride_data_receiver) = channel::<RideData>(32);
    let (device_info_sender, mut device_info_receiver) = channel::<DeviceInfo>(32);
    let (app_error_sender, mut app_error_receiver) = channel::<AppError>(32);
    let (workout_finished_sender, mut workout_finished_receiver) = channel::<()>(4);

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
        .setup(move |app| {
            // add data to app state
            log::debug!("Initializing app state.");
            app.manage(Mutex::new(WorkoutAppStateInner::default()));
            app.manage(RideDataChannel {
                sender: ride_data_sender.clone(),
            });

            app.manage(DeviceInfoChannel {
                sender: device_info_sender.clone(),
            });

            app.manage(AppErrorChannel {
                sender: app_error_sender.clone(),
            });
            app.manage(WorkoutFinishedChannel {
                sender: workout_finished_sender.clone(),
            });

            // Services that can be missing (no Bluetooth adapter, no trainer yet) or replaced
            // live in slots, so commands return an AppError instead of panicking.
            app.manage(Slot::<DeviceContext>::default());
            app.manage(Slot::<FmsProvider>::default());
            app.manage(Slot::<ConnectedFmsDevice>::default());
            app.manage(Slot::<Trainer>::default());

            // Set up Bluetooth eagerly. If it fails the app keeps running and the next
            // Bluetooth command tries again.
            let bluetooth_handle = app.handle().clone();
            let bluetooth_errors = app_error_sender.clone();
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

            // spawn thread for sending errors from background tasks
            let app_error_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                while let Some(app_error) = app_error_receiver.recv().await {
                    if let Err(e) = app_error_handle.emit(APP_ERROR, &app_error) {
                        log::error!("Failed to emit app error '{app_error}': {e}");
                    }
                }
            });

            let workout_finished_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                while workout_finished_receiver.recv().await.is_some() {
                    if let Err(e) = workout_finished_handle.emit(WORKOUT_FINISHED, ()) {
                        log::error!("Failed to emit workout finished: {e}");
                    }
                }
            });

            // spawn thread for sending ride_data
            let ride_data_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                while let Some(ride_data) = ride_data_receiver.recv().await {
                    if let Err(e) = ride_data_handle.emit(RIDE_DATA, ride_data) {
                        log::error!("Failed to emit ride data: {e}");
                    }
                }
            });

            // Keeps the list of discovered devices and emits it when it changes.
            let device_info_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut devices = DeviceList::new();
                while let Some(info) = device_info_receiver.recv().await {
                    let trainer = device_info_handle.state::<Slot<Trainer>>().get().await;
                    let is_connected = is_trainer_device(trainer.as_ref(), &info.id).await;
                    let device = BluetoothDevice::new(info.name, is_connected, info.address);
                    if !devices.update(info.id, device) {
                        continue;
                    }

                    if let Err(e) = device_info_handle.emit(DEVICE_INFO, devices.devices()) {
                        log::error!("Failed to emit device info: {e}");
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
            init_fms,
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
