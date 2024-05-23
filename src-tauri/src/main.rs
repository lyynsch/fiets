// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(debug_assertions, allow(dead_code, unused_imports))]

mod bluetooth;
mod ride;
mod events;

use bluetooth::{
    commands::{
        connect_to_device, 
        get_connected_fms_device, 
        get_fms_devices,
        stop_fms_device_listener,
        start_fms_device_listener
    }, 
    device_context::DeviceInfo, 
    fms::fms_provider::FmsProvider
};

use std::{ borrow::{Borrow, BorrowMut}, error::Error, process::exit, sync::Arc };
use log::LevelFilter;
use ride::ride_data::RideData;
use tokio::{ sync::{ mpsc:: {Sender, Receiver, channel}, Mutex, RwLock }, time::error::Elapsed };

use bluetooth::{
    device_context::{ DeviceContext, try_create_context },
    fms::{
        uuids::FMC_INDOOR_BIKE_DATA_UUID,
        indoor_bike_data::IndoorBikeData,
        control_point::FMControlPointOpCode,
    },
};
use tauri::{ async_runtime::handle, AppHandle, Manager, State };
use tauri_plugin_log::{ self, LogTarget };
use tokio_util::sync::CancellationToken;

use crate::{bluetooth::{dto::BluetoothDevice, fms::fitness_machine_service::find_fitness_machine_service}, events::{DEVICE_INFO, RIDE_DATA}, ride::{ ride_controller::RideController, ride_data_provider::RideDataProvider }};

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

struct AppState {
    app_handler: Arc<Mutex<AppHandle>>,
}

struct RideDataChannel {
    sender: Sender<RideData>
}

struct DeviceInfoChannel {
    sender: Sender<DeviceInfo>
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
                Arc::new(Mutex::new(rd_channel.sender.clone()))
            );
            handle.manage(provider);
            log::debug!("Added RideDataProvider to app state.");

            let ride_controller = RideController::new(Arc::new(Mutex::new(f.clone())));
            handle.manage(ride_controller);
            log::debug!("Added RideController to app state.");
        },
        None => {
            log::debug!("Did not find a fitness machine service on app start up");
        },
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
    handle: AppHandle, mut ride_data_receiver: Receiver<RideData>, token: CancellationToken
) -> Result<(), Box<dyn Error>> {
    tauri::async_runtime::spawn(async move {
        loop {
            if token.is_cancelled() {
                break;
            }

            if let Some(ride_data) = ride_data_receiver.recv().await {
                handle.emit_all("indoor_bike_data", ride_data).unwrap();
            }
        }
    });
    Ok(())
}

/*
* TODO:
*   - Create device context
*   - Create FMS provider
*   - Start start_list_discovered_services (FMS provider)
*   - Get all devices
*   - Start listening to service broadcasts (on event)
*   - Stop listening to service broadcasts (on event)
*/

fn main() {
    let (ride_data_sender, mut ride_data_receiver) = channel::<RideData>(32);
    let (device_info_sender, mut device_info_receiver) = channel::<DeviceInfo>(32);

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

            // add data to app state
            log::debug!("Initializing app state.");
            handle.manage(AppState {
                app_handler: Arc::new(Mutex::new(handle.clone()))
            });

            handle.manage(RideDataChannel {
                sender: ride_data_sender.clone()
            });

            handle.manage(DeviceInfoChannel {
                sender: device_info_sender.clone()
            });

            // setup services
            tauri::async_runtime::spawn(async move {
                match init_app_state_services(&handle).await {
                    Ok(_) => {
                        log::info!("Initialized app state"); 

                    }
                    Err(_) => {
                        log::error!("Could not initialize app.");
                        panic!("Could not initialize app.")
                    }
                }
            });

            // spawn thread for sending ride_data
            let h1 = app.handle();
            tauri::async_runtime::spawn(async move {
                loop {
                    if let Some(ride_data) = ride_data_receiver.recv().await {
                        h1.emit_all(RIDE_DATA, ride_data).unwrap();
                    }
                }
            });

            // spawn thread for sending device infos
            let h2 = app.handle();
            tauri::async_runtime::spawn(async move {
                loop {
                    if let Some(_) = device_info_receiver.recv().await {
                        log::debug!("Received device info");
                        let mut devices: Vec<BluetoothDevice> = vec![];
                        devices.push(BluetoothDevice::unknown());
                        let _ = h2.emit_all(DEVICE_INFO, &devices);
                        // let devices = get_fms_devices(h2.clone()).await;
                        // if let Ok(d) = devices {
                        //     let _ = h2.emit_all(DEVICE_INFO, &d);
                        // }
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
        ])
        .run(tauri::generate_context!())
        .expect("Error while running tauri application");
}
