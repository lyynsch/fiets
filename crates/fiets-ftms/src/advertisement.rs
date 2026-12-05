use std::collections::HashMap;

use uuid::Uuid;

use crate::byte_utility::{is_flag_set_u16, is_flag_set_u8, ByteReader};

use super::uuids::{FITNESS_MACHINE_SERVICE_UUID, HEART_RATE_SERVICE_UUID};

const AVAILABLE_FLAG_BIT: u8 = 0;
const INDOOR_BIKE_TYPE_BIT: u8 = 5;

/**
 * The Fitness Machine Service Data a trainer advertises (§3.1). It lets a client pick
 * indoor bikes without connecting.
 */
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FmsServiceData {
    pub flags: u8,
    pub machine_types: u16,
}

impl FmsServiceData {
    // §3.1 flag, tested. Discovery doesn't filter on it yet.
    #[allow(dead_code)]
    pub fn is_available(&self) -> bool {
        is_flag_set_u8(&self.flags, AVAILABLE_FLAG_BIT)
    }

    pub fn is_indoor_bike(&self) -> bool {
        is_flag_set_u16(&self.machine_types, INDOOR_BIKE_TYPE_BIT)
    }
}

/**
 * Parses the service data for UUID 0x1826: flags (u8), fitness machine type (u16).
 * Platforms strip the AD type and UUID, so `data` starts at the flags.
 */
pub fn parse_service_data(data: &[u8]) -> Option<FmsServiceData> {
    let mut reader = ByteReader::new(data);
    Some(FmsServiceData {
        flags: reader.u8()?,
        machine_types: reader.u16()?,
    })
}

/**
 * Whether an advertisement looks like an FTMS indoor bike. Uses the service data when it is
 * there. Some platforms don't report service data, so the advertised service UUID is enough
 * then.
 */
pub fn advertises_indoor_bike(service_data: &HashMap<Uuid, Vec<u8>>, services: &[Uuid]) -> bool {
    match service_data.get(&FITNESS_MACHINE_SERVICE_UUID) {
        Some(data) => parse_service_data(data).is_some_and(|d| d.is_indoor_bike()),
        None => services.contains(&FITNESS_MACHINE_SERVICE_UUID),
    }
}

/**
 * Whether an advertisement looks like a heart rate monitor: it lists the Heart Rate Service,
 * which a heart rate sensor should advertise (Heart Rate Profile §3.1.1).
 */
pub fn advertises_heart_rate_service(services: &[Uuid]) -> bool {
    services.contains(&HEART_RATE_SERVICE_UUID)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const INDOOR_BIKE: [u8; 3] = [0x01, 0x20, 0x00];
    const TREADMILL: [u8; 3] = [0x01, 0x01, 0x00];

    #[test]
    fn parses_indoor_bike_service_data() {
        let data = parse_service_data(&INDOOR_BIKE).unwrap();

        assert!(data.is_available());
        assert!(data.is_indoor_bike());
    }

    #[test]
    fn treadmill_is_not_an_indoor_bike() {
        assert!(!parse_service_data(&TREADMILL).unwrap().is_indoor_bike());
    }

    #[test]
    fn short_service_data_is_rejected() {
        assert_eq!(parse_service_data(&[0x01, 0x20]), None);
    }

    #[test]
    fn filters_on_service_data_first() {
        let services = [FITNESS_MACHINE_SERVICE_UUID];
        let with_data =
            |data: &[u8]| HashMap::from([(FITNESS_MACHINE_SERVICE_UUID, data.to_vec())]);

        assert!(advertises_indoor_bike(&with_data(&INDOOR_BIKE), &services));
        assert!(!advertises_indoor_bike(&with_data(&TREADMILL), &services));
    }

    #[test]
    fn falls_back_to_the_service_uuid() {
        assert!(advertises_indoor_bike(
            &HashMap::new(),
            &[FITNESS_MACHINE_SERVICE_UUID]
        ));
        assert!(!advertises_indoor_bike(&HashMap::new(), &[]));
    }

    #[test]
    fn a_heart_rate_monitor_advertises_the_heart_rate_service() {
        assert!(advertises_heart_rate_service(&[HEART_RATE_SERVICE_UUID]));
        assert!(!advertises_heart_rate_service(&[
            FITNESS_MACHINE_SERVICE_UUID
        ]));
        assert!(!advertises_heart_rate_service(&[]));
    }

    proptest! {
        #[test]
        fn service_data_parses_exactly_from_3_bytes(
            data in prop::collection::vec(any::<u8>(), 0..8),
        ) {
            prop_assert_eq!(parse_service_data(&data).is_some(), data.len() >= 3);
        }
    }
}
