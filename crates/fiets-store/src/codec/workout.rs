use fiets_workout::workout_parser::{Block, Workout};

use crate::error::CodecError;

use super::block;

/**
 * Frozen from the first release on, part of the journal's and the completed workout's v1. A
 * change is a `v2` of those.
 */
pub(crate) mod v1 {
    use serde::{Deserialize, Serialize};

    use super::block;

    /** The workout as ridden */
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Workout {
        #[serde(rename = "name")]
        pub name: String,
        #[serde(rename = "blocks")]
        pub blocks: Vec<block::v1::Block>,
    }
}

/**
 * A ride keeps the workout's name and blocks, not its cues: they were for the ride itself.
 */
impl TryFrom<&Workout> for v1::Workout {
    type Error = CodecError;

    fn try_from(workout: &Workout) -> Result<v1::Workout, CodecError> {
        Ok(v1::Workout {
            name: workout.name.clone(),
            blocks: workout
                .blocks
                .iter()
                .map(block::v1::Block::try_from)
                .collect::<Result<_, _>>()?,
        })
    }
}

impl From<v1::Workout> for Workout {
    fn from(workout: v1::Workout) -> Workout {
        Workout {
            name: workout.name,
            blocks: workout.blocks.into_iter().map(Block::from).collect(),
            cues: vec![],
        }
    }
}
