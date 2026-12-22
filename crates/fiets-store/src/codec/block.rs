use fiets_workout::workout_parser::Block;

use crate::error::CodecError;

use super::Codec;

/**
 * A workout's blocks, as the library's `workouts.blocks` column stores them.
 */
pub(crate) struct BlocksCodec;

impl Codec for BlocksCodec {
    type Model = Vec<Block>;
    const CURRENT: u32 = 2;

    fn encode(blocks: &Vec<Block>) -> Result<String, CodecError> {
        let stored = blocks
            .iter()
            .map(v2::Block::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(serde_json::to_string(&stored)?)
    }

    fn decode(version: u32, json: &str) -> Result<Vec<Block>, CodecError> {
        match version {
            1 => {
                let stored: Vec<v1::Block> = serde_json::from_str(json)?;
                Ok(stored.into_iter().map(Block::from).collect())
            }
            2 => {
                let stored: Vec<v2::Block> = serde_json::from_str(json)?;
                Ok(stored.into_iter().map(Block::from).collect())
            }
            unknown => Err(CodecError::UnknownVersion(unknown)),
        }
    }
}

/**
 * Blocks as a row holds them: `format_version` and `blocks`.
 */
#[derive(Debug, Clone)]
pub(crate) struct StoredBlocks {
    pub(crate) version: u32,
    pub(crate) json: String,
}

impl StoredBlocks {
    /**
     * In the lowest version that can hold them: v2 writes blocks v1 knows exactly as v1 does,
     * so only a workout with a resistance needs v2. A device that syncs with an older Fiets
     * keeps its other workouts readable there, and blocks saved again unchanged stay the same
     * row.
     */
    pub(crate) fn of(blocks: &Vec<Block>) -> Result<StoredBlocks, CodecError> {
        let needs_v2 = blocks.iter().any(Block::has_resistance);
        Ok(StoredBlocks {
            version: if needs_v2 { BlocksCodec::CURRENT } else { 1 },
            json: BlocksCodec::encode(blocks)?,
        })
    }
}

/**
 * Frozen from the first release on. Every name is spelled out, so renaming a Rust item can't
 * change the format, and `tests/fixtures/blocks.v1.json` must keep decoding. A change is a
 * `v2`.
 */
pub(crate) mod v1 {
    use serde::{Deserialize, Serialize};

    /**
     * A cadence (rpm) is left out when there is none, so a block without one reads as it did
     * before cadences were stored.
     */
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(tag = "type", deny_unknown_fields)]
    pub(crate) enum Block {
        #[serde(rename = "steady_state")]
        SteadyState {
            #[serde(rename = "duration_ms")]
            duration_ms: u64,
            #[serde(rename = "power")]
            power: f64,
            #[serde(rename = "cadence", default, skip_serializing_if = "Option::is_none")]
            cadence: Option<u16>,
        },
        #[serde(rename = "ramp")]
        Ramp {
            #[serde(rename = "duration_ms")]
            duration_ms: u64,
            #[serde(rename = "power_low")]
            power_low: f64,
            #[serde(rename = "power_high")]
            power_high: f64,
            #[serde(rename = "cadence", default, skip_serializing_if = "Option::is_none")]
            cadence: Option<u16>,
        },
        #[serde(rename = "interval")]
        Interval {
            #[serde(rename = "repeat")]
            repeat: u8,
            #[serde(rename = "on_power")]
            on_power: f64,
            #[serde(rename = "on_duration_ms")]
            on_duration_ms: u64,
            #[serde(
                rename = "on_cadence",
                default,
                skip_serializing_if = "Option::is_none"
            )]
            on_cadence: Option<u16>,
            #[serde(rename = "off_power")]
            off_power: f64,
            #[serde(rename = "off_duration_ms")]
            off_duration_ms: u64,
            #[serde(
                rename = "off_cadence",
                default,
                skip_serializing_if = "Option::is_none"
            )]
            off_cadence: Option<u16>,
        },
        #[serde(rename = "free_ride")]
        FreeRide {
            #[serde(rename = "duration_ms")]
            duration_ms: u64,
            #[serde(rename = "cadence", default, skip_serializing_if = "Option::is_none")]
            cadence: Option<u16>,
        },
        #[serde(rename = "repeat")]
        Repeat {
            #[serde(rename = "repeat")]
            repeat: u8,
            #[serde(rename = "blocks")]
            blocks: Vec<Block>,
        },
    }
}

