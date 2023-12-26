use enum_iterator::Sequence;
use enum_map::Enum;

#[derive(Debug, Sequence, Enum)]
pub enum FMControlPointOpCode {
    RequestControl = 0x00,
    Reset = 0x01,
    TargetSpeed = 0x02, // u16, 0.01 km/h
    TargetIncline = 0x03, // i16, 0.1 %
    TargetResistance = 0x04, // u8, 0.1
    TargetPower = 0x05, // i16, 1 Watt
    StartOrResume = 0x07, 
    StopOrPause = 0x08,
    SpinDown = 0x13,
    TargetCadence = 0x14,
    Success = 0x80
}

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
    ControlNotPermitted = 0x05
}

pub const FMS_STOP_OP_CODE: u8 = 0x01;
pub const FMS_PAUSE_OP_CODE: u8 = 0x02;

pub const FMS_START_OP_CODE: u8 = 0x01;
pub const FMS_RESUME_OP_CODE: u8 = 0x02;
