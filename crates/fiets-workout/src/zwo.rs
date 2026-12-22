//! Writes a workout as a Zwift workout file (.zwo), the format `WorkoutParser` reads: what
//! other apps (intervals.icu) take to plan it.

use std::fmt::Write as _;

use crate::workout_parser::{Block, Cue, Workout};

/**
 * The workout as .zwo text. A repeat group has no element of its own, so its blocks are
 * written out `repeat` times; everything else maps to one element, and reading the text back
 * gives the same blocks, but for a resistance: the format has none, so it is written as a free
 * ride. Durations are written in whole seconds, rounded. A cue is a
 * `<textevent>` in the element it falls in, timed from its start in whole seconds, cut down so
 * it stays inside.
 */
pub fn to_zwo(workout: &Workout) -> String {
    let mut xml = String::from("<workout_file>\n");
    let _ = writeln!(xml, "  <name>{}</name>", escape(&workout.name));
    xml.push_str("  <sportType>bike</sportType>\n  <workout>\n");
    for (index, block) in workout.blocks.iter().enumerate() {
        let cues: Vec<(u64, &Cue)> = workout
            .cues
            .iter()
            .filter(|cue| cue.block == index)
            .map(|cue| (cue.offset_ms, cue))
            .collect();
        write_block(&mut xml, block, &cues);
    }
    xml.push_str("  </workout>\n</workout_file>\n");
    xml
}

/** `blocks` back to back; each cue (ms from their start) in the block it falls in */
fn write_blocks(xml: &mut String, blocks: &[Block], cues: &[(u64, &Cue)]) {
    let mut start = 0u64;
    for block in blocks {
        let end = start.saturating_add(block.duration_ms());
        write_block(xml, block, &within(cues, start, end));
        start = end;
    }
}

/** The cues from `start` to before `end`, timed from `start` */
fn within<'a>(cues: &[(u64, &'a Cue)], start: u64, end: u64) -> Vec<(u64, &'a Cue)> {
    cues.iter()
        .filter(|(at, _)| (start..end).contains(at))
        .map(|&(at, cue)| (at - start, cue))
        .collect()
}

