use crate::bluetooth::byte_utility::{
    get_as_i16, get_as_u16, get_as_u32, get_as_u8, is_flag_set_u8,
};
use enum_iterator::{all, Sequence};
use enum_map::{enum_map, Enum, EnumMap};
use serde::Serialize;
use thiserror::Error;

use super::units::{Cadence, Power, Resistance, Speed};

#[derive(Debug, Clone, Serialize)]
pub struct IndoorBikeData {
    pub speed: Speed,
    pub power: Power,
    pub cadence: Cadence,
    pub resistance: Resistance,
    pub distance: u32,
}

#[derive(Debug, Error)]
pub enum IndoorBikeDataError {
    #[error("Indoor bike data is {actual} bytes long, but its flags need {expected}.")]
    TooShort { expected: usize, actual: usize },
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
 * Reads `N` bytes starting at `idx_start`. Fails if the payload is shorter than its flags claim.
 */
fn read_bytes<const N: usize>(data: &[u8], idx_start: usize) -> Result<[u8; N], IndoorBikeDataError> {
    data.get(idx_start..idx_start + N)
        .and_then(|bytes| <[u8; N]>::try_from(bytes).ok())
        .ok_or(IndoorBikeDataError::TooShort {
            expected: idx_start + N,
            actual: data.len(),
        })
}

/**
 * Reads the data from the payload as u8. Considers the offset within the payload
 * depending on the other data fields that may be present.
 * If the data field is not present in the payload None is returned.
 */
fn try_get_data_u8(
    available_fields: &EnumMap<IndoorBikeDataFlags, bool>,
    flag: IndoorBikeDataFlags,
    data: &[u8],
) -> Result<Option<u8>, IndoorBikeDataError> {
    if !available_fields[flag] {
        return Ok(None);
    }

    let [b0] = read_bytes::<1>(data, get_data_start_idx(available_fields, flag))?;
    Ok(Some(get_as_u8(b0)))
}

/**
 * Reads the data from the payload as u16. Considers the offset within the payload
 * depending on the other data fields that may be present.
 * If the data field is not present in the payload None is returned.
 */
fn try_get_data_u16(
    available_fields: &EnumMap<IndoorBikeDataFlags, bool>,
    flag: IndoorBikeDataFlags,
    data: &[u8],
) -> Result<Option<u16>, IndoorBikeDataError> {
    if !available_fields[flag] {
        return Ok(None);
    }

    let [b0, b1] = read_bytes::<2>(data, get_data_start_idx(available_fields, flag))?;
    Ok(Some(get_as_u16(b0, b1)))
}

fn try_get_data_i16(
    available_fields: &EnumMap<IndoorBikeDataFlags, bool>,
    flag: IndoorBikeDataFlags,
    data: &[u8],
) -> Result<Option<i16>, IndoorBikeDataError> {
    if !available_fields[flag] {
        return Ok(None);
    }

    let [b0, b1] = read_bytes::<2>(data, get_data_start_idx(available_fields, flag))?;
    Ok(Some(get_as_i16(b0, b1)))
}

/**
 * Reads the data from the payload as u32. Data fields that are actually i24 are converted to a u32 instead.
 * Considers the offset within the payload depending on the other data fields that may be present.
 * If the data field is not present in the payload None is returned.
 */
fn try_get_data_u32(
    available_fields: &EnumMap<IndoorBikeDataFlags, bool>,
    flag: IndoorBikeDataFlags,
    data: &[u8],
) -> Result<Option<u32>, IndoorBikeDataError> {
    if !available_fields[flag] {
        return Ok(None);
    }

    let [b0, b1, b2] = read_bytes::<3>(data, get_data_start_idx(available_fields, flag))?;
    Ok(Some(get_as_u32(b0, b1, b2)))
}

/**
 * Checks the flags in the indoor bike data and returns a map containing
 * which data fields are available in the data.
 */
fn get_available_data_fields(flags: u8) -> EnumMap<IndoorBikeDataFlags, bool> {
    enum_map! {
        IndoorBikeDataFlags::InstantaneousSpeed =>  !is_flag_set_u8(&flags, IndoorBikeDataFlags::InstantaneousSpeed as u8),
        IndoorBikeDataFlags::AverageSpeed => is_flag_set_u8(&flags, IndoorBikeDataFlags::AverageSpeed as u8),
        IndoorBikeDataFlags::InstantaneousCadence => is_flag_set_u8(&flags, IndoorBikeDataFlags::InstantaneousCadence as u8),
        IndoorBikeDataFlags::AverageCadence => is_flag_set_u8(&flags, IndoorBikeDataFlags::AverageCadence as u8),
        IndoorBikeDataFlags::TotalDistance => is_flag_set_u8(&flags, IndoorBikeDataFlags::TotalDistance as u8),
        IndoorBikeDataFlags::ResistanceLevel => is_flag_set_u8(&flags, IndoorBikeDataFlags::ResistanceLevel as u8),
        IndoorBikeDataFlags::InstantaneousPower => is_flag_set_u8(&flags, IndoorBikeDataFlags::InstantaneousPower as u8),
        IndoorBikeDataFlags::AveragePower => is_flag_set_u8(&flags, IndoorBikeDataFlags::AveragePower as u8),
    }
}

pub fn parse_indoor_bike_data(data: &[u8]) -> Result<IndoorBikeData, IndoorBikeDataError> {
    let [flags, _] = read_bytes::<FLAGS_SIZE>(data, 0)?;
    let available_fields = get_available_data_fields(flags);
    Ok(IndoorBikeData {
        speed: try_get_data_u16(
            &available_fields,
            IndoorBikeDataFlags::InstantaneousSpeed,
            data,
        )?
        .unwrap_or(0)
            / 100,
        cadence: try_get_data_u16(
            &available_fields,
            IndoorBikeDataFlags::InstantaneousCadence,
            data,
        )?
        .unwrap_or(0)
            / 2,
        distance: try_get_data_u32(&available_fields, IndoorBikeDataFlags::TotalDistance, data)?
            .unwrap_or(0),
        resistance: try_get_data_u8(
            &available_fields,
            IndoorBikeDataFlags::ResistanceLevel,
            data,
        )?
        .unwrap_or(0),
        power: try_get_data_i16(
            &available_fields,
            IndoorBikeDataFlags::InstantaneousPower,
            data,
        )?
        .unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Flags 0x44: Instantaneous Speed (bit 0 = 0), Instantaneous Cadence, Instantaneous Power
    const SPEED_CADENCE_POWER: [u8; 8] = [
        0x44, 0x00, // flags
        0x10, 0x27, // speed 10000 * 0.01 km/h
        0xB4, 0x00, // cadence 180 * 0.5 rpm
        0xC8, 0x00, // power 200 W
    ];

    #[test]
    fn parses_speed_cadence_and_power() {
        let data = parse_indoor_bike_data(&SPEED_CADENCE_POWER).unwrap();

        assert_eq!(data.speed, 100);
        assert_eq!(data.cadence, 90);
        assert_eq!(data.power, 200);
    }

    #[test]
    fn truncated_field_is_an_error() {
        let result = parse_indoor_bike_data(&SPEED_CADENCE_POWER[..7]);

        assert!(matches!(
            result,
            Err(IndoorBikeDataError::TooShort { expected: 8, actual: 7 })
        ));
    }

    #[test]
    fn missing_flags_is_an_error() {
        assert!(parse_indoor_bike_data(&[]).is_err());
        assert!(parse_indoor_bike_data(&[0x44]).is_err());
    }
}
