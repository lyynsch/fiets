use tauri::State;

use crate::{
    app::{
        channels::{AppErrorChannel, RideDataChannel},
        error::{AppError, AppResult},
        session::{set_up_trainer, ConnectedFmsDevice},
        state::Slot,
    },
    bluetooth::fms::fitness_machine_service::find_fms_in_peripheral,
    ride::{
        target::{Target, TargetSink as _},
        trainer::Trainer,
    },
};

use super::workout::WorkoutAppState;

const LOGGER_TARGET: &str = "TrainerCommands";

/**
 * Set up the trainer services for the device connected with `connect_to_device`
 */
#[tauri::command(async)]
pub async fn create_fms_for_connected_device(
    ride_data: State<'_, RideDataChannel>,
    app_errors: State<'_, AppErrorChannel>,
    connected_device: State<'_, Slot<ConnectedFmsDevice>>,
    trainer: State<'_, Slot<Trainer>>,
    workout_state: State<'_, WorkoutAppState>,
) -> AppResult<()> {
    let Some(connected_device) = connected_device.get().await else {
        log::warn!(target: &LOGGER_TARGET, "Not connected to a device with a fitness machine service");
        return Err(AppError::NotConnected);
    };

    let Some(fms) = find_fms_in_peripheral(&connected_device.peripheral).await else {
        log::debug!(target: &LOGGER_TARGET, "The connected device has no fitness machine service");
        return Err(AppError::UnsupportedDevice);
    };

    set_up_trainer(fms, &trainer, &workout_state, &ride_data, &app_errors).await
}

/**
 * POC commands to check if connecting to devices
 * sending commands and receiving notifications works
 */
#[tauri::command(async)]
pub async fn start_emit_ibd(trainer: State<'_, Slot<Trainer>>) -> AppResult<()> {
    let trainer = trainer.get().await.ok_or(AppError::NoTrainer)?;
    trainer.ride_data_provider.start_stream().await?;
    Ok(())
}

#[tauri::command(async)]
pub async fn stop_emit_ibd(trainer: State<'_, Slot<Trainer>>) -> AppResult<()> {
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
pub async fn set_target_power(power: u16, trainer: State<'_, Slot<Trainer>>) -> AppResult<()> {
    let trainer = trainer.get().await.ok_or(AppError::NoTrainer)?;
    trainer.targets.set(Target::Power(power));
    Ok(())
}