/**
 * v1's blocks and the ones added since. Frozen, like v1, with `tests/fixtures/blocks.v2.json`.
 * A change is a `v3`.
 */
pub(crate) mod v2 {
    use serde::{Deserialize, Serialize};

    use super::v1;

    /** Told apart by their `type`, which v1's and the added ones don't share */
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(untagged)]
    pub(crate) enum Block {
        V1(v1::Block),
        Added(Added),
    }

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(tag = "type", deny_unknown_fields)]
    pub(crate) enum Added {
        #[serde(rename = "resistance")]
        Resistance {
            #[serde(rename = "duration_ms")]
            duration_ms: u64,
            /** Of the trainer's range */
            #[serde(rename = "percent")]
            percent: u8,
            #[serde(rename = "cadence", default, skip_serializing_if = "Option::is_none")]
            cadence: Option<u16>,
        },
        /** A repeat group with a resistance in it; any other is v1's */
        #[serde(rename = "repeat_v2")]
        Repeat {
            #[serde(rename = "repeat")]
            repeat: u8,
            #[serde(rename = "blocks")]
            blocks: Vec<Block>,
        },
    }
}

impl TryFrom<&Block> for v2::Block {
    type Error = CodecError;

    fn try_from(block: &Block) -> Result<v2::Block, CodecError> {
        Ok(match block {
            Block::Resistance {
                duration_ms,
                percent,
                cadence,
            } => v2::Block::Added(v2::Added::Resistance {
                duration_ms: *duration_ms,
                percent: *percent,
                cadence: *cadence,
            }),
            Block::Repeat { repeat, blocks } if block.has_resistance() => {
                v2::Block::Added(v2::Added::Repeat {
                    repeat: *repeat,
                    blocks: blocks
                        .iter()
                        .map(v2::Block::try_from)
                        .collect::<Result<_, _>>()?,
                })
            }
            block => v2::Block::V1(v1::Block::try_from(block)?),
        })
    }
}

impl From<v2::Block> for Block {
    fn from(block: v2::Block) -> Block {
        match block {
            v2::Block::V1(block) => block.into(),
            v2::Block::Added(v2::Added::Resistance {
                duration_ms,
                percent,
                cadence,
            }) => Block::Resistance {
                duration_ms,
                percent,
                cadence,
            },
            v2::Block::Added(v2::Added::Repeat { repeat, blocks }) => Block::Repeat {
                repeat,
                blocks: blocks.into_iter().map(Block::from).collect(),
            },
        }
    }
}

/** Fails for a resistance, which v1 can't hold: only v2 writes it, and gives v1 the others */
impl TryFrom<&Block> for v1::Block {
    type Error = CodecError;

    fn try_from(block: &Block) -> Result<v1::Block, CodecError> {
        Ok(match block {
            Block::SteadyState {
                duration_ms,
                power,
                cadence,
            } => v1::Block::SteadyState {
                duration_ms: *duration_ms,
                power: finite("power", *power)?,
                cadence: *cadence,
            },
            Block::Ramp {
                duration_ms,
                power_low,
                power_high,
                cadence,
            } => v1::Block::Ramp {
                duration_ms: *duration_ms,
                power_low: finite("power", *power_low)?,
                power_high: finite("power", *power_high)?,
                cadence: *cadence,
            },
            Block::Interval {
                repeat,
                on_power,
                on_duration_ms,
                on_cadence,
                off_power,
                off_duration_ms,
                off_cadence,
            } => v1::Block::Interval {
                repeat: *repeat,
                on_power: finite("power", *on_power)?,
                on_duration_ms: *on_duration_ms,
                on_cadence: *on_cadence,
                off_power: finite("power", *off_power)?,
                off_duration_ms: *off_duration_ms,
                off_cadence: *off_cadence,
            },
            Block::FreeRide {
                duration_ms,
                cadence,
            } => v1::Block::FreeRide {
                duration_ms: *duration_ms,
                cadence: *cadence,
            },
            Block::Resistance { .. } => return Err(CodecError::Inconsistent("workout block")),
            Block::Repeat { repeat, blocks } => v1::Block::Repeat {
                repeat: *repeat,
                blocks: blocks
                    .iter()
                    .map(v1::Block::try_from)
                    .collect::<Result<_, _>>()?,
            },
        })
    }
}

