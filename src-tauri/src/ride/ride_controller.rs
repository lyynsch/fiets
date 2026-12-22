use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use thiserror::Error;
use tokio::sync::RwLock;
use fiets_ftms::{
    connectivity::ConnectionError,
    control_point::{ControlPointCommand, ControlPointError},
    feature::{FitnessMachineFeatures, SupportedPowerRange, SupportedResistanceRange},
    fitness_machine_service::FitnessMachineService,
    gatt::GattPeripheral,
};
use fiets_workout::target::Target;

use crate::bluetooth::peripheral::BlePeripheral;
use super::target::TrainerControl;

const LOGGER_TARGET: &str = "RideController";

/**
 * A flat road: no wind, 0 % grade, Crr 0.004, Cw 0.51 kg/m.
 */
const FLAT_ROAD: ControlPointCommand = ControlPointCommand::SetIndoorBikeSimulation {
    wind_speed: 0,
    grade: 0,
    crr: 40,
    cw: 51,
};

#[derive(Debug, Error)]
pub enum RideControllerError {
    #[error("The ride controller is not initialized.")]
    NotInitialized,
    #[error("Target power {0} W is out of range.")]
    PowerOutOfRange(u16),
    #[error("The trainer does not support target power (ERG mode).")]
    PowerTargetUnsupported,
    /** The trainer was released instead; reported once per trainer */
    #[error("The trainer can't hold a resistance, so with ERG off you ride freely.")]
    ResistanceUnsupported,
    #[error("The trainer did not respond in time.")]
    Timeout,
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    #[error(transparent)]
    ControlPoint(#[from] ControlPointError),
}

#[derive(Debug)]
pub struct RideController<P: GattPeripheral = BlePeripheral> {
    fitness_machine_service: FitnessMachineService<P>,
    is_initialized: RwLock<bool>,
    limits: RwLock<TargetLimits>,
    // The rider has been told that the trainer can't hold a resistance.
    resistance_refusal_told: AtomicBool,
}

/**
 * What the trainer reported about the targets Fiets sets: power, and resistance levels. A field is None if it couldn't be read (or doesn't apply), and targets are sent
 * unchecked then. The trainer rejects them if they don't fit.
 */
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct TargetLimits {
    features: Option<FitnessMachineFeatures>,
    power_range: Option<SupportedPowerRange>,
    resistance_range: Option<SupportedResistanceRange>,
}

impl RideControllerError {
    /**
     * Whether the trainer can't take the target at all, so retrying it can't help: it doesn't
     * support the op code or target, or rejected the value.
     */
    pub fn is_rejection(&self) -> bool {
        matches!(
            self,
            RideControllerError::PowerOutOfRange(_)
                | RideControllerError::PowerTargetUnsupported
                | RideControllerError::ResistanceUnsupported
                | RideControllerError::ControlPoint(
                    ControlPointError::OpCodeNotSupported(_)
                        | ControlPointError::InvalidParameter(_)
                )
        )
    }
}

impl<P: GattPeripheral> RideController<P> {
    pub fn new(fms: FitnessMachineService<P>) -> RideController<P> {
        RideController {
            fitness_machine_service: fms,
            is_initialized: RwLock::new(false),
            limits: RwLock::new(TargetLimits::default()),
            resistance_refusal_told: AtomicBool::new(false),
        }
    }

    pub async fn initialize(&self) -> Result<(), RideControllerError> {
        let fms = &self.fitness_machine_service;

        fms.connect().await?;
        if let Err(e) = fms.request_control().await {
            log::error!(target: &LOGGER_TARGET, "Requesting control failed: {e}");
            return Err(e.into());
        }

        *self.limits.write().await = read_target_limits(fms).await;

        let mut is_initialized = self.is_initialized.write().await;
        *is_initialized = true;
        Ok(())
    }

    /**
     * Sets the target power, clamped to the trainer's supported power range.
     */
    pub async fn set_target_power(&self, target_value: u16) -> Result<(), RideControllerError> {
        let power = self.limits.read().await.target(target_value)?;
        if i32::from(power) != i32::from(target_value) {
            log::debug!(target: &LOGGER_TARGET, "Target power {target_value} W adjusted to {power} W");
        }
        self.send_command(ControlPointCommand::SetTargetPower(power))
            .await
    }

