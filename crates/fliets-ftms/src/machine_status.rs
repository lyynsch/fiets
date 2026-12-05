use super::control_point::StopOrPause;

/**
 * Fitness Machine Status notifications (§4.17). Only the op codes Fliets reacts to are decoded.
 */
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FitnessMachineStatus {
    /** The server was reset, which revokes control */
    Reset,
    /** None if the parameter is missing or reserved */
    StoppedOrPausedByUser(Option<StopOrPause>),
    StoppedBySafetyKey,
    StartedOrResumedByUser,
    TargetPowerChanged(i16),
    /** Another client took over, or the server revoked control */
    ControlPermissionLost,
    Other(u8),
}

impl FitnessMachineStatus {
    /**
     * Whether control has to be requested again after this status.
     */
    pub fn revokes_control(&self) -> bool {
        matches!(
            self,
            FitnessMachineStatus::Reset | FitnessMachineStatus::ControlPermissionLost
        )
    }
}

/**
 * Parses a Fitness Machine Status notification. Returns None for an empty one.
 */
pub fn parse_status(data: &[u8]) -> Option<FitnessMachineStatus> {
    let (op_code, parameter) = data.split_first()?;
    let status = match op_code {
        0x01 => FitnessMachineStatus::Reset,
        0x02 => FitnessMachineStatus::StoppedOrPausedByUser(match parameter.first() {
            Some(0x01) => Some(StopOrPause::Stop),
            Some(0x02) => Some(StopOrPause::Pause),
            _ => None,
        }),
        0x03 => FitnessMachineStatus::StoppedBySafetyKey,
        0x04 => FitnessMachineStatus::StartedOrResumedByUser,
        0x08 => match parameter {
            [b0, b1, ..] => {
                FitnessMachineStatus::TargetPowerChanged(i16::from_le_bytes([*b0, *b1]))
            }
            _ => FitnessMachineStatus::Other(*op_code),
        },
        0xFF => FitnessMachineStatus::ControlPermissionLost,
        other => FitnessMachineStatus::Other(*other),
    };
    Some(status)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn control_permission_lost_revokes_control() {
        let status = parse_status(&[0xFF]).unwrap();

        assert_eq!(status, FitnessMachineStatus::ControlPermissionLost);
        assert!(status.revokes_control());
    }

    #[test]
    fn reset_revokes_control() {
        assert!(parse_status(&[0x01]).unwrap().revokes_control());
    }

    #[test]
    fn target_power_changed_has_its_value() {
        let status = parse_status(&[0x08, 0xFA, 0x00]).unwrap();

        assert_eq!(status, FitnessMachineStatus::TargetPowerChanged(250));
        assert!(!status.revokes_control());
    }

    #[test]
    fn stopped_or_paused_by_user_has_its_parameter() {
        let parse = |data: &[u8]| parse_status(data).unwrap();

        assert_eq!(
            parse(&[0x02, 0x01]),
            FitnessMachineStatus::StoppedOrPausedByUser(Some(StopOrPause::Stop))
        );
        assert_eq!(
            parse(&[0x02, 0x02]),
            FitnessMachineStatus::StoppedOrPausedByUser(Some(StopOrPause::Pause))
        );
        assert_eq!(
            parse(&[0x02]),
            FitnessMachineStatus::StoppedOrPausedByUser(None)
        );
        assert_eq!(
            parse(&[0x02, 0x07]),
            FitnessMachineStatus::StoppedOrPausedByUser(None)
        );
    }

    #[test]
    fn empty_status_is_ignored() {
        assert_eq!(parse_status(&[]), None);
    }

    proptest! {
        #[test]
        fn arbitrary_status_never_panics(
            data in prop::collection::vec(any::<u8>(), 0..24),
        ) {
            let _ = parse_status(&data);
        }
    }
}
