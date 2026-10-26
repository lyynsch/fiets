use tauri::State;
use velo_workout::target::Target;

use crate::{
    app::{
        error::{AppError, AppResult},
        state::Slot,
    },
    ride::trainer::Trainer,
};

/**
 * POC commands to check if connecting to devices
 * sending commands and receiving notifications works
 */
#[tauri::command(async)]
pub async fn start_emit_ibd(trainer: State<'_, Slot<Trainer>>) -> AppResult<()> {
    let trainer = trainer.get().await.ok_or(AppError::NoTrainer)?;
    trainer.start_ride_data().await?;
    Ok(())
}

#[tauri::command(async)]
pub async fn stop_emit_ibd(trainer: State<'_, Slot<Trainer>>) -> AppResult<()> {
    if let Some(trainer) = trainer.get().await {
        trainer.stop_ride_data().await;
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
    trainer.set_target(Target::Power(power));
    Ok(())
}