/** The block's element, with `cues` (ms from its start) in it */
fn write_block(xml: &mut String, block: &Block, cues: &[(u64, &Cue)]) {
    let (tag, attributes) = match block {
        Block::SteadyState {
            duration_ms,
            power,
            cadence,
        } => (
            "SteadyState",
            format!(
                r#" Duration="{}" Power="{power}"{}"#,
                seconds(*duration_ms),
                cadence_attribute("Cadence", *cadence)
            ),
        ),
        Block::Ramp {
            duration_ms,
            power_low,
            power_high,
            cadence,
        } => (
            "Ramp",
            format!(
                r#" Duration="{}" PowerLow="{power_low}" PowerHigh="{power_high}"{}"#,
                seconds(*duration_ms),
                cadence_attribute("Cadence", *cadence)
            ),
        ),
        Block::Interval {
            repeat,
            on_power,
            on_duration_ms,
            on_cadence,
            off_power,
            off_duration_ms,
            off_cadence,
        } => (
            "IntervalsT",
            format!(
                r#" Repeat="{repeat}" OnDuration="{}" OffDuration="{}" OnPower="{on_power}" OffPower="{off_power}"{}{}"#,
                seconds(*on_duration_ms),
                seconds(*off_duration_ms),
                cadence_attribute("Cadence", *on_cadence),
                cadence_attribute("CadenceResting", *off_cadence)
            ),
        ),
        Block::FreeRide {
            duration_ms,
            cadence,
        }
        | Block::Resistance {
            duration_ms,
            percent: _,
            cadence,
        } => (
            "FreeRide",
            format!(
                r#" Duration="{}"{}"#,
                seconds(*duration_ms),
                cadence_attribute("Cadence", *cadence)
            ),
        ),
        Block::Repeat { repeat, blocks } => {
            let run_ms = blocks
                .iter()
                .map(Block::duration_ms)
                .fold(0, u64::saturating_add);
            for run in 0..u64::from(*repeat) {
                let start = run.saturating_mul(run_ms);
                let cues = within(cues, start, start.saturating_add(run_ms));
                write_blocks(xml, blocks, &cues);
            }
            return;
        }
    };
    // Writing to a String can't fail.
    if cues.is_empty() {
        let _ = writeln!(xml, "    <{tag}{attributes}/>");
        return;
    }
    let _ = writeln!(xml, "    <{tag}{attributes}>");
    // A whole second the element still holds: its duration is rounded.
    let last_second = seconds(block.duration_ms()).saturating_sub(1);
    for (at, cue) in cues {
        let duration = cue.duration_ms.map_or_else(String::new, |ms| {
            format!(r#" duration="{}""#, seconds(ms).max(1))
        });
        let _ = writeln!(
            xml,
            r#"      <textevent timeoffset="{}" message="{}"{duration}/>"#,
            (at / 1_000).min(last_second),
            escape(&cue.message)
        );
    }
    let _ = writeln!(xml, "    </{tag}>");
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
    use crate::workout_parser::{fitting_cues, WorkoutParser};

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
            cues: vec![],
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
    fn a_resistance_is_written_as_a_free_ride() {
        let sprint = Block::Resistance {
            duration_ms: 15_000,
            percent: 60,
            cadence: Some(110),
        };

        let xml = to_zwo(&Workout::new("Sprint", vec![sprint]));

        assert_eq!(
            WorkoutParser::new().parse(&xml, "").unwrap().blocks,
            [Block::FreeRide {
                duration_ms: 15_000,
                cadence: Some(110),
            }]
        );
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
            cues: vec![],
        };

        let parsed = WorkoutParser::new().parse(&to_zwo(&workout), "").unwrap();

        assert_eq!(
            parsed.blocks,
            [steady(1.0), steady(0.5), steady(1.0), steady(0.5)]
        );
    }

    #[test]
    fn a_cue_in_a_repeat_group_goes_in_the_run_and_block_it_falls_in() {
        let steady = |power| Block::SteadyState {
            duration_ms: 60_000,
            power,
            cadence: None,
        };
        let cue = |offset_ms, message: &str| Cue {
            block: 0,
            offset_ms,
            message: message.into(),
            duration_ms: Some(5_000),
        };
        let workout = Workout {
            name: "Repeats".into(),
            blocks: vec![Block::Repeat {
                repeat: 2,
                blocks: vec![steady(1.0), steady(0.5)],
            }],
            cues: vec![cue(0, "Go"), cue(70_500, "Rest"), cue(239_999, "Done")],
        };

        let parsed = WorkoutParser::new().parse(&to_zwo(&workout), "").unwrap();

        let cues: Vec<_> = parsed
            .cues
            .iter()
            .map(|cue| {
                (
                    cue.block,
                    cue.offset_ms,
                    cue.message.as_str(),
                    cue.duration_ms,
                )
            })
            .collect();
        assert_eq!(
            cues,
            vec![
                (0, 0, "Go", Some(5_000)),
                (1, 10_000, "Rest", Some(5_000)),
                (3, 59_000, "Done", Some(5_000)),
            ]
        );
    }

    proptest! {
        #[test]
        fn what_is_written_reads_back_the_same(
            blocks in prop::collection::vec(flat_block(), 0..8),
            cues in prop::collection::vec(any_cue(), 0..8),
        ) {
            let cues = fitting_cues(&blocks, cues);
            let workout = Workout { name: "W".into(), blocks, cues };

            let parsed = WorkoutParser::new().parse(&to_zwo(&workout), "").unwrap();

            prop_assert_eq!(parsed, workout);
        }
    }

    /** A cue in whole seconds, as a file has them, maybe past its block (left out then) */
    fn any_cue() -> impl Strategy<Value = Cue> {
        (
            0_usize..8,
            0_u64..600,
            "[a-zA-Z&<>\"'][a-zA-Z0-9&<>\"' ]{0,20}[a-zA-Z0-9!]",
            prop::option::of(1_u64..60),
        )
            .prop_map(|(block, seconds, message, duration)| Cue {
                block,
                offset_ms: seconds * 1_000,
                message,
                duration_ms: duration.map(|s| s * 1_000),
            })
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