impl From<v1::Block> for Block {
    fn from(block: v1::Block) -> Block {
        match block {
            v1::Block::SteadyState {
                duration_ms,
                power,
                cadence,
            } => Block::SteadyState {
                duration_ms,
                power,
                cadence,
            },
            v1::Block::Ramp {
                duration_ms,
                power_low,
                power_high,
                cadence,
            } => Block::Ramp {
                duration_ms,
                power_low,
                power_high,
                cadence,
            },
            v1::Block::Interval {
                repeat,
                on_power,
                on_duration_ms,
                on_cadence,
                off_power,
                off_duration_ms,
                off_cadence,
            } => Block::Interval {
                repeat,
                on_power,
                on_duration_ms,
                on_cadence,
                off_power,
                off_duration_ms,
                off_cadence,
            },
            v1::Block::FreeRide {
                duration_ms,
                cadence,
            } => Block::FreeRide {
                duration_ms,
                cadence,
            },
            v1::Block::Repeat { repeat, blocks } => Block::Repeat {
                repeat,
                blocks: blocks.into_iter().map(Block::from).collect(),
            },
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
    use fiets_workout::workout_parser::WorkoutParser;

    use super::*;

    const GOLDEN_V1: &str = include_str!("../../tests/fixtures/blocks.v1.json");
    const GOLDEN_V2: &str = include_str!("../../tests/fixtures/blocks.v2.json");

    #[test]
    fn the_v1_golden_file_decodes() {
        assert_eq!(BlocksCodec::decode(1, GOLDEN_V1).unwrap(), golden_blocks());
    }

    #[test]
    fn the_v2_golden_file_decodes() {
        assert_eq!(
            BlocksCodec::decode(2, GOLDEN_V2).unwrap(),
            golden_blocks_v2()
        );
    }

    #[test]
    fn encodes_as_the_golden_file() {
        let encoded = BlocksCodec::encode(&golden_blocks_v2()).unwrap();

        assert_eq!(
            BlocksCodec::CURRENT,
            2,
            "compare with the current version's golden file"
        );
        assert_eq!(json(&encoded), json(GOLDEN_V2));
    }

    #[test]
    fn only_blocks_with_a_resistance_are_stored_as_v2() {
        let v1 = StoredBlocks::of(&golden_blocks()).unwrap();
        let in_a_group = StoredBlocks::of(&golden_blocks_v2()[1..].to_vec()).unwrap();

        assert_eq!((v1.version, json(&v1.json)), (1, json(GOLDEN_V1)));
        assert_eq!(in_a_group.version, 2);
        assert!(BlocksCodec::decode(1, &in_a_group.json).is_err());
    }

    #[test]
    fn an_unknown_version_is_refused() {
        let error = BlocksCodec::decode(3, GOLDEN_V1).unwrap_err();

        assert!(matches!(error, CodecError::UnknownVersion(3)), "{error}");
    }

    #[test]
    fn unknown_fields_and_types_are_refused() {
        for stored in [
            r#"[{ "type": "free_ride", "duration_ms": 1, "rpm": 90 }]"#,
            r#"[{ "type": "steady_state", "duration_ms": 1, "power": 1, "cadence": -1 }]"#,
            r#"[{ "type": "repeat", "repeat": 2 }]"#,
            r#"[{ "type": "repeat", "repeat": 2, "blocks": [{ "type": "warmup" }] }]"#,
            r#"[{ "type": "warmup", "duration_ms": 1 }]"#,
            r#"[{ "type": "steady_state", "duration_ms": 1 }]"#,
            r#"[{ "type": "steady_state", "duration_ms": -1, "power": 1 }]"#,
            r#"{ "type": "free_ride", "duration_ms": 1 }"#,
        ] {
            for version in [1, 2] {
                assert!(
                    matches!(
                        BlocksCodec::decode(version, stored),
                        Err(CodecError::Json(_))
                    ),
                    "{stored}"
                );
            }
        }
        for stored in [
            r#"[{ "type": "resistance", "duration_ms": 1 }]"#,
            r#"[{ "type": "resistance", "duration_ms": 1, "percent": 5, "level": 1 }]"#,
        ] {
            assert!(
                matches!(BlocksCodec::decode(2, stored), Err(CodecError::Json(_))),
                "{stored}"
            );
        }
    }

    #[test]
    fn a_power_that_is_not_finite_is_not_stored() {
        for power in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let blocks = vec![
                Block::FreeRide {
                    duration_ms: 1,
                    cadence: None,
                },
                Block::Ramp {
                    duration_ms: 1,
                    power_low: 0.5,
                    power_high: power,
                    cadence: None,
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
        fn decoding_arbitrary_text_never_panics(json in ".*", version in 0..4u32) {
            let _ = BlocksCodec::decode(version, &json);
        }
    }

    fn round_trip(blocks: &Vec<Block>) -> Vec<Block> {
        let encoded = BlocksCodec::encode(blocks).unwrap();
        BlocksCodec::decode(BlocksCodec::CURRENT, &encoded).unwrap()
    }

    /** Any block, a repeat group holding blocks that aren't groups */
    fn any_block() -> impl Strategy<Value = Block> {
        prop_oneof![
            4 => any_step(),
            1 => (any::<u8>(), prop::collection::vec(any_step(), 0..5))
                .prop_map(|(repeat, blocks)| Block::Repeat { repeat, blocks }),
        ]
    }

    fn any_step() -> impl Strategy<Value = Block> {
        let power = any::<f64>().prop_filter("finite", |power| power.is_finite());
        prop_oneof![
            (any::<u64>(), power.clone(), any::<Option<u16>>()).prop_map(
                |(duration_ms, power, cadence)| {
                    Block::SteadyState {
                        duration_ms,
                        power,
                        cadence,
                    }
                }
            ),
            (
                any::<u64>(),
                power.clone(),
                power.clone(),
                any::<Option<u16>>()
            )
                .prop_map(|(duration_ms, power_low, power_high, cadence)| {
                    Block::Ramp {
                        duration_ms,
                        power_low,
                        power_high,
                        cadence,
                    }
                }),
            (
                any::<u8>(),
                (power.clone(), any::<u64>(), any::<Option<u16>>()),
                (power, any::<u64>(), any::<Option<u16>>())
            )
                .prop_map(
                    |(
                        repeat,
                        (on_power, on_duration_ms, on_cadence),
                        (off_power, off_duration_ms, off_cadence),
                    )| {
                        Block::Interval {
                            repeat,
                            on_power,
                            on_duration_ms,
                            on_cadence,
                            off_power,
                            off_duration_ms,
                            off_cadence,
                        }
                    }
                ),
            (any::<u64>(), any::<Option<u16>>()).prop_map(|(duration_ms, cadence)| {
                Block::FreeRide {
                    duration_ms,
                    cadence,
                }
            }),
            (any::<u64>(), any::<u8>(), any::<Option<u16>>()).prop_map(
                |(duration_ms, percent, cadence)| Block::Resistance {
                    duration_ms,
                    percent,
                    cadence,
                }
            ),
        ]
    }

    fn golden_blocks_v2() -> Vec<Block> {
        let sprint = Block::Resistance {
            duration_ms: 15_000,
            percent: 60,
            cadence: Some(110),
        };
        let easy = Block::SteadyState {
            duration_ms: 240_000,
            power: 0.5,
            cadence: None,
        };
        vec![
            Block::Resistance {
                duration_ms: 30_000,
                percent: 0,
                cadence: None,
            },
            Block::Repeat {
                repeat: 6,
                blocks: vec![sprint, easy.clone()],
            },
            Block::Repeat {
                repeat: 2,
                blocks: vec![easy],
            },
        ]
    }

    fn golden_blocks() -> Vec<Block> {
        vec![
            Block::SteadyState {
                duration_ms: 300_000,
                power: 0.605,
                cadence: None,
            },
            Block::Ramp {
                duration_ms: 600_000,
                power_low: 0.25,
                power_high: 0.75,
                cadence: Some(85),
            },
            Block::Ramp {
                duration_ms: 300_000,
                power_low: 0.75,
                power_high: 0.25,
                cadence: None,
            },
            Block::Interval {
                repeat: 3,
                on_power: 1.2,
                on_duration_ms: 30_000,
                on_cadence: Some(110),
                off_power: 0.5,
                off_duration_ms: 120_000,
                off_cadence: Some(80),
            },
            Block::FreeRide {
                duration_ms: 600_000,
                cadence: None,
            },
            Block::Repeat {
                repeat: 4,
                blocks: vec![
                    Block::SteadyState {
                        duration_ms: 240_000,
                        power: 1.05,
                        cadence: Some(95),
                    },
                    Block::FreeRide {
                        duration_ms: 60_000,
                        cadence: Some(70),
                    },
                ],
            },
            Block::SteadyState {
                duration_ms: u64::MAX,
                power: -0.0,
                cadence: None,
            },
        ]
    }

    fn json(text: &str) -> serde_json::Value {
        serde_json::from_str(text).unwrap()
    }
}
