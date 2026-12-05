use tauri::State;
use fliets_workout::target::Target;

use crate::{
    app::{
        error::{AppError, AppResult},
        state::Slot,
    },
    ride::trainer::Trainer,
};

/**
 * POC: sets the target power and returns at once. The trainer's target writer applies it, and
 * failures arrive as APP_ERROR.
 */
#[tauri::command(async)]
pub async fn set_target_power(power: u16, trainer: State<'_, Slot<Trainer>>) -> AppResult<()> {
    let trainer = trainer.get().await.ok_or(AppError::NoTrainer)?;
    trainer.set_target(Target::Power(power));
    Ok(())
}
