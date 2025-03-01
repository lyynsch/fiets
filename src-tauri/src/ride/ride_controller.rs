use std::sync::Arc;

use num_traits::ToBytes;
use tokio::sync::{Mutex, RwLock};

use crate::bluetooth::{
    device_context::DeviceContext,
    fms::{
        control_point::{
            convert_to_payload, FMControlPointOpCode, FMS_PAUSE_OP_CODE, FMS_RESUME_OP_CODE,
            FMS_START_OP_CODE, FMS_STOP_OP_CODE,
        },
        fitness_machine_service::FitnessMachineService,
    },
};

const LOGGER_TARGET: &str = "RideController";

#[derive(Debug)]
pub enum RideControllerError {
    Unknown(String),
    InitializationFailure,
    NotInitialized,
    SettingTargetError,
    CommandFailed,
}

#[derive(Debug, Clone)]
pub struct RideController {
    fitness_machine_service: Arc<Mutex<FitnessMachineService>>,
    is_initialized: Arc<RwLock<bool>>,
}

impl RideController {
    pub fn new(devices: Arc<Mutex<FitnessMachineService>>) -> RideController {
        RideController {
            fitness_machine_service: devices,
            is_initialized: Arc::new(RwLock::new(false)),
        }
    }

    pub async fn initialize(&self) -> Result<(), RideControllerError> {
        let fms = self.fitness_machine_service.lock().await;

        fms.connect().await.unwrap();
        match fms.request_control().await {
            Ok(_) => {
                let mut is_initialized = self.is_initialized.write().await;
                *is_initialized = true;
                Ok(())
            }
            Err(_) => {
                log::error!(target: &LOGGER_TARGET, "Requesting control failed");
                Err(RideControllerError::InitializationFailure)
            }
        }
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

        match fms.send_command(op_code, value).await {
            Ok(_) => Ok(()),
            Err(_) => {
                log::error!("Could not send command.");
                Err(RideControllerError::CommandFailed)
            }
        }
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
