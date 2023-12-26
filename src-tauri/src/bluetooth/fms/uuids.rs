use uuid::Uuid;
use btleplug::api::bleuuid::uuid_from_u32;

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
pub const FMC_FEATURES_UUID: Uuid = uuid_from_u32(0x2ACC);


/**
 * Status of the FMS
 * Properties: NOTIFY
 */
pub const FMC_STATUS_UUID: Uuid = uuid_from_u32(0x2AD2);

/**
 * Data of the indoor bike
 * Properties: NOTIFY
 */
pub const FMC_INDOOR_BIKE_DATA_UUID: Uuid = uuid_from_u32(0x2AD2);

/**
 * Control point of the FMS.
 * Used to set target values of features (e.g. target speed or target power)
 * Properties: WRITE, NOTIFY
 */
pub const FMC_CONTROL_POINT_UUID: Uuid = uuid_from_u32(0x2AD9);

