use std::{
    error::Error, 
    path::Path
};

use tauri::{AppHandle, Manager as _};
use tokio::sync::Mutex;

use crate::{ride::ride_controller::RideController, workout::{workout_controller::WorkoutController, workout_parser::WorkoutParser}};

use super::workout_parser::Block;

const LOGGER_TARGET: &str = "WorkoutCommands";

#[derive(Default)]
pub struct WorkoutAppStateInner {
    workout_blocks: Vec<Block>,
    is_running: bool,
}

pub type WorkoutAppState = Mutex<WorkoutAppStateInner>;
type WorkoutControllerState = Mutex<WorkoutController>;

async fn try_parse(file: &Path) -> Result<Vec<Block>, ()> {
    let parser = WorkoutParser::new();
    let workout = parser.parse(file);
    match workout {
        Ok(blocks) => {
            return Ok(blocks);
        },
        Err(e) => {
            log::debug!(target: &LOGGER_TARGET, "Failed to parse workout file {e}");
            return Err(());
        }
    }
}

/** 
 * Parse a selected workout file
 */
#[tauri::command(async)]
pub async fn parse_workout(
    file: &Path,
    handle: AppHandle
) -> Result<Vec<Block>, String> {
    log::debug!("Selected workout file path {}", file.display());

    let current_state = handle.state::<WorkoutAppState>();
    let mut current_state = current_state.lock().await;

    if current_state.is_running {
        return Err(String::from("A workout is currently in progress."));
    }

    let parse_result = try_parse(&file).await;
    match parse_result {
        Ok(blocks) => {
            current_state.workout_blocks = blocks.clone();
            return Ok(blocks);
        },
        Err(_) => {
            return Err(String::from("Failed to parse workout file."));
        }
    }
}

/**
 * Starts a workout with the previously parsed workout file and the given ftp
 */
#[tauri::command(async)]
pub async fn start_workout(base_ftp: u16, handle: AppHandle) -> Result<(), String> {
    let current_state = handle.state::<WorkoutAppState>();
    let mut current_state = current_state.lock().await;
    if current_state.is_running {
        return Err(String::from("A workout is already running."));
    } else if current_state.workout_blocks.len() == 0 {
        return Err(String::from("No workout selected."));
    }

    log::debug!(target: &LOGGER_TARGET, "Starting workout with a starting power of {base_ftp} watts.");

    let x = Box::leak(Box::new(handle.clone()));
    let ride_controller  = x.state::<Mutex<RideController>>().clone();
    let mut workout_controller = WorkoutController::new(ride_controller);
    match workout_controller.start(current_state.workout_blocks.clone()).await {
        Ok(_) => { 
            handle.manage(Mutex::new(workout_controller));
            current_state.is_running = true;
            return Ok(());
        },
        Err(_) => {
            current_state.is_running = false;
            return Err(String::from("Failed to start workout."));
        },
    };
}

/**
 * Stops a workout
 */
#[tauri::command(async)]
pub async fn stop_workout(handle: AppHandle) -> Result<(), String> {
    let current_state = handle.state::<WorkoutAppState>();
    let mut current_state = current_state.lock().await;

    if !current_state.is_running {
        return Err(String::from("No workout is running."));
    } 

    let controller = handle.state::<WorkoutControllerState>();
    let mut controller = controller.lock().await;
    controller.stop().await;

    current_state.is_running = false;
    Ok(())
}

#[tauri::command(async)]
pub async fn pause_workout(handle: AppHandle) -> Result<(), String> {
    let current_state = handle.state::<WorkoutAppState>();
    let current_state = current_state.lock().await;

    if !current_state.is_running {
        return Err(String::from("No workout is running."));
    } 

    let controller = handle.state::<WorkoutControllerState>();
    let mut controller = controller.lock().await;
    controller.pause().await;

    Ok(())
}

#[tauri::command(async)]
pub async fn resume_workout(handle: AppHandle) -> Result<(), String> {
    let current_state = handle.state::<WorkoutAppState>();
    let current_state = current_state.lock().await;

    if !current_state.is_running {
        return Err(String::from("No workout is running."));
    } 
    let controller = handle.state::<WorkoutControllerState>();
    let mut controller = controller.lock().await;
    controller.resume().await;

    Ok(())
}