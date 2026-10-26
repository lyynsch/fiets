pub mod advertisement;
mod byte_utility;
pub mod connectivity;
pub mod control_point;
pub mod control_point_client;
pub mod feature;
pub mod fitness_machine_service;
pub mod gatt;
mod gatt_link;
pub mod heart_rate;
pub mod heart_rate_service;
pub mod indoor_bike_data;
pub mod link_supervisor;
pub mod machine_status;
pub mod units;
mod utils;
pub mod uuids;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
