use fiets_workout::workout_parser::{Block, Workout};

use crate::error::CodecError;

use super::block;

/**
 * Frozen from the first release on, part of the journal's and the completed workout's v1. A
 * change is a `v2` of those, which has its own kind of blocks `B`.
 */
pub(crate) mod v1 {
    use serde::{Deserialize, Serialize};

    use super::block;

    /** The workout as ridden */
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Workout<B = block::v1::Block> {
        #[serde(rename = "name")]
        pub name: String,
        #[serde(rename = "blocks")]
        pub blocks: Vec<B>,
    }
}

/** v1 with the blocks' v2. Frozen, part of the journal's and the completed workout's v2 */
pub(crate) mod v2 {
    use super::{block, v1};

    pub(crate) type Workout = v1::Workout<block::v2::Block>;
}

/**
 * A ride keeps the workout's name and blocks, not its cues: they were for the ride itself.
 */
impl TryFrom<&Workout> for v2::Workout {
    type Error = CodecError;

    fn try_from(workout: &Workout) -> Result<v2::Workout, CodecError> {
        Ok(v2::Workout {
            name: workout.name.clone(),
            blocks: workout
                .blocks
                .iter()
                .map(block::v2::Block::try_from)
                .collect::<Result<_, _>>()?,
        })
    }
}

impl<B: Into<Block>> From<v1::Workout<B>> for Workout {
    fn from(workout: v1::Workout<B>) -> Workout {
        Workout {
            name: workout.name,
            blocks: workout.blocks.into_iter().map(Into::into).collect(),
            cues: vec![],
        }
    }
}