    /**
     * Holds a resistance, `percent` of the trainer's range. A trainer that has none, or refuses
     * or fails to set the level, is released instead: it would hold the last power through the block. That is
     * `ResistanceUnsupported` the first time, then Ok, so a workout with many sprints tells the
     * rider once.
     */
    async fn set_resistance(&self, percent: u8) -> Result<(), RideControllerError> {
        let level = self.limits.read().await.resistance_level(percent);
        if let Some(level) = level {
            log::debug!(target: &LOGGER_TARGET, "Resistance {percent} % is level {level} (0.1)");
            match self
                .send_command(ControlPointCommand::SetTargetResistance(level))
                .await
            {
                // Failed counts too: retried, the trainer would hold the last power meanwhile.
                Err(
                    e @ RideControllerError::ControlPoint(
                        ControlPointError::OpCodeNotSupported(_)
                        | ControlPointError::InvalidParameter(_)
                        | ControlPointError::OperationFailed(_),
                    ),
                ) => {
                    log::warn!(target: &LOGGER_TARGET, "The trainer refused resistance level {level}: {e}");
                }
                result => return result,
            }
        }
        self.release().await?;
        if self.resistance_refusal_told.swap(true, Ordering::Relaxed) {
            return Ok(());
        }
        Err(RideControllerError::ResistanceUnsupported)
    }

    /**
     * Takes the trainer out of ERG without giving up control (see `release_command`).
     */
    async fn release(&self) -> Result<(), RideControllerError> {
        let command = release_command(&*self.limits.read().await);
        log::debug!(target: &LOGGER_TARGET, "Releasing the target with {command:?}");
        self.send_command(command).await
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
}

/**
 * Sets targets for the target writer.
 */
#[async_trait]
impl<P: GattPeripheral> TrainerControl for RideController<P> {
    async fn apply(&self, target: Target) -> Result<(), RideControllerError> {
        match target {
            Target::Power(watts) => self.set_target_power(watts).await,
            Target::Resistance(percent) => self.set_resistance(percent).await,
            Target::Free => self.release().await,
        }
    }
}

/**
 * The command that takes the trainer out of ERG. FTMS has no op code
 * that clears a target, and Reset would revoke control, so in this order:
 * 1. a flat road in simulation mode, also when the features are unknown, since practically
 *    every FTMS smart trainer supports it;
 * 2. the lowest resistance level of the Supported Resistance Level Range that the parameter
 *    can express (0 if the range is unknown);
 * 3. a power target at the minimum of the supported range (0 W if unknown).
 */
fn release_command(limits: &TargetLimits) -> ControlPointCommand {
    let lowest_resistance = match limits.resistance_range {
        Some(range) => range.lowest_settable(),
        None => Some(0),
    };
    match (limits.features, lowest_resistance) {
        (None, _) => FLAT_ROAD,
        (Some(features), _) if features.supports_simulation() => FLAT_ROAD,
        (Some(features), Some(level)) if features.supports_resistance_target() => {
            ControlPointCommand::SetTargetResistance(level)
        }
        (Some(_), _) => {
            ControlPointCommand::SetTargetPower(limits.power_range.map_or(0, |range| range.min))
        }
    }
}

impl TargetLimits {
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

        match self.power_range {
            Some(range) => Ok(range.clamp(watts)),
            None => i16::try_from(watts).map_err(|_| RideControllerError::PowerOutOfRange(watts)),
        }
    }

