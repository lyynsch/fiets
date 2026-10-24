use tauri::State;

use crate::{
    app::{
        error::{AppError, AppResult},
        state::Slot,
    },
    ride::{
        target::{Target, TargetSink as _},
        trainer::Trainer,
    },
};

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
