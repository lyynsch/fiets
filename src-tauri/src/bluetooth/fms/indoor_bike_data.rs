use crate::bluetooth::byte_utility::{
    get_as_i16, get_as_u16, get_as_u32, get_as_u8, is_flag_set_u8,
};
use enum_iterator::{all, Sequence};
use enum_map::{enum_map, Enum, EnumMap};
use serde::Serialize;

use super::units::{Cadence, Power, Resistance, Speed};

#[derive(Debug, Clone, Serialize)]
pub struct IndoorBikeData {
    pub speed: Speed,
    pub power: Power,
    pub cadence: Cadence,
    pub resistance: Resistance,
    pub distance: u32,
}

#[repr(u8)]
#[derive(Debug, Sequence, Enum, PartialEq, PartialOrd, Copy, Clone)]
pub enum IndoorBikeDataFlags {
    InstantaneousSpeed = 0,
    AverageSpeed = 1,
    InstantaneousCadence = 2,
    AverageCadence = 3,
    TotalDistance = 4,
    ResistanceLevel = 5,
    InstantaneousPower = 6,
    AveragePower = 7,
}

/**
 * Data field sizes in bytes.
 * The flags are always 2 bytes.
 */
const FLAGS_SIZE: usize = 2;

/**
 * Returns the size in bytes of the data in the indoor bike data.
 */
fn get_data_field_size_bytes(data_flag: &IndoorBikeDataFlags) -> usize {
    match data_flag {
        IndoorBikeDataFlags::InstantaneousSpeed
        | IndoorBikeDataFlags::InstantaneousPower
        | IndoorBikeDataFlags::AveragePower
        | IndoorBikeDataFlags::AverageSpeed
        | IndoorBikeDataFlags::InstantaneousCadence
        | IndoorBikeDataFlags::AverageCadence => 2,
        IndoorBikeDataFlags::TotalDistance => 3,
        IndoorBikeDataFlags::ResistanceLevel => 1,
    }
}

/**
 * Gets the total offset for the given feature flag within the indoor bike data.
 * The offset of the data is determined by checking if previous data fields are
 * present. If a data field which has a smaller payload index is present, the
 * size (bytes) of the data field is added to the offset.
 * The base offset of the data fields is always at least 2, since the first
 * 2 bytes are the flags.
 */
fn get_data_start_idx(
    available_fields: &EnumMap<IndoorBikeDataFlags, bool>,
    flag: IndoorBikeDataFlags,
) -> usize {
    all::<IndoorBikeDataFlags>()
        .filter(|f| {
            let f2: IndoorBikeDataFlags = f.to_owned();
            f2 < flag && available_fields[f2]
        })
        .map(|f| get_data_field_size_bytes(&f))
        .sum::<usize>()
        + FLAGS_SIZE
}

/**
 * Reads the data from the payload as u8. Considers the offset within the payload
 * depending on the other data fields that may be present.
 * If the data field is not present in the payload None is returned.
 */
fn try_get_data_u8(
    available_fields: &EnumMap<IndoorBikeDataFlags, bool>,
    flag: IndoorBikeDataFlags,
    data: &Vec<u8>,
) -> Option<u8> {
    if available_fields[flag] {
        let idx_start = get_data_start_idx(&available_fields, flag);
        let raw = get_as_u8(data[idx_start]);
        Some(raw)
    } else {
        None
    }
}

/**
 * Reads the data from the payload as u16. Considers the offset within the payload
 * depending on the other data fields that may be present.
 * If the data field is not present in the payload None is returned.
 */
fn try_get_data_u16(
    available_fields: &EnumMap<IndoorBikeDataFlags, bool>,
    flag: IndoorBikeDataFlags,
    data: &Vec<u8>,
) -> Option<u16> {
    if available_fields[flag] {
        let idx_start = get_data_start_idx(&available_fields, flag);
        let raw = get_as_u16(data[idx_start], data[idx_start + 1]);
        Some(raw)
    } else {
        None
    }
}

fn try_get_data_i16(
    available_fields: &EnumMap<IndoorBikeDataFlags, bool>,
    flag: IndoorBikeDataFlags,
    data: &Vec<u8>,
) -> Option<i16> {
    if available_fields[flag] {
        let idx_start = get_data_start_idx(&available_fields, flag);
        let raw = get_as_i16(data[idx_start], data[idx_start + 1]);
        Some(raw)
    } else {
        None
    }
}

/**
 * Reads the data from the payload as u32. Data fields that are actually i24 are converted to a u32 instead.
 * Considers the offset within the payload depending on the other data fields that may be present.
 * If the data field is not present in the payload None is returned.
 */
fn try_get_data_u32(
    available_fields: &EnumMap<IndoorBikeDataFlags, bool>,
    flag: IndoorBikeDataFlags,
    data: &Vec<u8>,
) -> Option<u32> {
    if available_fields[flag] {
        let idx_start = get_data_start_idx(&available_fields, flag);
        let raw = get_as_u32(data[idx_start], data[idx_start + 1], data[idx_start + 2]);
        Some(raw)
    } else {
        None
    }
}

/**
 * Checks the flags in the indoor bike data and returns a map containing
 * which data fields are available in the data.
 */
fn get_available_data_fields(data: &Vec<u8>) -> EnumMap<IndoorBikeDataFlags, bool> {
    enum_map! {
        IndoorBikeDataFlags::InstantaneousSpeed =>  !is_flag_set_u8(&data[0], IndoorBikeDataFlags::InstantaneousSpeed as u8),
        IndoorBikeDataFlags::AverageSpeed => is_flag_set_u8(&data[0], IndoorBikeDataFlags::AverageSpeed as u8),
        IndoorBikeDataFlags::InstantaneousCadence => is_flag_set_u8(&data[0], IndoorBikeDataFlags::InstantaneousCadence as u8),
        IndoorBikeDataFlags::AverageCadence => is_flag_set_u8(&data[0], IndoorBikeDataFlags::AverageCadence as u8),
        IndoorBikeDataFlags::TotalDistance => is_flag_set_u8(&data[0], IndoorBikeDataFlags::TotalDistance as u8),
        IndoorBikeDataFlags::ResistanceLevel => is_flag_set_u8(&data[0], IndoorBikeDataFlags::ResistanceLevel as u8),
        IndoorBikeDataFlags::InstantaneousPower => is_flag_set_u8(&data[0], IndoorBikeDataFlags::InstantaneousPower as u8),
        IndoorBikeDataFlags::AveragePower => is_flag_set_u8(&data[0], IndoorBikeDataFlags::AveragePower as u8),
    }
}

pub fn parse_indoor_bike_data(data: Vec<u8>) -> IndoorBikeData {
    let available_fields = get_available_data_fields(&data);
    IndoorBikeData {
        speed: try_get_data_u16(
            &available_fields,
            IndoorBikeDataFlags::InstantaneousSpeed,
            &data,
        )
        .unwrap_or(0)
            / 100,
        cadence: try_get_data_u16(
            &available_fields,
            IndoorBikeDataFlags::InstantaneousCadence,
            &data,
        )
        .unwrap_or(0)
            / 2,
        distance: try_get_data_u32(&available_fields, IndoorBikeDataFlags::TotalDistance, &data)
            .unwrap_or(0),
        resistance: try_get_data_u8(
            &available_fields,
            IndoorBikeDataFlags::ResistanceLevel,
            &data,
        )
        .unwrap_or(0),
        power: try_get_data_i16(
            &available_fields,
            IndoorBikeDataFlags::InstantaneousPower,
            &data,
        )
        .unwrap_or(0),
    }
}
