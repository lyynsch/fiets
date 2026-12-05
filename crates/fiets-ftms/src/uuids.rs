use btleplug::api::bleuuid::uuid_from_u32;
use uuid::Uuid;

/**
 * Fitness Machine Service (FMS) UUID
 */
pub const FITNESS_MACHINE_SERVICE_UUID: Uuid = uuid_from_u32(0x1826);

////////////////////////////////////////////////////
// Fitness Machine Characteristics (FMC) of the FMS
////////////////////////////////////////////////////

/**
 * Fitness machine features
 * Indicates which features the FMS supports.
 * Properties: READ
 * Structure (LSO...MSO):
 *  - Fitness Machine Features (LSO...MSO, 4 bytes)
 *  - Target Setting Features (LSO...MSO, 4 bytes)
 */
pub const FMC_FEATURES_UUID: Uuid = uuid_from_u32(0x2acc);

/**
 * Supported Power Range: the min/max target power and its minimum increment.
 * Present if the power target setting feature is supported.
 * Properties: READ
 * Structure (LSO...MSO):
 *  - Minimum Power (s16, W)
 *  - Maximum Power (s16, W)
 *  - Minimum Increment (u16, W)
 */
pub const FMC_SUPPORTED_POWER_RANGE_UUID: Uuid = uuid_from_u32(0x2ad8);

/**
 * Supported Resistance Level Range
 * Present if the resistance target setting feature is supported.
 * Properties: READ
 * Structure (LSO...MSO):
 *  - Minimum Resistance Level (s16, 0.1)
 *  - Maximum Resistance Level (s16, 0.1)
 *  - Minimum Increment (u16, 0.1)
 */
pub const FMC_SUPPORTED_RESISTANCE_RANGE_UUID: Uuid = uuid_from_u32(0x2ad6);

/**
 * Fitness Machine Status: state changes made by the user, the safety key or other clients
 * (e.g. "Control Permission Lost").
 * Properties: NOTIFY
 */
pub const FMC_STATUS_UUID: Uuid = uuid_from_u32(0x2ada);

/**
 * Data of the indoor bike
 * Properties: NOTIFY
 */
pub const FMC_INDOOR_BIKE_DATA_UUID: Uuid = uuid_from_u32(0x2ad2);

/**
 * Control point of the FMS.
 * Used to set target values of features (e.g. target speed or target power). Every write is
 * answered with a Response Code (0x80) indication.
 * Properties: WRITE, INDICATE
 */
pub const FMC_CONTROL_POINT_UUID: Uuid = uuid_from_u32(0x2ad9);

////////////////////////////////////////////////////
// Heart Rate Service (HRS) of a heart rate monitor
////////////////////////////////////////////////////

/**
 * Heart Rate Service (HRS) UUID. Heart rate monitors advertise it.
 */
pub const HEART_RATE_SERVICE_UUID: Uuid = uuid_from_u32(0x180d);

/**
 * Heart Rate Measurement: the heart rate, about once a second.
 * Properties: NOTIFY
 * Structure (LSO...MSO), see `heart_rate.rs`:
 *  - Flags (u8)
 *  - Heart Rate (u8 or u16, bpm)
 *  - Energy Expended (u16, kJ, optional)
 *  - RR-Intervals (u16 each, 1/1024 s, optional)
 */
pub const HRC_MEASUREMENT_UUID: Uuid = uuid_from_u32(0x2a37);

////////////////////////////////////////////////////
// GATT
////////////////////////////////////////////////////

/**
 * Client Characteristic Configuration descriptor (CCCD): whether the server notifies (0x0001)
 * or indicates (0x0002) a characteristic's changes to this client. Subscribing writes it.
 */
pub const CLIENT_CHARACTERISTIC_CONFIGURATION_UUID: Uuid = uuid_from_u32(0x2902);