    /**
     * The level to send for `percent` of the resistance range. None without the feature or a
     * range that could be read: what a level means can't be told then.
     */
    fn resistance_level(&self, percent: u8) -> Option<u8> {
        self.features
            .filter(FitnessMachineFeatures::supports_resistance_target)?;
        self.resistance_range?.level_at(percent)
    }
}

/**
 * Reads the Feature characteristic, then the Supported Power Range and Supported Resistance
 * Level Range of the targets it supports (each is only there then, §4.14). Failures are
 * logged, and the limit stays unknown.
 */
async fn read_target_limits<P: GattPeripheral>(fms: &FitnessMachineService<P>) -> TargetLimits {
    let features = match fms.read_features().await {
        Ok(features) => Some(features),
        Err(e) => {
            log::warn!(target: &LOGGER_TARGET, "Could not read the trainer's features: {e}");
            None
        }
    };
    let supports =
        |target: fn(&FitnessMachineFeatures) -> bool| features.is_none_or(|f| target(&f));

    let power_range = if supports(FitnessMachineFeatures::supports_power_target) {
        match fms.read_supported_power_range().await {
            Ok(range) => {
                log::info!(target: &LOGGER_TARGET, "Supported power range: {range:?}");
                Some(range)
            }
            Err(e) => {
                log::warn!(target: &LOGGER_TARGET, "Could not read the supported power range: {e}");
                None
            }
        }
    } else {
        log::warn!(target: &LOGGER_TARGET, "The trainer does not support target power");
        None
    };

    // For the workout's resistances, and to release to the lowest one (`release_command`).
    let resistance_range = if features.is_some_and(|f| f.supports_resistance_target()) {
        match fms.read_supported_resistance_range().await {
            Ok(range) => {
                log::info!(target: &LOGGER_TARGET, "Supported resistance range: {range:?}");
                Some(range)
            }
            Err(e) => {
                log::warn!(target: &LOGGER_TARGET, "Could not read the supported resistance range: {e}");
                None
            }
        }
    } else {
        None
    };

    TargetLimits {
        features,
        power_range,
        resistance_range,
    }
}

#[cfg(test)]
mod tests {
    use fiets_ftms::testing::{fitness_machine_service, Call, FakePeripheral};
    use fiets_ftms::uuids::{
        FMC_CONTROL_POINT_UUID, FMC_FEATURES_UUID, FMC_SUPPORTED_POWER_RANGE_UUID,
        FMC_SUPPORTED_RESISTANCE_RANGE_UUID,
    };

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn releases_a_resistance_trainer_to_the_lowest_level_it_reported() {
        let peripheral = FakePeripheral::new().with_control_point_responder();
        // Resistance and power targets, no simulation.
        // The range is -2.5 to 20.0, in steps of 1.0.
        let controller = initialized(&peripheral, 0x0C, &[0xE7, 0xFF, 0xC8, 0, 10, 0]).await;

        controller.apply(Target::Free).await.unwrap();

        assert_eq!(
            peripheral.count(&Call::Write(FMC_CONTROL_POINT_UUID, vec![0x04, 5])),
            1,
            "{:?}",
            peripheral.calls()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn holds_a_resistance_as_a_share_of_the_trainer_s_range() {
        let peripheral = FakePeripheral::new().with_control_point_responder();
        // A Thinkrider's range: 1 to 200.
        let controller = initialized(&peripheral, 0x0C, &[1, 200, 1]).await;

        controller.apply(Target::Resistance(50)).await.unwrap();

        assert_eq!(
            peripheral.count(&Call::Write(FMC_CONTROL_POINT_UUID, vec![0x04, 101])),
            1,
            "{:?}",
            peripheral.calls()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_trainer_without_resistance_is_released_and_the_rider_told_once() {
        let peripheral = FakePeripheral::new().with_control_point_responder();
        // Power targets only: released to the lowest power.
        let controller = initialized(&peripheral, 0x08, &[]).await;

        let first = controller.apply(Target::Resistance(50)).await;
        let second = controller.apply(Target::Resistance(60)).await;

        assert!(
            matches!(first, Err(RideControllerError::ResistanceUnsupported)),
            "{first:?}"
        );
        assert!(second.is_ok(), "{second:?}");
        assert_eq!(
            peripheral.count(&Call::Write(FMC_CONTROL_POINT_UUID, vec![0x05, 0, 0])),
            2,
            "{:?}",
            peripheral.calls()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_trainer_that_fails_to_hold_a_resistance_is_released() {
        let peripheral = FakePeripheral::new().with_control_point_responder();
        // Simulation, power and resistance targets; the last answered with "operation failed".
        let controller = initialized(&peripheral, 0x0C, &[1, 200, 1]).await;
        controller.limits.write().await.features = Some(features(SIMULATION | RESISTANCE | POWER));
        peripheral.answer_control_point_with(0x04, 0x04);

        let result = controller.apply(Target::Resistance(50)).await;

        assert!(
            matches!(result, Err(RideControllerError::ResistanceUnsupported)),
            "{result:?}"
        );
        let released = peripheral
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Write(_, data) if data.first() == Some(&0x11)));
        assert!(released, "{:?}", peripheral.calls());
    }

    #[test]
    fn a_resistance_needs_the_feature_and_a_range() {
        let range = SupportedResistanceRange {
            min: 0,
            max: 200,
            increment: 1,
        };
        let limits = |features, resistance_range| TargetLimits {
            features,
            power_range: None,
            resistance_range,
        };

        let level = |limits: TargetLimits| limits.resistance_level(50);
        assert_eq!(level(limits(Some(features(RESISTANCE)), Some(range))), Some(100));
        assert_eq!(level(limits(Some(features(RESISTANCE)), None)), None);
        assert_eq!(level(limits(Some(features(POWER)), Some(range))), None);
        assert_eq!(level(limits(None, Some(range))), None);
    }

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
        let limits = TargetLimits {
            features: Some(POWER_TARGET),
            power_range: Some(RANGE),
            resistance_range: None,
        };

        assert_eq!(limits.target(0).unwrap(), 25);
        assert_eq!(limits.target(252).unwrap(), 250);
        assert_eq!(limits.target(1500).unwrap(), 1000);
    }

    #[test]
    fn rejects_power_without_the_power_target_feature() {
        let limits = TargetLimits {
            features: Some(NO_POWER_TARGET),
            power_range: Some(RANGE),
            resistance_range: None,
        };

        assert!(matches!(
            limits.target(200),
            Err(RideControllerError::PowerTargetUnsupported)
        ));
    }

    #[test]
    fn sends_power_unchecked_without_limits() {
        let limits = TargetLimits::default();

        assert_eq!(limits.target(3000).unwrap(), 3000);
        assert!(matches!(
            limits.target(u16::MAX),
            Err(RideControllerError::PowerOutOfRange(u16::MAX))
        ));
    }

    #[test]
    fn release_prefers_a_flat_road() {
        let limits = TargetLimits {
            features: Some(features(SIMULATION | RESISTANCE | POWER)),
            power_range: Some(RANGE),
            resistance_range: None,
        };

        assert_eq!(release_command(&limits), FLAT_ROAD);
    }

    #[test]
    fn release_assumes_simulation_when_features_are_unknown() {
        assert_eq!(release_command(&TargetLimits::default()), FLAT_ROAD);
    }

    #[test]
    fn release_falls_back_to_the_lowest_resistance() {
        let limits = TargetLimits {
            features: Some(features(RESISTANCE | POWER)),
            power_range: Some(RANGE),
            resistance_range: None,
        };

        assert_eq!(
            release_command(&limits),
            ControlPointCommand::SetTargetResistance(0)
        );
    }

    #[test]
    fn release_uses_the_lowest_resistance_of_the_supported_range() {
        let limits = |min, max| TargetLimits {
            features: Some(features(RESISTANCE | POWER)),
            power_range: Some(RANGE),
            resistance_range: Some(SupportedResistanceRange {
                min,
                max,
                increment: 10,
            }),
        };

        assert_eq!(
            release_command(&limits(-25, 200)),
            ControlPointCommand::SetTargetResistance(5)
        );
        assert_eq!(
            release_command(&limits(30, 200)),
            ControlPointCommand::SetTargetResistance(30)
        );
        assert_eq!(
            release_command(&limits(300, 400)),
            ControlPointCommand::SetTargetPower(25),
            "no level the parameter can express: the minimum power instead"
        );
    }

    #[test]
    fn release_falls_back_to_the_minimum_power() {
        let with_range = TargetLimits {
            features: Some(features(POWER)),
            power_range: Some(RANGE),
            resistance_range: None,
        };
        let without_range = TargetLimits {
            features: Some(features(0)),
            power_range: None,
            resistance_range: None,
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
                    let command = release_command(&TargetLimits {
                        features,
                        power_range: range,
                        resistance_range: None,
                    });

                    assert_ne!(command, ControlPointCommand::Reset);
                    assert_ne!(command, ControlPointCommand::RequestControl);
                }
            }
        }
    }

    #[test]
    fn unsupported_and_invalid_targets_are_rejections() {
        use fiets_ftms::control_point::FMControlPointOpCode::TargetPower;

        for error in [
            RideControllerError::PowerOutOfRange(40_000),
            RideControllerError::PowerTargetUnsupported,
            RideControllerError::ResistanceUnsupported,
            RideControllerError::ControlPoint(ControlPointError::OpCodeNotSupported(TargetPower)),
            RideControllerError::ControlPoint(ControlPointError::InvalidParameter(TargetPower)),
        ] {
            assert!(error.is_rejection(), "{error:?}");
        }
        for error in [
            RideControllerError::Timeout,
            RideControllerError::ControlPoint(ControlPointError::ControlNotPermitted(TargetPower)),
            RideControllerError::ControlPoint(ControlPointError::OperationFailed(TargetPower)),
            RideControllerError::Connection(ConnectionError::Timeout),
        ] {
            assert!(!error.is_rejection(), "{error:?}");
        }
    }

    #[test]
    fn unknown_features_still_use_the_range() {
        let limits = TargetLimits {
            features: None,
            power_range: Some(RANGE),
            resistance_range: None,
        };

        assert_eq!(limits.target(1500).unwrap(), 1000);
    }

    /** A controller of a trainer with these target setting features, and power from 0 to 1000 W */
    async fn initialized(
        peripheral: &FakePeripheral,
        target_features: u8,
        resistance_range: &[u8],
    ) -> RideController<FakePeripheral> {
        peripheral.set_value(FMC_FEATURES_UUID, &[0, 0, 0, 0, target_features, 0, 0, 0]);
        peripheral.set_value(FMC_SUPPORTED_POWER_RANGE_UUID, &[0, 0, 0xE8, 0x03, 1, 0]);
        peripheral.set_value(FMC_SUPPORTED_RESISTANCE_RANGE_UUID, resistance_range);
        let fms =
            FitnessMachineService::new(peripheral.clone(), fitness_machine_service()).unwrap();
        let controller = RideController::new(fms);
        controller.initialize().await.unwrap();
        controller
    }

    fn features(target_setting_features: u32) -> FitnessMachineFeatures {
        FitnessMachineFeatures {
            machine_features: 0,
            target_setting_features,
        }
    }
}
