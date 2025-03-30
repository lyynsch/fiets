// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(debug_assertions, allow(dead_code, unused_imports))]

mod bluetooth;
mod events;
mod ride;
mod workout;

use bluetooth::{
    commands::{
        connect_to_device, create_fms_for_connected_device, get_connected_fms_device, get_fms_devices, start_fms_device_listener, stop_fms_device_listener
    }, device_context::{
        try_create_context, 
        DeviceContext, 
        DeviceInfo
    }, dto::BluetoothDevice, fms::{
        control_point::FMControlPointOpCode, fitness_machine_service::find_fitness_machine_service, fms_provider::FmsProvider, indoor_bike_data::IndoorBikeData, uuids::FMC_INDOOR_BIKE_DATA_UUID
    }
};
use events::{DEVICE_INFO, RIDE_DATA};
use log::LevelFilter;
use ride::{
    ride_controller::RideController, 
    ride_data_provider::RideDataProvider,
    ride_data::RideData
};
use std::{
    borrow::{Borrow, BorrowMut},
    error::Error,
    process::exit,
    sync::Arc,
};
use tokio::{
    sync::{
        mpsc::{channel, Receiver, Sender},
        Mutex, RwLock,
    },
    time::error::Elapsed,
};

use tauri::{async_runtime::handle, AppHandle, Emitter as _, Manager, State};
use tauri_plugin_log::{self, Target, TargetKind};
use tokio_util::sync::CancellationToken;

use workout::commands::{
    parse_workout, 
    pause_workout,
    resume_workout,
    start_workout, 
    stop_workout,
    WorkoutAppStateInner
};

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
async fn set_target_power(power: u16, controller: State<'_, RideController>) -> Result<(), ()> {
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

#[tauri::command(async)]
async fn init_fms(handle: AppHandle) -> Result<(), ()> {
    match init_fitness_machine_service(&handle).await {
        Ok(_) => {
            log::info!("Successfully initialized fms");
            Ok(())
        }
        Err(_) => {
            log::info!("Failed to initialize fms");
            Ok(())
        }
    }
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

//*************************************
// Init functions
// ************************************

/**
 * Creates a FitnessMachineService and adds it to the app state.
 * If creating the FitnessMachineService was successful, a RideDataProvider and a
 * RideController are added to the app state.
 */
async fn init_fitness_machine_service(handle: &AppHandle) -> Result<(), Box<dyn Error>> {
    log::debug!("Initializing fitness machine service.");

    let context = handle.state::<DeviceContext>();
    let fms = find_fitness_machine_service(&context).await;
    let rd_channel = handle.state::<RideDataChannel>();
    match fms {
        Some(f) => {
            handle.manage(f.clone());
            log::info!("Added FMS to state");

            let provider = RideDataProvider::new(
                Arc::new(Mutex::new(f.clone())),
                Arc::new(Mutex::new(rd_channel.sender.clone())),
            );
            handle.manage(provider);
            log::debug!("Added RideDataProvider to app state.");

            let ride_controller = RideController::new(Mutex::new(f.clone()));
            handle.manage(Mutex::new(ride_controller));
            log::debug!("Added RideController to app state.");
        }
        None => {
            log::debug!("Did not find a fitness machine service on app start up");
        }
    }

    Ok(())
}

/**
 * Creates all necessary services and adds them to the app state
 */
async fn init_app_state_services(handle: &AppHandle) -> Result<(), Box<dyn Error>> {
    let context = init_device_context(handle).await?;
    init_fms_provider(handle, context);
    Ok(())
}

/**
 * Creates a DeviceContext and adds it to the app state
 */
async fn init_device_context(handle: &AppHandle) -> Result<DeviceContext, Box<dyn Error>> {
    let device_context = try_create_context().await;
    let context = match device_context {
        Ok(context) => context,
        Err(e) => {
            log::error!("Failed to initialize bluetooth context: {e}");
            panic!("Could not create device context");
        }
    };

    handle.manage(context.clone());
    log::debug!("Added DeviceContext to app state.");
    Ok(context)
}

/**
 * Creates a FmsProvider and adds it to the app state
 */
fn init_fms_provider(handle: &AppHandle, device_context: DeviceContext) {
    let fms_provider = FmsProvider::new(device_context);
    handle.manage(fms_provider);
    log::debug!("Added FmsProvider to app state.");
}

async fn start_ride_data_event_emitter(
    handle: AppHandle,
    mut ride_data_receiver: Receiver<RideData>,
    token: CancellationToken,
) -> Result<(), Box<dyn Error>> {
    tauri::async_runtime::spawn(async move {
        loop {
            if token.is_cancelled() {
                break;
            }

            if let Some(ride_data) = ride_data_receiver.recv().await {
                handle.emit("indoor_bike_data", ride_data).unwrap();
            }
        }
    });
    Ok(())
}

/*
* TODO:
- add command to disconnect from device
- clean up error handling
*/
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = fix_path_env::fix();
    let (ride_data_sender, mut ride_data_receiver) = channel::<RideData>(32);
    let (device_info_sender, mut device_info_receiver) = channel::<DeviceInfo>(32);


    tauri::Builder::default()
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_log::Builder::default()
                .level(LevelFilter::Debug)
                .clear_targets()
                .targets([
                    Target::new(TargetKind::Webview),
                    Target::new(TargetKind::Stdout)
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

            // setup services
            let app_services_handle = app.handle().clone();

            tauri::async_runtime::spawn(async move {
                match init_app_state_services(&app_services_handle).await {
                    Ok(_) => {
                        log::info!("Initialized app state services");
                    }
                    Err(_) => {
                        log::error!("Could not initialize app state services.");
                        panic!("Could not initialize app state services.")
                    }
                }
            });

            // spawn thread for sending ride_data
            let ride_data_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    if let Some(ride_data) = ride_data_receiver.recv().await {
                        ride_data_handle.emit(RIDE_DATA, ride_data).unwrap();
                    }
                }
            });

            // spawn thread for sending device infos
            let device_info_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    if let Some(_) = device_info_receiver.recv().await {
                        log::debug!("Received device info");
                        let devices = get_fms_devices(device_info_handle.clone()).await;
                        if let Ok(d) = devices {
                            let _ = device_info_handle.emit(DEVICE_INFO, &d);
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
        .run(tauri::generate_context!())
        .expect("Error while running tauri application");
}
