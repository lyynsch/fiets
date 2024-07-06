pub enum Block {
    SteadyState { duration: u32, power: f32 },
    Ramp { duration: u32, power_low: f32, power_high: f32 },
    Interval { repeat: u8, on_power: f32, on_duration: u32, off_power: f32, off_duration: u32 },
    FreeRide { duration: u32 },
}

pub struct TextEvent {
    time_offset: u32,
    message: String
}
