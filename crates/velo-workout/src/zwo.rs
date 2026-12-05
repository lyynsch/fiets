//! Writes a workout as a Zwift workout file (.zwo), the format `WorkoutParser` reads: what
//! other apps (intervals.icu) take to plan it.

use std::fmt::Write as _;

use crate::workout_parser::{Block, Workout};

/**
 * The workout as .zwo text. A repeat group has no element of its own, so its blocks are
 * written out `repeat` times; everything else maps to one element, and reading the text back
 * gives the same blocks. Durations are written in whole seconds, rounded.
 */
pub fn to_zwo(workout: &Workout) -> String {
    let mut xml = String::from("<workout_file>\n");
    let _ = writeln!(xml, "  <name>{}</name>", escape(&workout.name));
    xml.push_str("  <sportType>bike</sportType>\n  <workout>\n");
    write_blocks(&mut xml, &workout.blocks);
    xml.push_str("  </workout>\n</workout_file>\n");
    xml
}

fn write_blocks(xml: &mut String, blocks: &[Block]) {
    for block in blocks {
        write_block(xml, block);
    }
}

fn write_block(xml: &mut String, block: &Block) {
    // Writing to a String can't fail.
    let _ = match block {
        Block::SteadyState {
            duration_ms,
            power,
            cadence,
        } => writeln!(
            xml,
            r#"    <SteadyState Duration="{}" Power="{power}"{}/>"#,
            seconds(*duration_ms),
            cadence_attribute("Cadence", *cadence)
        ),
        Block::Ramp {
            duration_ms,
            power_low,
            power_high,
            cadence,
        } => writeln!(
            xml,
            r#"    <Ramp Duration="{}" PowerLow="{power_low}" PowerHigh="{power_high}"{}/>"#,
            seconds(*duration_ms),
            cadence_attribute("Cadence", *cadence)
        ),
        Block::Interval {
            repeat,
            on_power,
            on_duration_ms,
            on_cadence,
            off_power,
            off_duration_ms,
            off_cadence,
        } => writeln!(
            xml,
            r#"    <IntervalsT Repeat="{repeat}" OnDuration="{}" OffDuration="{}" OnPower="{on_power}" OffPower="{off_power}"{}{}/>"#,
            seconds(*on_duration_ms),
            seconds(*off_duration_ms),
            cadence_attribute("Cadence", *on_cadence),
            cadence_attribute("CadenceResting", *off_cadence)
        ),
        Block::FreeRide {
            duration_ms,
            cadence,
        } => writeln!(
            xml,
            r#"    <FreeRide Duration="{}"{}/>"#,
            seconds(*duration_ms),
            cadence_attribute("Cadence", *cadence)
        ),
        Block::Repeat { repeat, blocks } => {
            for _ in 0..*repeat {
                write_blocks(xml, blocks);
            }
            Ok(())
        }
    };
}

/** ms in whole seconds, rounded */
fn seconds(duration_ms: u64) -> u64 {
    duration_ms.saturating_add(500) / 1_000
}

fn cadence_attribute(name: &str, cadence: Option<u16>) -> String {
    cadence.map_or_else(String::new, |rpm| format!(r#" {name}="{rpm}""#))
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::workout_parser::WorkoutParser;

    #[test]
    fn writes_each_kind_of_block() {
        let workout = Workout {
            name: "Over & under <3>".into(),
            blocks: vec![
                Block::SteadyState {
                    duration_ms: 300_000,
                    power: 0.605,
                    cadence: Some(90),
                },
                Block::Ramp {
                    duration_ms: 60_000,
                    power_low: 0.75,
                    power_high: 0.25,
                    cadence: None,
                },
                Block::Interval {
                    repeat: 3,
                    on_power: 1.05,
                    on_duration_ms: 30_000,
                    on_cadence: Some(100),
                    off_power: 0.5,
                    off_duration_ms: 120_000,
                    off_cadence: Some(85),
                },
                Block::FreeRide {
                    duration_ms: 600_000,
                    cadence: None,
                },
            ],
        };

        let xml = to_zwo(&workout);

        assert_eq!(
            xml,
            r#"<workout_file>
  <name>Over &amp; under &lt;3&gt;</name>
  <sportType>bike</sportType>
  <workout>
    <SteadyState Duration="300" Power="0.605" Cadence="90"/>
    <Ramp Duration="60" PowerLow="0.75" PowerHigh="0.25"/>
    <IntervalsT Repeat="3" OnDuration="30" OffDuration="120" OnPower="1.05" OffPower="0.5" Cadence="100" CadenceResting="85"/>
    <FreeRide Duration="600"/>
  </workout>
</workout_file>
"#
        );
        assert_eq!(WorkoutParser::new().parse(&xml, "").unwrap(), workout);
    }

    #[test]
    fn a_repeat_group_is_written_out() {
        let steady = |power| Block::SteadyState {
            duration_ms: 60_000,
            power,
            cadence: None,
        };
        let workout = Workout {
            name: "Repeats".into(),
            blocks: vec![Block::Repeat {
                repeat: 2,
                blocks: vec![steady(1.0), steady(0.5)],
            }],
        };

        let parsed = WorkoutParser::new().parse(&to_zwo(&workout), "").unwrap();

        assert_eq!(
            parsed.blocks,
            [steady(1.0), steady(0.5), steady(1.0), steady(0.5)]
        );
    }

    proptest! {
        #[test]
        fn what_is_written_reads_back_the_same(blocks in prop::collection::vec(flat_block(), 0..8)) {
            let workout = Workout { name: "W".into(), blocks };

            let parsed = WorkoutParser::new().parse(&to_zwo(&workout), "").unwrap();

            prop_assert_eq!(parsed, workout);
        }
    }

    /** A block that isn't a repeat group, in whole seconds, as the editor makes them */
    fn flat_block() -> impl Strategy<Value = Block> {
        let duration = (1_u64..7_200).prop_map(|s| s * 1_000);
        let power = (0_u32..2_000).prop_map(|p| f64::from(p) / 1_000.0);
        let cadence = prop::option::of(1_u16..200);
        prop_oneof![
            (duration.clone(), power.clone(), cadence.clone()).prop_map(|(d, p, c)| {
                Block::SteadyState {
                    duration_ms: d,
                    power: p,
                    cadence: c,
                }
            }),
            (duration.clone(), power.clone(), power.clone(), cadence.clone()).prop_map(
                |(d, low, high, c)| Block::Ramp {
                    duration_ms: d,
                    power_low: low,
                    power_high: high,
                    cadence: c,
                }
            ),
            (
                1_u8..20,
                (duration.clone(), power.clone(), cadence.clone()),
                (duration.clone(), power, cadence.clone())
            )
                .prop_map(|(repeat, (on_d, on_p, on_c), (off_d, off_p, off_c))| {
                    Block::Interval {
                        repeat,
                        on_power: on_p,
                        on_duration_ms: on_d,
                        on_cadence: on_c,
                        off_power: off_p,
                        off_duration_ms: off_d,
                        off_cadence: off_c,
                    }
                }),
            (duration, cadence).prop_map(|(d, c)| Block::FreeRide {
                duration_ms: d,
                cadence: c,
            }),
        ]
    }
}
