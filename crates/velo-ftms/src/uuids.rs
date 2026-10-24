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
