use crate::target::Target;

/**
 * Makes a workout harder or easier by adjusting each power target. A resistance stays as
 * planned, a free ride free.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intensity {
    /** W added to each power target, negative makes the workout easier */
    Offset(i16),
    /** % of each power target, 100 is the workout as planned */
    Percent(u16),
}

impl Default for Intensity {
    fn default() -> Intensity {
        Intensity::Percent(100)
    }
}

impl Intensity {
    pub fn adjust(self, target: Target) -> Target {
        match target {
            Target::Power(watts) => Target::Power(self.apply(watts)),
            Target::Resistance(_) | Target::Free => target,
        }
    }

    /**
     * `watts` adjusted, W. A percentage rounds to the nearest watt. Saturates at 0 and
     * `u16::MAX`.
     */
    pub fn apply(self, watts: u16) -> u16 {
        match self {
            Intensity::Offset(offset) => watts.saturating_add_signed(offset),
            Intensity::Percent(percent) => {
                let scaled = (u32::from(watts) * u32::from(percent) + 50) / 100;
                u16::try_from(scaled).unwrap_or(u16::MAX)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offset_is_added_to_the_power() {
        assert_eq!(Intensity::Offset(5).apply(250), 255);
        assert_eq!(Intensity::Offset(-5).apply(250), 245);
    }

    #[test]
    fn a_percentage_scales_the_power_to_the_nearest_watt() {
        assert_eq!(Intensity::Percent(104).apply(250), 260);
        assert_eq!(Intensity::Percent(98).apply(250), 245);
        assert_eq!(Intensity::Percent(103).apply(250), 258);
        assert_eq!(Intensity::Percent(101).apply(233), 235);
    }

    #[test]
    fn the_default_keeps_the_power() {
        assert_eq!(Intensity::default().apply(250), 250);
        assert_eq!(Intensity::default().apply(u16::MAX), u16::MAX);
    }

    #[test]
    fn the_adjusted_power_saturates() {
        assert_eq!(Intensity::Offset(-300).apply(250), 0);
        assert_eq!(Intensity::Offset(i16::MAX).apply(u16::MAX), u16::MAX);
        assert_eq!(Intensity::Percent(0).apply(250), 0);
        assert_eq!(Intensity::Percent(u16::MAX).apply(u16::MAX), u16::MAX);
    }

    #[test]
    fn a_free_ride_stays_free() {
        assert_eq!(Intensity::Offset(20).adjust(Target::Free), Target::Free);
    }

    #[test]
    fn a_resistance_stays_as_planned() {
        let target = Target::Resistance(40);

        assert_eq!(Intensity::Offset(20).adjust(target), target);
        assert_eq!(Intensity::Percent(120).adjust(target), target);
        assert_eq!(
            Intensity::Offset(20).adjust(Target::Power(200)),
            Target::Power(220)
        );
    }
}
