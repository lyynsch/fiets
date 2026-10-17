use std::{mem, ops::IndexMut};

use enum_iterator::Sequence;
use enum_map::Enum;
use num_traits::ToBytes;
use serde::Serialize;
use serde_json::value::Index;
use thiserror::Error;

use super::fitness_machine_service::FitnessMachineService;

#[derive(Clone, Serialize, Debug, Error)]
pub enum ControlPointError {
    #[error("Trainer control failed: {0}")]
    Unknown(String),
    #[error("The trainer did not grant control.")]
    NoControl,
    #[error("Could not connect to the trainer to send a command.")]
    ConnectionError,
    #[error("Sending the command to the trainer failed.")]
    WriteFailed,
}

#[derive(Debug, Sequence, Enum)]
pub enum FMControlPointOpCode {
    RequestControl = 0x00,
    Reset = 0x01,
    TargetSpeed = 0x02,      // u16, 0.01 km/h
    TargetIncline = 0x03,    // i16, 0.1 %
    TargetResistance = 0x04, // u8, 0.1
    TargetPower = 0x05,      // i16, 1 Watt
    StartOrResume = 0x07,
    StopOrPause = 0x08,
    SpinDown = 0x13,
    TargetCadence = 0x14, // u16, 1/minute (res: 0.5)
}

pub const FMCONTROL_POINT_SUCCESS: u8 = 0x80;

/*
 * If successful, FM control point indicated with Response Code Op Code,
 *  Request Op Code, and Result Code set to "Success"
 */
#[repr(u8)]
pub enum FMControlPointResult {
    RFU = 0x00,
    Success = 0x01,
    OpCodeNotSupported = 0x02,
    InvalidParameter = 0x03,
    OperationFailed = 0x04,
    ControlNotPermitted = 0x05,
}

pub const FMS_STOP_OP_CODE: u8 = 0x01;
pub const FMS_PAUSE_OP_CODE: u8 = 0x02;

pub const FMS_START_OP_CODE: u8 = 0x01;
pub const FMS_RESUME_OP_CODE: u8 = 0x02;

fn as_payload<T: ToBytes>(op_code: u8, value: T) -> Vec<u8> {
    let mut bytes = ToBytes::to_le_bytes(&value);
    let mut payload = Vec::from(bytes.as_mut());
    payload.insert(0, op_code);
    payload
}

pub fn convert_to_payload<T: ToBytes>(op_code: &FMControlPointOpCode, value: T) -> Vec<u8> {
    match op_code {
        FMControlPointOpCode::RequestControl => vec![FMControlPointOpCode::RequestControl as u8],
        FMControlPointOpCode::Reset => vec![FMControlPointOpCode::Reset as u8],
        FMControlPointOpCode::SpinDown => vec![FMControlPointOpCode::SpinDown as u8],
        FMControlPointOpCode::TargetSpeed => {
            as_payload(FMControlPointOpCode::TargetSpeed as u8, value)
        }
        FMControlPointOpCode::TargetIncline => {
            as_payload(FMControlPointOpCode::TargetIncline as u8, value)
        }
        FMControlPointOpCode::TargetResistance => {
            as_payload(FMControlPointOpCode::TargetResistance as u8, value)
        }
        FMControlPointOpCode::TargetPower => {
            as_payload(FMControlPointOpCode::TargetPower as u8, value)
        }
        FMControlPointOpCode::StartOrResume => {
            as_payload(FMControlPointOpCode::StartOrResume as u8, value)
        }
        FMControlPointOpCode::StopOrPause => {
            as_payload(FMControlPointOpCode::StopOrPause as u8, value)
        }
        FMControlPointOpCode::TargetCadence => {
            as_payload(FMControlPointOpCode::TargetCadence as u8, value)
        }
    }
}
