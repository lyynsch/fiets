//! Flows that span services, which the commands and the exit hook call, by area.

mod devices;
mod shutdown;
#[cfg(test)]
mod testing;
mod workouts;

pub use devices::{
    connect_heart_rate_monitor, connect_trainer, connected_devices, get_or_create_context,
    get_or_create_discovery, get_usable_context, replace_heart_rate_monitor, replace_trainer,
};
pub use shutdown::shutdown;
pub use workouts::{import_workout, select_workout, start_workout};
