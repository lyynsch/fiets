use std::fmt;

/**
 * What the trainer should do: hold a power (ERG), hold a resistance (the power is up to the
 * rider's legs and gears), or let the rider ride freely (the app's `release_command` in
 * `ride_controller.rs` applies "free").
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /** W */
    Power(u16),
    /** % of the trainer's resistance range, 0 to 100 */
    Resistance(u8),
    Free,
}

/**
 * Where a workout puts its target. Never blocks: the writer task does the BLE work.
 */
pub trait TargetSink: Send + Sync + fmt::Debug {
    fn set(&self, target: Target);
}
