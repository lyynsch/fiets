use velo_ftms::fitness_machine_service::find_fms_in_peripheral;

use crate::{
    bluetooth::{
        device_context::{disconnect_best_effort, try_create_context, DeviceContext},
        fms_provider::FmsProvider,
    },
    commands::workout::WorkoutAppState,
    ride::trainer::Trainer,
};

use super::{
    channels::{AppErrorChannel, RideDataChannel},
    error::{AppError, AppResult},
    state::Slot,
};

const LOGGER_TARGET: &str = "Session";

/**
 * Returns the device context, creating it on first use. If creating it fails (e.g. no
 * adapter), the app keeps running and the next call tries again.
 */
pub async fn get_or_create_context(slot: &Slot<DeviceContext>) -> AppResult<DeviceContext> {
    slot.get_or_try_init(try_create_context)
        .await
        .map_err(AppError::BluetoothUnavailable)
}

/**
 * Returns the FMS provider, creating it (and the device context it needs) on first use.
 */
pub async fn get_or_create_provider(
    slot: &Slot<FmsProvider>,
    device_context: &Slot<DeviceContext>,
) -> AppResult<FmsProvider> {
    slot.get_or_try_init(|| async {
        let device_context = get_or_create_context(device_context).await?;
        Ok::<_, AppError>(FmsProvider::new(device_context))
    })
    .await
}

/**
 * Connects to the named device and makes it the app's trainer. The old trainer is shut down
 * first, which also stops the workout, so nothing writes to the trainer while the new one
 * requests control. A device without an FMS, or one whose setup fails, is disconnected again:
 * the trainer slot is the only record of a connection.
 */
pub async fn connect_trainer(
    name: &String,
    device_context: &DeviceContext,
    trainer: &Slot<Trainer>,
    workout_state: &WorkoutAppState,
    ride_data: &RideDataChannel,
    app_errors: &AppErrorChannel,
) -> AppResult<()> {
    // It may be the same peripheral, so shut down before connecting.
    replace_trainer(trainer, workout_state, None).await;

    let peripheral = device_context.try_connect_to_device_by_name(name).await?;
    log::info!(target: &LOGGER_TARGET, "Connected to {name}.");

    let Some(fms) = find_fms_in_peripheral(&peripheral).await else {
        log::debug!(target: &LOGGER_TARGET, "{name} has no fitness machine service");
        disconnect_best_effort(&peripheral).await;
        return Err(AppError::UnsupportedDevice);
    };

    let new_trainer =
        match Trainer::setup(fms, ride_data.sender.clone(), app_errors.trainer_errors()).await {
            Ok(new_trainer) => new_trainer,
            Err(e) => {
                disconnect_best_effort(&peripheral).await;
                return Err(e.into());
            }
        };
    replace_trainer(trainer, workout_state, Some(new_trainer)).await;
    log::debug!(target: &LOGGER_TARGET, "Trainer added to app state.");
    Ok(())
}

/**
 * Sets the new trainer (or none) and shuts the old one down: stops the workout that drives
 * it, its ride data stream, and disconnects unless the new trainer uses the same peripheral.
 */
pub async fn replace_trainer(
    slot: &Slot<Trainer>,
    workout_state: &WorkoutAppState,
    new_trainer: Option<Trainer>,
) {
    stop_running_workout(workout_state).await;

    let new_id = new_trainer
        .as_ref()
        .map(|trainer| trainer.fms.peripheral_id());
    let Some(old_trainer) = slot.replace(new_trainer).await else {
        return;
    };

    let same_peripheral = new_id == Some(old_trainer.fms.peripheral_id());
    old_trainer.shutdown(!same_peripheral).await;
}

/**
 * Stops the running workout, if any. It sets targets on the current trainer, so this has to
 * happen before the trainer is replaced.
 */
pub async fn stop_running_workout(workout_state: &WorkoutAppState) {
    let handle = workout_state.lock().await.take_running();
    if let Some(handle) = handle {
        log::info!(target: &LOGGER_TARGET, "Stopping the running workout.");
        handle.stop().await;
    }
}

/**
 * Ends the session when the app exits: stops the workout, shuts the trainer down (which takes
 * it out of ERG, gives up control and disconnects) and stops discovery.
 */
pub async fn shutdown(
    workout_state: &WorkoutAppState,
    trainer: &Slot<Trainer>,
    fms_provider: &Slot<FmsProvider>,
) {
    replace_trainer(trainer, workout_state, None).await;
    if let Some(fms_provider) = fms_provider.get().await {
        fms_provider.stop_fms_discovery().await;
    }
    log::info!(target: &LOGGER_TARGET, "Session shut down.");
}
