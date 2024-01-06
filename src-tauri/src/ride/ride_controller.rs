use std::sync::Arc;

use num_traits::ToBytes;
use tokio::sync::{ Mutex, RwLock };

use crate::bluetooth::{
    context::DeviceContext,
    fms::{
        control_point::{
            convert_to_payload,
            FMControlPointOpCode,
            FMS_STOP_OP_CODE,
            FMS_START_OP_CODE,
            FMS_RESUME_OP_CODE,
            FMS_PAUSE_OP_CODE,
        },
        fitness_machine_service::FitnessMachineService,
    },
};

const LOGGER_TARGET: &str = "RideController";

pub enum RideControllerError {
    Unknown(String),
    InitializationFailure,
    NotInitialized,
    SettingTargetError,
    CommandFailed,
}

#[derive(Debug, Clone)]
pub struct RideController {
    devices: Arc<Mutex<DeviceContext>>,
    is_initialized: Arc<RwLock<bool>>,
}

impl RideController {
    pub fn new(devices: Arc<Mutex<DeviceContext>>) -> RideController {
        RideController { devices, is_initialized: Arc::new(RwLock::new(false)) }
    }

    pub async fn initialize(&self) -> Result<(), RideControllerError> {
        let devices = self.devices.lock().await;
        let fms = devices.fitness_machine_service.lock().await;

        let Some(fitness_machine) = fms.as_ref() else {
            log::error!(target: &LOGGER_TARGET, "Fitness machine service not found");
            return Err(RideControllerError::InitializationFailure);
        };

        fitness_machine.connect().await.unwrap();
        match fitness_machine.request_control().await {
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
        value: T
    ) -> Result<(), RideControllerError> {
        if !self.is_initialized().await {
            log::error!(target: &LOGGER_TARGET, "Controller is not initialized.");
            return Err(RideControllerError::NotInitialized);
        }

        let devices = self.devices.lock().await;
        let fms = devices.fitness_machine_service.lock().await;

        let Some(fitness_machine) = fms.as_ref() else {
            log::error!(target: &LOGGER_TARGET, "Fitness machine service not found");
            return Err(
                RideControllerError::Unknown(String::from("Missing fitness machine service."))
            );
        };

        match fitness_machine.send_command(op_code, value).await {
            Ok(_) => Ok(()),
            Err(_) => {
                log::error!("Could not send command.");
                Err(RideControllerError::CommandFailed)
            }
        }
    }

    pub async fn set_target_incline(&self, target_value: i16) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::TargetIncline, target_value).await
    }

    pub async fn set_target_speed(&self, target_value: u16) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::TargetSpeed, target_value).await
    }

    pub async fn set_target_power(&self, target_value: i16) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::TargetPower, target_value).await
    }

    pub async fn set_target_cadence(&self, target_value: u16) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::TargetCadence, target_value).await
    }

    pub async fn set_target_resistance(&self, target_value: u8) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::TargetResistance, target_value).await
    }

    pub async fn start(&self) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::StartOrResume, FMS_START_OP_CODE).await
    }

    pub async fn resume(&self) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::StartOrResume, FMS_RESUME_OP_CODE).await
    }

    pub async fn stop(&self) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::StopOrPause, FMS_STOP_OP_CODE).await
    }

    pub async fn pause(&self) -> Result<(), RideControllerError> {
        self.send_command(FMControlPointOpCode::StopOrPause, FMS_PAUSE_OP_CODE).await
    }
}
