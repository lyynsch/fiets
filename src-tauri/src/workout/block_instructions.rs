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

            // A ramp can go down too (a cooldown ramps from PowerLow down to PowerHigh).
            let is_rising = actual_power_high >= actual_power_low;
            let power_step_width = power_step_width.max(1);
            let power_delta = actual_power_high.abs_diff(actual_power_low);
            let step_count = 1 + u64::from(power_delta / power_step_width);
            let step_duration = duration / step_count;

            let mut power = actual_power_low;
            total_duration = duration.clone();

            for _ in 0..step_count {
                power_values.push(PowerSetting { power: power.clone(), duration: step_duration.clone() });
                power = if is_rising {
                    power.saturating_add(power_step_width)
                } else {
                    power.saturating_sub(power_step_width)
                };
            }
        },
        Block::Interval { repeat, on_power, on_duration_ms: on_duration, off_power, off_duration_ms: off_duration } => {
            total_duration = on_duration.saturating_add(*off_duration).saturating_mul(*repeat as u64);
            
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rising_ramp_steps_up() {
        let block = Block::Ramp { duration_ms: 300_000, power_low: 0.25, power_high: 0.75 };

        let BlockInstructions { power_values, .. } = convert_to_power_instruction_set(&block, 5, 180);

        assert_eq!(powers(&power_values).first(), Some(&45));
        assert_eq!(powers(&power_values).last(), Some(&135));
        assert_eq!(power_values.len(), 19);
    }

    #[test]
    fn falling_ramp_steps_down() {
        let block = Block::Ramp { duration_ms: 300_000, power_low: 0.75, power_high: 0.25 };

        let BlockInstructions { power_values, .. } = convert_to_power_instruction_set(&block, 5, 180);

        assert_eq!(powers(&power_values).first(), Some(&135));
        assert_eq!(powers(&power_values).last(), Some(&45));
        assert_eq!(power_values.len(), 19);
    }

    #[test]
    fn zero_step_width_does_not_divide_by_zero() {
        let block = Block::Ramp { duration_ms: 60_000, power_low: 0.5, power_high: 0.6 };

        let BlockInstructions { power_values, .. } = convert_to_power_instruction_set(&block, 0, 180);

        assert!(!power_values.is_empty());
    }

    fn powers(power_values: &[PowerSetting]) -> Vec<u16> {
        power_values.iter().map(|p| p.power).collect()
    }
}
