use super::workout_parser::Block;


#[derive(Debug, Clone)]
pub struct PowerSetting {
    pub power: u16,
    pub duration: u64
}

#[derive(Debug)]
pub struct BlockInstructions {
    pub total_duration: u64,
    pub power_values: Vec<PowerSetting>
}

fn multiply_to_u16(base_power: u16, power_percentage: f64) -> u16 {
    ((base_power as f64) * power_percentage).floor() as u16
}

/**
 * Converts a block to a set of power instructions.
 * Each instructions defines the duration for a given power level.
 */
pub fn convert_to_power_instruction_set(block: &Block, power_step_width: u16, ftp: u16) -> BlockInstructions {
    let total_duration;
    let mut power_values: Vec<PowerSetting> = vec![];

    match block {
        Block::SteadyState { duration_ms: duration, power } => {
            total_duration = *duration;
            power_values.push(PowerSetting { power: multiply_to_u16(ftp, *power), duration: *duration });
        },
        Block::Ramp { duration_ms: duration, power_low, power_high } =>  {
            let actual_power_low = multiply_to_u16(ftp, *power_low);
            let actual_power_high = multiply_to_u16(ftp, *power_high);

            let power_delta = actual_power_high - actual_power_low;
            let step_count = 1 + ((power_delta / power_step_width) as u64);
            let step_duration = duration / step_count;

            let mut power = actual_power_low;
            total_duration = duration.clone();

            for _ in 0..step_count {
                power_values.push(PowerSetting { power: power.clone(), duration: step_duration.clone() });
                power += power_step_width;
            }
        },
        Block::Interval { repeat, on_power, on_duration_ms: on_duration, off_power, off_duration_ms: off_duration } => {
            total_duration = (on_duration + off_duration) * (*repeat as u64);
            
            let actual_power_on = multiply_to_u16(ftp, *on_power);
            let actual_power_off = multiply_to_u16(ftp, *off_power);

            for _ in 0..*repeat {
                power_values.push(PowerSetting { power: actual_power_on, duration: *on_duration });
                power_values.push(PowerSetting { power: actual_power_off, duration: *off_duration });
            }
        },
        Block::FreeRide { duration_ms: duration } => total_duration = duration.clone(),
    }       

    BlockInstructions {
        total_duration,
        power_values
    } 
}