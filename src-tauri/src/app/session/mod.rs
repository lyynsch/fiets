//! Flows that span services, which the commands and the exit hook call, by area.

mod built_in;
mod devices;
mod last_devices;
mod shutdown;
#[cfg(test)]
mod testing;
mod workouts;

pub use built_in::{
    category_of, change_plan_length, change_workout_length, make_built_in, plan_built_in,
    save_built_in, select_built_in, MadeWorkout,
};
pub use devices::{
    connect_heart_rate_monitor, connect_trainer, connected_devices, get_or_create_discovery,
    get_usable_context, replace_heart_rate_monitor, replace_trainer, set_up_bluetooth,
    TrainerSlots,
};
pub use last_devices::{forget_device, reconnect_last_devices, remember_device};
pub use shutdown::shutdown;
pub use workouts::{import_workout, select_planned_workout, select_workout, start_workout};
