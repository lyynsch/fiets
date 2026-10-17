use std::sync::Arc;

use thiserror::Error;
use tokio::sync::{Mutex, RwLock};

use crate::bluetooth::{
    connectivity::ConnectionError,
    device_context::DeviceContext,
    fms::{
        control_point::{ControlPointCommand, ControlPointError, StopOrPause},
        feature::{FitnessMachineFeatures, SupportedPowerRange},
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
    #[error("The trainer does not support target power (ERG mode).")]
    PowerTargetUnsupported,
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    #[error(transparent)]
    ControlPoint(#[from] ControlPointError),
}

#[derive(Debug)]
pub struct RideController {
    fitness_machine_service: Mutex<FitnessMachineService>,
    is_initialized: RwLock<bool>,
    power_limits: RwLock<PowerLimits>,
}

/**
 * What the trainer reported about power targets. A field is None if it couldn't be read, and
 * targets are sent unchecked then. The trainer rejects them if they don't fit.
 */
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct PowerLimits {
    features: Option<FitnessMachineFeatures>,
    range: Option<SupportedPowerRange>,
}

impl RideController {
    pub fn new(devices: Mutex<FitnessMachineService>) -> RideController {
        RideController {
            fitness_machine_service: devices,
            is_initialized: RwLock::new(false),
            power_limits: RwLock::new(PowerLimits::default()),
        }
    }

    pub async fn initialize(&self) -> Result<(), RideControllerError> {
        let fms = self.fitness_machine_service.lock().await;

        fms.connect().await?;
        if let Err(e) = fms.request_control().await {
            log::error!(target: &LOGGER_TARGET, "Requesting control failed: {e}");
            return Err(e.into());
        }

        *self.power_limits.write().await = read_power_limits(&fms).await;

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

    /**
     * Sets the target power, clamped to the trainer's supported power range.
     */
    pub async fn set_target_power(&self, target_value: u16) -> Result<(), RideControllerError> {
        let power = self.power_limits.read().await.target(target_value)?;
        if i32::from(power) != i32::from(target_value) {
            log::debug!(target: &LOGGER_TARGET, "Target power {target_value} W adjusted to {power} W");
        }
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

impl PowerLimits {
    /**
     * The power to send for a target of `watts`.
     */
    fn target(&self, watts: u16) -> Result<i16, RideControllerError> {
        if self
            .features
            .is_some_and(|features| !features.supports_power_target())
        {
            return Err(RideControllerError::PowerTargetUnsupported);
        }

        match self.range {
            Some(range) => Ok(range.clamp(watts)),
            None => i16::try_from(watts).map_err(|_| RideControllerError::PowerOutOfRange(watts)),
        }
    }
}

/**
 * Reads the Feature and Supported Power Range characteristics. Failures are logged, and the
 * limit stays unknown.
 */
async fn read_power_limits(fms: &FitnessMachineService) -> PowerLimits {
    let features = match fms.read_features().await {
        Ok(features) => Some(features),
        Err(e) => {
            log::warn!(target: &LOGGER_TARGET, "Could not read the trainer's features: {e}");
            None
        }
    };

    // Only exposed if power targets are supported (§4.14).
    if features.is_some_and(|features| !features.supports_power_target()) {
        log::warn!(target: &LOGGER_TARGET, "The trainer does not support target power");
        return PowerLimits {
            features,
            range: None,
        };
    }

    let range = match fms.read_supported_power_range().await {
        Ok(range) => {
            log::info!(target: &LOGGER_TARGET, "Supported power range: {range:?}");
            Some(range)
        }
        Err(e) => {
            log::warn!(target: &LOGGER_TARGET, "Could not read the supported power range: {e}");
            None
        }
    };

    PowerLimits { features, range }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POWER_TARGET: FitnessMachineFeatures = FitnessMachineFeatures {
        machine_features: 0,
        target_setting_features: 0x08,
    };
    const NO_POWER_TARGET: FitnessMachineFeatures = FitnessMachineFeatures {
        machine_features: 0,
        target_setting_features: 0x04,
    };
    const RANGE: SupportedPowerRange = SupportedPowerRange {
        min: 25,
        max: 1000,
        increment: 5,
    };

    #[test]
    fn clamps_to_the_supported_range() {
        let limits = PowerLimits {
            features: Some(POWER_TARGET),
            range: Some(RANGE),
        };

        assert_eq!(limits.target(0).unwrap(), 25);
        assert_eq!(limits.target(252).unwrap(), 250);
        assert_eq!(limits.target(1500).unwrap(), 1000);
    }

    #[test]
    fn rejects_power_without_the_power_target_feature() {
        let limits = PowerLimits {
            features: Some(NO_POWER_TARGET),
            range: Some(RANGE),
        };

        assert!(matches!(
            limits.target(200),
            Err(RideControllerError::PowerTargetUnsupported)
        ));
    }

    #[test]
    fn sends_power_unchecked_without_limits() {
        let limits = PowerLimits::default();

        assert_eq!(limits.target(3000).unwrap(), 3000);
        assert!(matches!(
            limits.target(u16::MAX),
            Err(RideControllerError::PowerOutOfRange(u16::MAX))
        ));
    }

    #[test]
    fn unknown_features_still_use_the_range() {
        let limits = PowerLimits {
            features: None,
            range: Some(RANGE),
        };

        assert_eq!(limits.target(1500).unwrap(), 1000);
    }
}
