//! The stored formats: each model is stored as JSON next to a `format_version` column. A
//! released version (`mod v1`, ...) is frozen; a change is a new version that the previous
//! one converts into on read. Rows aren't rewritten in bulk.
//! Fiets isn't released yet, so the `v1`s are still changed in place, with their golden files.

pub(crate) mod block;
pub(crate) mod changeset;
pub(crate) mod completed_workout;
pub(crate) mod cues;
pub(crate) mod intensity;
pub(crate) mod journal;
pub(crate) mod unsaved_record;
pub(crate) mod workout;

use crate::error::CodecError;

/**
 * Encodes a model in the current version and decodes every version there ever was.
 */
pub(crate) trait Codec {
    type Model;
    /** The version `encode` writes, stored beside the JSON in the same statement */
    const CURRENT: u32;

    fn encode(model: &Self::Model) -> Result<String, CodecError>;

    /** Fails with `CodecError::UnknownVersion` for a version from a newer Fiets. */
    fn decode(version: u32, json: &str) -> Result<Self::Model, CodecError>;
}
