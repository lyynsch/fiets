use serde::Serialize;
use thiserror::Error;

use crate::bluetooth::byte_utility::ByteReader;
use crate::bluetooth::connectivity::ConnectionError;

/**
 * First byte of every control point indication (§4.16.2.22).
 */
pub const RESPONSE_CODE_OP_CODE: u8 = 0x80;

#[derive(Clone, Serialize, Debug, Error, PartialEq)]
pub enum ControlPointError {
    #[error("Trainer control failed: {0}")]
    Unknown(String),
    #[error("Could not connect to the trainer to send a command: {0}")]
    Connection(#[from] ConnectionError),
    #[error("Sending the command to the trainer failed: {0}")]
    WriteFailed(String),
    #[error("Could not enable control point responses: {0}")]
    IndicationsUnavailable(String),
    #[error("The trainer did not answer command {0:?} in time.")]
    Timeout(FMControlPointOpCode),
    #[error("The trainer sent an invalid control point response: {0:02X?}")]
    MalformedResponse(Vec<u8>),
    #[error("The trainer does not support command {0:?}.")]
    OpCodeNotSupported(FMControlPointOpCode),
    #[error("The trainer rejected the value for command {0:?}.")]
    InvalidParameter(FMControlPointOpCode),
    #[error("The trainer could not run command {0:?} in its current state.")]
    OperationFailed(FMControlPointOpCode),
    #[error("The trainer did not permit command {0:?}. Another app may be controlling it.")]
    ControlNotPermitted(FMControlPointOpCode),
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FMControlPointOpCode {
    RequestControl = 0x00,
    Reset = 0x01,
    TargetSpeed = 0x02,
    TargetIncline = 0x03,
    TargetResistance = 0x04,
    TargetPower = 0x05,
    StartOrResume = 0x07,
    StopOrPause = 0x08,
    IndoorBikeSimulation = 0x11,
    SpinDown = 0x13,
    TargetCadence = 0x14,
}

/**
 * A control point procedure with its parameter (§4.16.1, Table 4.15). The parameter types
 * are the ones the spec defines for each op code, so a payload can't have the wrong size.
 * Ops Velo doesn't send yet stay for the spec's sake, covered by `payloads_match_the_spec`.
 */
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ControlPointCommand {
    RequestControl,
    /** Resets targets and the training session, and revokes control */
    #[allow(dead_code)] // sent by the exit hook (T4.1)
    Reset,
    /** 0.01 km/h */
    #[allow(dead_code)]
    SetTargetSpeed(u16),
    /** 0.1 % */
    #[allow(dead_code)]
    SetTargetIncline(i16),
    /** 0.1 */
    SetTargetResistance(u8),
    /** W */
    SetTargetPower(i16),
    #[allow(dead_code)]
    StartOrResume,
    #[allow(dead_code)]
    StopOrPause(StopOrPause),
    /**
     * Indoor bike simulation parameters (§4.16.2.18): wind speed in 0.001 m/s, grade in
     * 0.01 %, rolling resistance coefficient (Crr) in 0.0001, wind resistance coefficient (Cw)
     * in 0.01 kg/m
     */
    SetIndoorBikeSimulation {
        wind_speed: i16,
        grade: i16,
        crr: u8,
        cw: u8,
    },
    #[allow(dead_code)]
    SpinDown(SpinDownControl),
    /** 0.5 rpm */
    #[allow(dead_code)]
    SetTargetCadence(u16),
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StopOrPause {
    Stop = 0x01,
    Pause = 0x02,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(dead_code)] // only built with `ControlPointCommand::SpinDown`, which Velo doesn't send yet
pub enum SpinDownControl {
    Start = 0x01,
    Ignore = 0x02,
}

/**
 * Result Code of a control point response (§4.16.2.22, Table 4.24).
 */
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ResultCode {
    Success,
    OpCodeNotSupported,
    InvalidParameter,
    OperationFailed,
    ControlNotPermitted,
    Reserved(u8),
}

/**
 * Indication `[0x80, request op code, result code, response parameter...]`.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct ControlPointResponse {
    pub request_op_code: u8,
    pub result: ResultCode,
    pub parameter: Vec<u8>,
}

impl ControlPointCommand {
    pub fn op_code(&self) -> FMControlPointOpCode {
        match self {
            ControlPointCommand::RequestControl => FMControlPointOpCode::RequestControl,
            ControlPointCommand::Reset => FMControlPointOpCode::Reset,
            ControlPointCommand::SetTargetSpeed(_) => FMControlPointOpCode::TargetSpeed,
            ControlPointCommand::SetTargetIncline(_) => FMControlPointOpCode::TargetIncline,
            ControlPointCommand::SetTargetResistance(_) => FMControlPointOpCode::TargetResistance,
            ControlPointCommand::SetTargetPower(_) => FMControlPointOpCode::TargetPower,
            ControlPointCommand::StartOrResume => FMControlPointOpCode::StartOrResume,
            ControlPointCommand::StopOrPause(_) => FMControlPointOpCode::StopOrPause,
            ControlPointCommand::SetIndoorBikeSimulation { .. } => {
                FMControlPointOpCode::IndoorBikeSimulation
            }
            ControlPointCommand::SpinDown(_) => FMControlPointOpCode::SpinDown,
            ControlPointCommand::SetTargetCadence(_) => FMControlPointOpCode::TargetCadence,
        }
    }

    /**
     * The bytes to write to the control point: op code, then the little-endian parameter.
     */
    pub fn to_payload(self) -> Vec<u8> {
        let mut payload = vec![self.op_code() as u8];
        match self {
            ControlPointCommand::RequestControl
            | ControlPointCommand::Reset
            | ControlPointCommand::StartOrResume => {}
            ControlPointCommand::SetTargetSpeed(v) | ControlPointCommand::SetTargetCadence(v) => {
                payload.extend_from_slice(&v.to_le_bytes())
            }
            ControlPointCommand::SetTargetIncline(v) | ControlPointCommand::SetTargetPower(v) => {
                payload.extend_from_slice(&v.to_le_bytes())
            }
            ControlPointCommand::SetTargetResistance(v) => payload.push(v),
            ControlPointCommand::StopOrPause(v) => payload.push(v as u8),
            ControlPointCommand::SetIndoorBikeSimulation {
                wind_speed,
                grade,
                crr,
                cw,
            } => {
                payload.extend_from_slice(&wind_speed.to_le_bytes());
                payload.extend_from_slice(&grade.to_le_bytes());
                payload.extend_from_slice(&[crr, cw]);
            }
            ControlPointCommand::SpinDown(v) => payload.push(v as u8),
        }
        payload
    }
}

impl ResultCode {
    pub fn from_u8(value: u8) -> ResultCode {
        match value {
            0x01 => ResultCode::Success,
            0x02 => ResultCode::OpCodeNotSupported,
            0x03 => ResultCode::InvalidParameter,
            0x04 => ResultCode::OperationFailed,
            0x05 => ResultCode::ControlNotPermitted,
            other => ResultCode::Reserved(other),
        }
    }
}

impl ControlPointResponse {
    /**
     * Ok with the response parameter on Success, otherwise the matching error.
     */
    pub fn into_result(self, op_code: FMControlPointOpCode) -> Result<Vec<u8>, ControlPointError> {
        match self.result {
            ResultCode::Success => Ok(self.parameter),
            ResultCode::OpCodeNotSupported => Err(ControlPointError::OpCodeNotSupported(op_code)),
            ResultCode::InvalidParameter => Err(ControlPointError::InvalidParameter(op_code)),
            ResultCode::OperationFailed => Err(ControlPointError::OperationFailed(op_code)),
            ResultCode::ControlNotPermitted => Err(ControlPointError::ControlNotPermitted(op_code)),
            ResultCode::Reserved(code) => Err(ControlPointError::Unknown(format!(
                "unknown result code {code:#04x} for {op_code:?}"
            ))),
        }
    }
}

/**
 * Parses a control point indication.
 */
pub fn parse_response(data: &[u8]) -> Result<ControlPointResponse, ControlPointError> {
    let malformed = || ControlPointError::MalformedResponse(data.to_vec());
    let mut reader = ByteReader::new(data);

    if reader.u8().ok_or_else(malformed)? != RESPONSE_CODE_OP_CODE {
        return Err(malformed());
    }
    let request_op_code = reader.u8().ok_or_else(malformed)?;
    let result = ResultCode::from_u8(reader.u8().ok_or_else(malformed)?);

    Ok(ControlPointResponse {
        request_op_code,
        result,
        parameter: reader.rest().to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn payloads_match_the_spec() {
        let cases: [(ControlPointCommand, &[u8]); 13] = [
            (ControlPointCommand::RequestControl, &[0x00]),
            (ControlPointCommand::Reset, &[0x01]),
            (
                ControlPointCommand::SetTargetSpeed(2550),
                &[0x02, 0xF6, 0x09],
            ),
            (
                ControlPointCommand::SetTargetIncline(-15),
                &[0x03, 0xF1, 0xFF],
            ),
            (ControlPointCommand::SetTargetResistance(40), &[0x04, 0x28]),
            (
                ControlPointCommand::SetTargetPower(250),
                &[0x05, 0xFA, 0x00],
            ),
            (ControlPointCommand::StartOrResume, &[0x07]),
            (
                ControlPointCommand::StopOrPause(StopOrPause::Stop),
                &[0x08, 0x01],
            ),
            (
                ControlPointCommand::StopOrPause(StopOrPause::Pause),
                &[0x08, 0x02],
            ),
            (
                // A flat road: no wind, 0 % grade, Crr 0.004, Cw 0.51 kg/m
                ControlPointCommand::SetIndoorBikeSimulation {
                    wind_speed: 0,
                    grade: 0,
                    crr: 40,
                    cw: 51,
                },
                &[0x11, 0x00, 0x00, 0x00, 0x00, 0x28, 0x33],
            ),
            (
                // 2.5 m/s headwind, -1.5 % grade
                ControlPointCommand::SetIndoorBikeSimulation {
                    wind_speed: 2500,
                    grade: -150,
                    crr: 40,
                    cw: 51,
                },
                &[0x11, 0xC4, 0x09, 0x6A, 0xFF, 0x28, 0x33],
            ),
            (
                ControlPointCommand::SpinDown(SpinDownControl::Start),
                &[0x13, 0x01],
            ),
            (
                ControlPointCommand::SetTargetCadence(180),
                &[0x14, 0xB4, 0x00],
            ),
        ];

        for (command, expected) in cases {
            assert_eq!(command.to_payload(), expected, "{command:?}");
        }
    }

    #[test]
    fn start_or_resume_has_no_parameter() {
        assert_eq!(ControlPointCommand::StartOrResume.to_payload(), vec![0x07]);
    }

    #[test]
    fn parses_success_response() {
        let response = parse_response(&[0x80, 0x05, 0x01]).unwrap();

        assert_eq!(response.request_op_code, 0x05);
        assert_eq!(response.result, ResultCode::Success);
        assert!(response.parameter.is_empty());
    }

    #[test]
    fn parses_response_parameter() {
        // Spin down success: target speed low 20 km/h, high 30 km/h
        let response = parse_response(&[0x80, 0x13, 0x01, 0xD0, 0x07, 0xB8, 0x0B]).unwrap();

        assert_eq!(response.parameter, vec![0xD0, 0x07, 0xB8, 0x0B]);
    }

    #[test]
    fn result_codes_map_to_errors() {
        let op = FMControlPointOpCode::TargetPower;
        let result = |code| parse_response(&[0x80, 0x05, code]).unwrap().into_result(op);

        assert_eq!(result(0x01), Ok(vec![]));
        assert_eq!(result(0x02), Err(ControlPointError::OpCodeNotSupported(op)));
        assert_eq!(result(0x03), Err(ControlPointError::InvalidParameter(op)));
        assert_eq!(result(0x04), Err(ControlPointError::OperationFailed(op)));
        assert_eq!(
            result(0x05),
            Err(ControlPointError::ControlNotPermitted(op))
        );
        assert!(matches!(result(0x09), Err(ControlPointError::Unknown(_))));
    }

    #[test]
    fn rejects_malformed_responses() {
        assert!(parse_response(&[]).is_err());
        assert!(parse_response(&[0x80, 0x05]).is_err());
        assert!(parse_response(&[0x05, 0x05, 0x01]).is_err());
    }

    proptest! {
        #[test]
        fn arbitrary_responses_never_panic(
            data in prop::collection::vec(any::<u8>(), 0..24),
        ) {
            let _ = parse_response(&data);
        }
    }
}
