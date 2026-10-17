use std::sync::Arc;

use thiserror::Error;
use tokio::sync::{Mutex, RwLock};

use crate::bluetooth::{
    connectivity::ConnectionError,
    device_context::DeviceContext,
    fms::{
        control_point::{ControlPointCommand, ControlPointError, StopOrPause},
        fitness_machine_service::FitnessMachineService,
    },
};

const LOGGER_TARGET: &str = "RideController";

#[derive(Debug, Error)]
pub enum RideControllerError {
    #[error("Ride controller error: {0}")]
    Unknown(String),
    #[error("The ride controller is not initialized.")]
    NotInitialized,
    #[error("Could not set the target value.")]
    SettingTargetError,
    #[error("Target power {0} W is out of range.")]
    PowerOutOfRange(u16),
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    #[error(transparent)]
    ControlPoint(#[from] ControlPointError),
}

#[derive(Debug)]
pub struct RideController {
    fitness_machine_service: Mutex<FitnessMachineService>,
    is_initialized: RwLock<bool>,
}

impl RideController {
    pub fn new(devices: Mutex<FitnessMachineService>) -> RideController {
        RideController {
            fitness_machine_service: devices,
            is_initialized: RwLock::new(false),
        }
    }

    pub async fn initialize(&self) -> Result<(), RideControllerError> {
        let fms = self.fitness_machine_service.lock().await;

        fms.connect().await?;
        if let Err(e) = fms.request_control().await {
            log::error!(target: &LOGGER_TARGET, "Requesting control failed: {e}");
            return Err(e.into());
        }

        let mut is_initialized = self.is_initialized.write().await;
        *is_initialized = true;
        Ok(())
    }

    async fn is_initialized(&self) -> bool {
        let is_initialized = self.is_initialized.read().await;
        *is_initialized
    }

    async fn send_command(&self, command: ControlPointCommand) -> Result<(), RideControllerError> {
        if !self.is_initialized().await {
            log::error!(target: &LOGGER_TARGET, "Controller is not initialized.");
            return Err(RideControllerError::NotInitialized);
        }

        let fms = self.fitness_machine_service.lock().await;

        if let Err(e) = fms.send_command(&command).await {
            log::error!(target: &LOGGER_TARGET, "Could not send command: {e}");
            return Err(e.into());
        }

        Ok(())
    }

    pub async fn set_target_incline(&self, target_value: i16) -> Result<(), RideControllerError> {
        self.send_command(ControlPointCommand::SetTargetIncline(target_value))
            .await
    }

    pub async fn set_target_speed(&self, target_value: u16) -> Result<(), RideControllerError> {
        self.send_command(ControlPointCommand::SetTargetSpeed(target_value))
            .await
    }

    pub async fn set_target_power(&self, target_value: u16) -> Result<(), RideControllerError> {
        let power = i16::try_from(target_value)
            .map_err(|_| RideControllerError::PowerOutOfRange(target_value))?;
        self.send_command(ControlPointCommand::SetTargetPower(power))
            .await
    }

    pub async fn set_target_cadence(&self, target_value: u16) -> Result<(), RideControllerError> {
        self.send_command(ControlPointCommand::SetTargetCadence(target_value))
            .await
    }

    pub async fn set_target_resistance(&self, target_value: u8) -> Result<(), RideControllerError> {
        self.send_command(ControlPointCommand::SetTargetResistance(target_value))
            .await
    }

    pub async fn start(&self) -> Result<(), RideControllerError> {
        self.send_command(ControlPointCommand::StartOrResume).await
    }

    pub async fn resume(&self) -> Result<(), RideControllerError> {
        self.send_command(ControlPointCommand::StartOrResume).await
    }

    pub async fn stop(&self) -> Result<(), RideControllerError> {
        self.send_command(ControlPointCommand::StopOrPause(StopOrPause::Stop))
            .await
    }

    pub async fn pause(&self) -> Result<(), RideControllerError> {
        self.send_command(ControlPointCommand::StopOrPause(StopOrPause::Pause))
            .await
    }
}
