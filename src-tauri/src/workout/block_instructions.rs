use super::workout_parser::Block;

#[derive(Debug, Clone)]
pub struct PowerSetting {
    pub power: u16,
    pub duration: u64,
}

#[derive(Debug)]
pub struct BlockInstructions {
    pub total_duration: u64,
    pub power_values: Vec<PowerSetting>,
}

/**
 * Converts a block to a set of power instructions.
 * Each instructions defines the duration for a given power level.
 */
pub fn convert_to_power_instruction_set(block: &Block, power_step_width: u16) -> BlockInstructions {
    let total_duration;
    let mut power_values: Vec<PowerSetting> = vec![];

    match block {
        Block::SteadyState { duration, power } => {
            total_duration = *duration;
            power_values.push(PowerSetting {
                power: *power,
                duration: *duration,
            });
        }
        Block::Ramp {
            duration,
            power_low,
            power_high,
        } => {
            let power_delta = power_high - power_low;
            let step_count = 1 + ((power_delta / power_step_width) as u64);
            let step_duration = duration / step_count;

            let mut power = power_low.clone();
            total_duration = duration.clone();

            for _ in 0..step_count {
                power_values.push(PowerSetting {
                    power: power.clone(),
                    duration: step_duration.clone(),
                });
                power += power_step_width;
            }
        }
        Block::Interval {
            repeat,
            on_power,
            on_duration,
            off_power,
            off_duration,
        } => {
            total_duration = (on_duration + off_duration) * (*repeat as u64);
            for _ in 0..*repeat {
                power_values.push(PowerSetting {
                    power: on_power.clone(),
                    duration: *on_duration,
                });
                power_values.push(PowerSetting {
                    power: *off_power,
                    duration: *off_duration,
                });
            }
        }
        Block::FreeRide { duration } => total_duration = duration.clone(),
    }

    BlockInstructions {
        total_duration,
        power_values,
    }
}
