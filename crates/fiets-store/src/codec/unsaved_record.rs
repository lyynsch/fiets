use serde::Deserialize;
use fiets_workout::{
    record::WorkoutRecord,
    recorder::{JournalHeader, RecordingId, UnsavedRecord},
};

use crate::error::CodecError;

use super::{completed_workout, Codec};

/**
 * A record the database couldn't take before the app exited, as a fallback file holds it.
 * There is no column for the version, so the file carries it as `format_version`;
 * `UnsavedRecordCodec::version` reads it.
 */
pub(crate) struct UnsavedRecordCodec;

impl Codec for UnsavedRecordCodec {
    type Model = UnsavedRecord;
    const CURRENT: u32 = 2;

    fn encode(unsaved: &UnsavedRecord) -> Result<String, CodecError> {
        let file = v2::UnsavedRecord {
            format_version: 2,
            recording_id: unsaved.header.recording_id.as_str().to_owned(),
            library_id: unsaved.header.library_id,
            planned_id: unsaved.header.planned_id,
            record: completed_workout::v2::CompletedWorkout::try_from(&unsaved.record)?,
        };
        Ok(serde_json::to_string_pretty(&file)?)
    }

    fn decode(version: u32, json: &str) -> Result<UnsavedRecord, CodecError> {
        match version {
            1 => {
                let file: v1::UnsavedRecord = serde_json::from_str(json)?;
                Ok(unsaved(
                    file.recording_id,
                    file.library_id,
                    file.planned_id,
                    file.record.try_into()?,
                ))
            }
            2 => {
                let file: v2::UnsavedRecord = serde_json::from_str(json)?;
                Ok(unsaved(
                    file.recording_id,
                    file.library_id,
                    file.planned_id,
                    file.record.try_into()?,
                ))
            }
            unknown => Err(CodecError::UnknownVersion(unknown)),
        }
    }
}

impl UnsavedRecordCodec {
    /** The `format_version` of a file, of any version */
    pub(crate) fn version(json: &str) -> Result<u32, CodecError> {
        #[derive(Deserialize)]
        struct Versioned {
            format_version: u32,
        }
        Ok(serde_json::from_str::<Versioned>(json)?.format_version)
    }
}

/** The header's name and start are the record's. */
fn unsaved(
    recording_id: String,
    library_id: Option<i64>,
    planned_id: Option<i64>,
    record: WorkoutRecord,
) -> UnsavedRecord {
    UnsavedRecord {
        header: JournalHeader {
            recording_id: RecordingId::from_stored(recording_id),
            library_id,
            planned_id,
            workout_name: record.recording.workout.name.clone(),
            started_at: record.recording.started_at,
        },
        record,
    }
}

/**
 * Frozen from the first release on. Every name is spelled out, and
 * `tests/fixtures/unsaved_record.v1.json` must keep decoding. A change is a `v2`.
 */
pub(crate) mod v1 {
    use serde::{Deserialize, Serialize};

    use super::completed_workout;

    /** The workout name and start are the record's. */
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct UnsavedRecord {
        /** Always 1 */
        #[serde(rename = "format_version")]
        pub format_version: u32,
        #[serde(rename = "recording_id")]
        pub recording_id: String,
        #[serde(rename = "library_id")]
        pub library_id: Option<i64>,
        #[serde(rename = "planned_id")]
        pub planned_id: Option<i64>,
        #[serde(rename = "record")]
        pub record: completed_workout::v1::CompletedWorkout,
    }
}

/**
 * v1 with the completed workout's v2, which has the skips. Frozen, like v1, with
 * `tests/fixtures/unsaved_record.v2.json`. A change is a `v3`.
 */
pub(crate) mod v2 {
    use serde::{Deserialize, Serialize};

    use super::completed_workout;

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct UnsavedRecord {
        /** Always 2 */
        #[serde(rename = "format_version")]
        pub format_version: u32,
        #[serde(rename = "recording_id")]
        pub recording_id: String,
        #[serde(rename = "library_id")]
        pub library_id: Option<i64>,
        #[serde(rename = "planned_id")]
        pub planned_id: Option<i64>,
        #[serde(rename = "record")]
        pub record: completed_workout::v2::CompletedWorkout,
    }
}

#[cfg(test)]
mod tests {
    use fiets_workout::{
        record::{
            Measurement, RecordBuilder, RecordEnd, RecordingEvent, RecordingStart,
            TrainerMeasurement,
        },
        runner::WorkoutEvent,
        workout_parser::{Block, Workout},
    };

    use super::*;

    const GOLDEN_V1: &str = include_str!("../../tests/fixtures/unsaved_record.v1.json");
    const GOLDEN_V2: &str = include_str!("../../tests/fixtures/unsaved_record.v2.json");

    #[test]
    fn the_v1_golden_file_decodes() {
        let version = UnsavedRecordCodec::version(GOLDEN_V1).unwrap();

        assert_eq!(version, 1);
        assert_eq!(
            UnsavedRecordCodec::decode(version, GOLDEN_V1).unwrap(),
            golden_unsaved(false)
        );
    }

    #[test]
    fn the_v2_golden_file_decodes() {
        let version = UnsavedRecordCodec::version(GOLDEN_V2).unwrap();

        assert_eq!(version, 2);
        assert_eq!(
            UnsavedRecordCodec::decode(version, GOLDEN_V2).unwrap(),
            golden_unsaved(true)
        );
    }

    #[test]
    fn encodes_as_the_golden_file() {
        let encoded = UnsavedRecordCodec::encode(&golden_unsaved(true)).unwrap();

        assert_eq!(
            UnsavedRecordCodec::CURRENT,
            2,
            "compare with the current version's golden file"
        );
        assert_eq!(json(&encoded), json(GOLDEN_V2));
    }

    #[test]
    fn a_newer_version_is_read_but_refused() {
        let mut newer = json(GOLDEN_V2);
        newer["format_version"] = serde_json::json!(3);
        newer["something_new"] = serde_json::json!(true);
        let newer = newer.to_string();

        let version = UnsavedRecordCodec::version(&newer).unwrap();

        assert_eq!(version, 3);
        assert!(matches!(
            UnsavedRecordCodec::decode(version, &newer),
            Err(CodecError::UnknownVersion(3))
        ));
    }

    fn golden_unsaved(with_a_skip: bool) -> UnsavedRecord {
        let mut builder = RecordBuilder::new(RecordingStart {
            workout: Workout {
                name: "Sweet spot".into(),
                blocks: vec![Block::FreeRide {
                    duration_ms: 60_000,
                    cadence: None,
                }],
                cues: vec![],
            },
            ftp_w: 250,
            started_at: 1_761_475_200_000,
        });
        builder.apply(
            1_000,
            &RecordingEvent::Measurement(Measurement::Trainer(TrainerMeasurement {
                power_w: Some(150),
                ..TrainerMeasurement::default()
            })),
        );
        if with_a_skip {
            builder.apply(
                1_500,
                &RecordingEvent::Workout(WorkoutEvent::Skipped { to_ms: 60_000 }),
            );
        }
        UnsavedRecord {
            header: JournalHeader {
                recording_id: RecordingId::from_stored(
                    "7f0c2a52-8a51-4c5e-9d3b-2f6d1e0b9a41".into(),
                ),
                library_id: Some(4),
                planned_id: Some(2),
                workout_name: "Sweet spot".into(),
                started_at: 1_761_475_200_000,
            },
            record: builder.finish(RecordEnd::Stopped, 2_000),
        }
    }

    fn json(text: &str) -> serde_json::Value {
        serde_json::from_str(text).unwrap()
    }
}
