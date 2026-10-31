use velo_workout::workout_parser::Block;

use crate::error::CodecError;

use super::Codec;

/**
 * A workout's blocks, as the library's `workouts.blocks` column stores them.
 */
pub(crate) struct BlocksCodec;

impl Codec for BlocksCodec {
    type Model = Vec<Block>;
    const CURRENT: u32 = 1;

    fn encode(blocks: &Vec<Block>) -> Result<String, CodecError> {
        let stored = blocks
            .iter()
            .map(v1::Block::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(serde_json::to_string(&stored)?)
    }

    fn decode(version: u32, json: &str) -> Result<Vec<Block>, CodecError> {
        match version {
            1 => {
                let stored: Vec<v1::Block> = serde_json::from_str(json)?;
                Ok(stored.into_iter().map(Block::from).collect())
            }
            unknown => Err(CodecError::UnknownVersion(unknown)),
        }
    }
}

/**
 * Frozen from the first release on. Every name is spelled out, so renaming a Rust item can't
 * change the format, and `tests/fixtures/blocks.v1.json` must keep decoding. A change is a
 * `v2`.
 */
pub(crate) mod v1 {
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(tag = "type", deny_unknown_fields)]
    pub(crate) enum Block {
        #[serde(rename = "steady_state")]
        SteadyState {
            #[serde(rename = "duration_ms")]
            duration_ms: u64,
            #[serde(rename = "power")]
            power: f64,
        },
        #[serde(rename = "ramp")]
        Ramp {
            #[serde(rename = "duration_ms")]
            duration_ms: u64,
            #[serde(rename = "power_low")]
            power_low: f64,
            #[serde(rename = "power_high")]
            power_high: f64,
        },
        #[serde(rename = "interval")]
        Interval {
            #[serde(rename = "repeat")]
            repeat: u8,
            #[serde(rename = "on_power")]
            on_power: f64,
            #[serde(rename = "on_duration_ms")]
            on_duration_ms: u64,
            #[serde(rename = "off_power")]
            off_power: f64,
            #[serde(rename = "off_duration_ms")]
            off_duration_ms: u64,
        },
        #[serde(rename = "free_ride")]
        FreeRide {
            #[serde(rename = "duration_ms")]
            duration_ms: u64,
        },
    }
}

impl TryFrom<&Block> for v1::Block {
    type Error = CodecError;

    fn try_from(block: &Block) -> Result<v1::Block, CodecError> {
        Ok(match *block {
            Block::SteadyState { duration_ms, power } => v1::Block::SteadyState {
                duration_ms,
                power: finite("power", power)?,
            },
            Block::Ramp {
                duration_ms,
                power_low,
                power_high,
            } => v1::Block::Ramp {
                duration_ms,
                power_low: finite("power", power_low)?,
                power_high: finite("power", power_high)?,
            },
            Block::Interval {
                repeat,
                on_power,
                on_duration_ms,
                off_power,
                off_duration_ms,
            } => v1::Block::Interval {
                repeat,
                on_power: finite("power", on_power)?,
                on_duration_ms,
                off_power: finite("power", off_power)?,
                off_duration_ms,
            },
            Block::FreeRide { duration_ms } => v1::Block::FreeRide { duration_ms },
        })
    }
}

impl From<v1::Block> for Block {
    fn from(block: v1::Block) -> Block {
        match block {
            v1::Block::SteadyState { duration_ms, power } => {
                Block::SteadyState { duration_ms, power }
            }
            v1::Block::Ramp {
                duration_ms,
                power_low,
                power_high,
            } => Block::Ramp {
                duration_ms,
                power_low,
                power_high,
            },
            v1::Block::Interval {
                repeat,
                on_power,
                on_duration_ms,
                off_power,
                off_duration_ms,
            } => Block::Interval {
                repeat,
                on_power,
                on_duration_ms,
                off_power,
                off_duration_ms,
            },
            v1::Block::FreeRide { duration_ms } => Block::FreeRide { duration_ms },
        }
    }
}

