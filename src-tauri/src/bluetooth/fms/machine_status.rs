/**
 * Fitness Machine Status notifications (§4.17). Only the op codes Velo reacts to are decoded.
 */
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FitnessMachineStatus {
    /** The server was reset, which revokes control */
    Reset,
    StoppedOrPausedByUser,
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
        0x02 => FitnessMachineStatus::StoppedOrPausedByUser,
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
    fn empty_status_is_ignored() {
        assert_eq!(parse_status(&[]), None);
    }
}
