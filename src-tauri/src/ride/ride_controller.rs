use std::sync::Arc;

use num_traits::ToBytes;
use thiserror::Error;
use tokio::sync::{Mutex, RwLock};

use crate::bluetooth::{
    connectivity::ConnectionError,
    device_context::DeviceContext,
    fms::{
        control_point::{
            convert_to_payload, ControlPointError, FMControlPointOpCode, FMS_PAUSE_OP_CODE,
            FMS_RESUME_OP_CODE, FMS_START_OP_CODE, FMS_STOP_OP_CODE,
        },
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
        is_initialized.clone()
    }

    async fn send_command<T: ToBytes>(
        &self,
        op_code: FMControlPointOpCode,
        value: T,
    ) -> Result<(), RideControllerError> {
        if !self.is_initialized().await {
            log::error!(target: &LOGGER_TARGET, "Controller is not initialized.");
            return Err(RideControllerError::NotInitialized);
        }

        let fms = self.fitness_machine_service.lock().await;

        if let Err(e) = fms.send_command(op_code, value).await {
            log::error!(target: &LOGGER_TARGET, "Could not send command: {e}");
            return Err(e.into());
        }

        Ok(())
    }

    pub async fn set_target_incline(&self, target_value: i16) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::TargetIncline, target_value)
            .await
    }

    pub async fn set_target_speed(&self, target_value: u16) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::TargetSpeed, target_value)
            .await
    }

    pub async fn set_target_power(&self, target_value: u16) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::TargetPower, target_value)
            .await
    }

    pub async fn set_target_cadence(&self, target_value: u16) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::TargetCadence, target_value)
            .await
    }

    pub async fn set_target_resistance(&self, target_value: u8) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::TargetResistance, target_value)
            .await
    }

    pub async fn start(&self) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::StartOrResume, FMS_START_OP_CODE)
            .await
    }

    pub async fn resume(&self) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::StartOrResume, FMS_RESUME_OP_CODE)
            .await
    }

    pub async fn stop(&self) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::StopOrPause, FMS_STOP_OP_CODE)
            .await
    }

    pub async fn pause(&self) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::StopOrPause, FMS_PAUSE_OP_CODE)
            .await
    }
}
