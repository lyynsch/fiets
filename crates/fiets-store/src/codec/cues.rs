use fiets_workout::workout_parser::Cue;

use crate::error::CodecError;

use super::Codec;

/**
 * A workout's cues, as the library's `workouts.cues` column stores them (NULL for none).
 */
pub(crate) struct CuesCodec;

impl Codec for CuesCodec {
    type Model = Vec<Cue>;
    const CURRENT: u32 = 1;

    fn encode(cues: &Vec<Cue>) -> Result<String, CodecError> {
        let stored: Vec<v1::Cue> = cues.iter().map(v1::Cue::from).collect();
        Ok(serde_json::to_string(&stored)?)
    }

    fn decode(version: u32, json: &str) -> Result<Vec<Cue>, CodecError> {
        match version {
            1 => {
                let stored: Vec<v1::Cue> = serde_json::from_str(json)?;
                stored.into_iter().map(Cue::try_from).collect()
            }
            unknown => Err(CodecError::UnknownVersion(unknown)),
        }
    }
}

/**
 * Frozen once released. Every name is spelled out, so renaming a Rust item can't change the
 * format, and `tests/fixtures/cues.v1.json` must keep decoding. A change is a `v2`.
 */
pub(crate) mod v1 {
    use serde::{Deserialize, Serialize};

    /** A duration is left out when the cue has none. */
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Cue {
        /** Index into the workout's blocks */
        #[serde(rename = "block")]
        pub block: u64,
        #[serde(rename = "offset_ms")]
        pub offset_ms: u64,
        #[serde(rename = "message")]
        pub message: String,
        #[serde(
            rename = "duration_ms",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        pub duration_ms: Option<u64>,
    }
}

impl From<&Cue> for v1::Cue {
    fn from(cue: &Cue) -> v1::Cue {
        v1::Cue {
            // usize is at most 64 bits on every target Fiets builds for.
            block: cue.block as u64,
            offset_ms: cue.offset_ms,
            message: cue.message.clone(),
            duration_ms: cue.duration_ms,
        }
    }
}

impl TryFrom<v1::Cue> for Cue {
    type Error = CodecError;

    fn try_from(cue: v1::Cue) -> Result<Cue, CodecError> {
        Ok(Cue {
            block: usize::try_from(cue.block).map_err(|_| CodecError::Inconsistent("cue"))?,
            offset_ms: cue.offset_ms,
            message: cue.message,
            duration_ms: cue.duration_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const GOLDEN_V1: &str = include_str!("../../tests/fixtures/cues.v1.json");

    #[test]
    fn the_v1_golden_file_decodes() {
        assert_eq!(CuesCodec::decode(1, GOLDEN_V1).unwrap(), golden_cues());
    }

    #[test]
    fn encodes_as_the_golden_file() {
        let encoded = CuesCodec::encode(&golden_cues()).unwrap();

        assert_eq!(
            CuesCodec::CURRENT,
            1,
            "compare with the current version's golden file"
        );
        assert_eq!(json(&encoded), json(GOLDEN_V1));
    }

    #[test]
    fn an_unknown_version_is_refused() {
        let error = CuesCodec::decode(2, GOLDEN_V1).unwrap_err();

        assert!(matches!(error, CodecError::UnknownVersion(2)), "{error}");
    }

    #[test]
    fn unknown_fields_and_missing_ones_are_refused() {
        for stored in [
            r#"[{ "block": 0, "offset_ms": 0, "message": "Go", "y": 240 }]"#,
            r#"[{ "block": 0, "message": "Go" }]"#,
            r#"[{ "block": -1, "offset_ms": 0, "message": "Go" }]"#,
            r#"{ "block": 0, "offset_ms": 0, "message": "Go" }"#,
        ] {
            assert!(
                matches!(CuesCodec::decode(1, stored), Err(CodecError::Json(_))),
                "{stored}"
            );
        }
    }

    proptest! {
        #[test]
        fn every_cue_survives_encode_and_decode(
            cues in prop::collection::vec(any_cue(), 0..10),
        ) {
            let encoded = CuesCodec::encode(&cues).unwrap();

            prop_assert_eq!(CuesCodec::decode(CuesCodec::CURRENT, &encoded).unwrap(), cues);
        }

        #[test]
        fn decoding_arbitrary_text_never_panics(json in ".*", version in 0..3u32) {
            let _ = CuesCodec::decode(version, &json);
        }
    }

    fn any_cue() -> impl Strategy<Value = Cue> {
        (0_usize..1_000, any::<u64>(), ".*", any::<Option<u64>>()).prop_map(
            |(block, offset_ms, message, duration_ms)| Cue {
                block,
                offset_ms,
                message,
                duration_ms,
            },
        )
    }

    fn golden_cues() -> Vec<Cue> {
        vec![
            Cue {
                block: 0,
                offset_ms: 0,
                message: "Settle in".into(),
                duration_ms: None,
            },
            Cue {
                block: 3,
                offset_ms: 90_500,
                message: "Last one! \"Stay seated\"\nthen spin".into(),
                duration_ms: Some(5_000),
            },
            Cue {
                block: 4,
                offset_ms: u64::MAX,
                message: "Ünïcode ✓".into(),
                duration_ms: Some(u64::MAX),
            },
        ]
    }

    fn json(text: &str) -> serde_json::Value {
        serde_json::from_str(text).unwrap()
    }
}