fn finite(what: &'static str, value: f64) -> Result<f64, CodecError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(CodecError::NotFinite(what))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use velo_workout::workout_parser::WorkoutParser;

    use super::*;

    const GOLDEN_V1: &str = include_str!("../../tests/fixtures/blocks.v1.json");

    #[test]
    fn the_v1_golden_file_decodes() {
        assert_eq!(BlocksCodec::decode(1, GOLDEN_V1).unwrap(), golden_blocks());
    }

    #[test]
    fn encodes_as_the_golden_file() {
        let encoded = BlocksCodec::encode(&golden_blocks()).unwrap();

        assert_eq!(
            BlocksCodec::CURRENT,
            1,
            "compare with the current version's golden file"
        );
        assert_eq!(json(&encoded), json(GOLDEN_V1));
    }

    #[test]
    fn an_unknown_version_is_refused() {
        let error = BlocksCodec::decode(2, GOLDEN_V1).unwrap_err();

        assert!(matches!(error, CodecError::UnknownVersion(2)), "{error}");
    }

    #[test]
    fn unknown_fields_and_types_are_refused() {
        for stored in [
            r#"[{ "type": "free_ride", "duration_ms": 1, "cadence": 90 }]"#,
            r#"[{ "type": "warmup", "duration_ms": 1 }]"#,
            r#"[{ "type": "steady_state", "duration_ms": 1 }]"#,
            r#"[{ "type": "steady_state", "duration_ms": -1, "power": 1 }]"#,
            r#"{ "type": "free_ride", "duration_ms": 1 }"#,
        ] {
            assert!(
                matches!(BlocksCodec::decode(1, stored), Err(CodecError::Json(_))),
                "{stored}"
            );
        }
    }

    #[test]
    fn a_power_that_is_not_finite_is_not_stored() {
        for power in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let blocks = vec![
                Block::FreeRide { duration_ms: 1 },
                Block::Ramp {
                    duration_ms: 1,
                    power_low: 0.5,
                    power_high: power,
                },
            ];

            let error = BlocksCodec::encode(&blocks).unwrap_err();

            assert!(matches!(error, CodecError::NotFinite("power")), "{error}");
        }
    }

    #[test]
    fn the_sample_workout_survives_encode_and_decode() {
        let xml = include_str!("../../../../assets/workouts/sample.xml");
        let blocks = WorkoutParser::new().parse(xml, "sample").unwrap().blocks;

        assert_eq!(round_trip(&blocks), blocks);
    }

    proptest! {
        #[test]
        fn every_block_with_finite_powers_survives_encode_and_decode(
            blocks in prop::collection::vec(any_block(), 0..20),
        ) {
            prop_assert_eq!(round_trip(&blocks), blocks);
        }

        /// What the parser accepts as a power (any finite `f64` it parses from text) can be
        /// stored and read back unchanged.
        #[test]
        fn every_power_the_parser_accepts_survives_encode_and_decode(
            power in any::<f64>().prop_filter("the parser rejects it", |power| power.is_finite()),
            duration_s in any::<u64>(),
        ) {
            let xml = format!(
                r#"<workout_file><workout><SteadyState Duration="{duration_s}" Power="{power:e}"/></workout></workout_file>"#
            );
            let blocks = WorkoutParser::new().parse(&xml, "generated").unwrap().blocks;

            prop_assert_eq!(round_trip(&blocks), blocks);
        }

        #[test]
        fn decoding_arbitrary_text_never_panics(json in ".*", version in 0..3u32) {
            let _ = BlocksCodec::decode(version, &json);
        }
    }

    fn round_trip(blocks: &Vec<Block>) -> Vec<Block> {
        let encoded = BlocksCodec::encode(blocks).unwrap();
        BlocksCodec::decode(BlocksCodec::CURRENT, &encoded).unwrap()
    }

    fn any_block() -> impl Strategy<Value = Block> {
        let power = any::<f64>().prop_filter("finite", |power| power.is_finite());
        prop_oneof![
            (any::<u64>(), power.clone())
                .prop_map(|(duration_ms, power)| Block::SteadyState { duration_ms, power }),
            (any::<u64>(), power.clone(), power.clone()).prop_map(
                |(duration_ms, power_low, power_high)| Block::Ramp {
                    duration_ms,
                    power_low,
                    power_high,
                }
            ),
            (
                any::<u8>(),
                power.clone(),
                any::<u64>(),
                power,
                any::<u64>()
            )
                .prop_map(
                    |(repeat, on_power, on_duration_ms, off_power, off_duration_ms)| {
                        Block::Interval {
                            repeat,
                            on_power,
                            on_duration_ms,
                            off_power,
                            off_duration_ms,
                        }
                    }
                ),
            any::<u64>().prop_map(|duration_ms| Block::FreeRide { duration_ms }),
        ]
    }

    fn golden_blocks() -> Vec<Block> {
        vec![
            Block::SteadyState {
                duration_ms: 300_000,
                power: 0.605,
            },
            Block::Ramp {
                duration_ms: 600_000,
                power_low: 0.25,
                power_high: 0.75,
            },
            Block::Ramp {
                duration_ms: 300_000,
                power_low: 0.75,
                power_high: 0.25,
            },
            Block::Interval {
                repeat: 3,
                on_power: 1.2,
                on_duration_ms: 30_000,
                off_power: 0.5,
                off_duration_ms: 120_000,
            },
            Block::FreeRide {
                duration_ms: 600_000,
            },
            Block::SteadyState {
                duration_ms: u64::MAX,
                power: -0.0,
            },
        ]
    }

    fn json(text: &str) -> serde_json::Value {
        serde_json::from_str(text).unwrap()
    }
}
