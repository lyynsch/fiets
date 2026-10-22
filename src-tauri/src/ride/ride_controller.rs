use std::sync::Arc;

use async_trait::async_trait;
use btleplug::platform::Peripheral;
use thiserror::Error;
use tokio::sync::RwLock;

use crate::bluetooth::{
    connectivity::ConnectionError,
    device_context::DeviceContext,
    fms::{
        control_point::{ControlPointCommand, ControlPointError, StopOrPause},
        feature::{FitnessMachineFeatures, SupportedPowerRange},
        fitness_machine_service::FitnessMachineService,
        gatt::GattPeripheral,
    },
};

use super::target::{Target, TrainerControl};

const LOGGER_TARGET: &str = "RideController";

/**
 * A flat road (D2 in BACKEND_PLAN.md): no wind, 0 % grade, Crr 0.004, Cw 0.51 kg/m.
 */
const FLAT_ROAD: ControlPointCommand = ControlPointCommand::SetIndoorBikeSimulation {
    wind_speed: 0,
    grade: 0,
    crr: 40,
    cw: 51,
};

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
    #[error("The trainer did not respond in time.")]
    Timeout,
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    #[error(transparent)]
    ControlPoint(#[from] ControlPointError),
}

#[derive(Debug)]
pub struct RideController<P: GattPeripheral = Peripheral> {
    fitness_machine_service: FitnessMachineService<P>,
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

impl<P: GattPeripheral> RideController<P> {
    pub fn new(fms: FitnessMachineService<P>) -> RideController<P> {
        RideController {
            fitness_machine_service: fms,
            is_initialized: RwLock::new(false),
            power_limits: RwLock::new(PowerLimits::default()),
        }
    }

    pub async fn initialize(&self) -> Result<(), RideControllerError> {
        let fms = &self.fitness_machine_service;

        fms.connect().await?;
        if let Err(e) = fms.request_control().await {
            log::error!(target: &LOGGER_TARGET, "Requesting control failed: {e}");
            return Err(e.into());
        }

        *self.power_limits.write().await = read_power_limits(fms).await;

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

        if let Err(e) = self.fitness_machine_service.send_command(&command).await {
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

/**
 * Sets targets for the target writer. `Free` takes the trainer out of ERG without giving up
 * control (see `release_command`).
 */
#[async_trait]
impl<P: GattPeripheral> TrainerControl for RideController<P> {
    async fn apply(&self, target: Target) -> Result<(), RideControllerError> {
        match target {
            Target::Power(watts) => self.set_target_power(watts).await,
            Target::Free => {
                let command = release_command(&*self.power_limits.read().await);
                log::debug!(target: &LOGGER_TARGET, "Releasing the power target with {command:?}");
                self.send_command(command).await
            }
        }
    }
}

/**
 * The command that takes the trainer out of ERG (D2 in BACKEND_PLAN.md). FTMS has no op code
 * that clears a target, and Reset would revoke control, so in this order:
 * 1. a flat road in simulation mode, also when the features are unknown, since practically
 *    every FTMS smart trainer supports it;
 * 2. the lowest resistance level the parameter can express;
 * 3. a power target at the minimum of the supported range (0 W if unknown).
 */
fn release_command(limits: &PowerLimits) -> ControlPointCommand {
    match limits.features {
        None => FLAT_ROAD,
        Some(features) if features.supports_simulation() => FLAT_ROAD,
        Some(features) if features.supports_resistance_target() => {
            ControlPointCommand::SetTargetResistance(0)
        }
        Some(_) => ControlPointCommand::SetTargetPower(limits.range.map_or(0, |range| range.min)),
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
async fn read_power_limits<P: GattPeripheral>(fms: &FitnessMachineService<P>) -> PowerLimits {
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
    const RESISTANCE: u32 = 1 << 2;
    const POWER: u32 = 1 << 3;
    const SIMULATION: u32 = 1 << 13;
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
    fn release_prefers_a_flat_road() {
        let limits = PowerLimits {
            features: Some(features(SIMULATION | RESISTANCE | POWER)),
            range: Some(RANGE),
        };

        assert_eq!(release_command(&limits), FLAT_ROAD);
    }

    #[test]
    fn release_assumes_simulation_when_features_are_unknown() {
        assert_eq!(release_command(&PowerLimits::default()), FLAT_ROAD);
    }

    #[test]
    fn release_falls_back_to_the_lowest_resistance() {
        let limits = PowerLimits {
            features: Some(features(RESISTANCE | POWER)),
            range: Some(RANGE),
        };

        assert_eq!(
            release_command(&limits),
            ControlPointCommand::SetTargetResistance(0)
        );
    }

    #[test]
    fn release_falls_back_to_the_minimum_power() {
        let with_range = PowerLimits {
            features: Some(features(POWER)),
            range: Some(RANGE),
        };
        let without_range = PowerLimits {
            features: Some(features(0)),
            range: None,
        };

        assert_eq!(
            release_command(&with_range),
            ControlPointCommand::SetTargetPower(25)
        );
        assert_eq!(
            release_command(&without_range),
            ControlPointCommand::SetTargetPower(0)
        );
    }

    #[test]
    fn release_never_resets() {
        for bits in 0..8 {
            let target_setting_features = [RESISTANCE, POWER, SIMULATION]
                .iter()
                .enumerate()
                .filter(|(i, _)| bits & (1 << i) != 0)
                .fold(0, |acc, (_, bit)| acc | bit);
            for features in [None, Some(features(target_setting_features))] {
                for range in [None, Some(RANGE)] {
                    let command = release_command(&PowerLimits { features, range });

                    assert_ne!(command, ControlPointCommand::Reset);
                    assert_ne!(command, ControlPointCommand::RequestControl);
                }
            }
        }
    }

    #[test]
    fn unknown_features_still_use_the_range() {
        let limits = PowerLimits {
            features: None,
            range: Some(RANGE),
        };

        assert_eq!(limits.target(1500).unwrap(), 1000);
    }

    fn features(target_setting_features: u32) -> FitnessMachineFeatures {
        FitnessMachineFeatures {
            machine_features: 0,
            target_setting_features,
        }
    }
}
