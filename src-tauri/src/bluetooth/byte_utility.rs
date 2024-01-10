/**
 * Checks if the bit on the given position is set.
 * Position is assumed to be rtl.
 */
pub fn is_flag_set_u8(val: &u8, pos: u8) -> bool {
    let is_set = (val & (1 << pos % 7)) != 0;
    is_set
}

pub fn get_as_u8(byte1_le: u8) -> u8 {
    u8::from_le_bytes([byte1_le])
}

pub fn get_as_u16(byte1_le: u8, byte2_le: u8) -> u16 {
    u16::from_le_bytes([byte1_le, byte2_le])
}

pub fn get_as_i16(byte1_le: u8, byte2_le: u8) -> i16 {
    i16::from_le_bytes([byte1_le, byte2_le])
}

// source: https://dev.to/wayofthepie/three-bytes-to-an-integer-13g5
pub fn get_as_u32(byte1: u8, byte2: u8, byte3: u8) -> u32 {
    ((byte1 as u32) << 16) + ((byte2 as u32) << 8) + (byte3 as u32)
}

pub fn convert_to_bytes_u16(value: u16) -> [u8; 2] {
    value.to_le_bytes()
}

pub fn convert_to_bytes_i16(value: i16) -> [u8; 2] {
    value.to_le_bytes()
}
