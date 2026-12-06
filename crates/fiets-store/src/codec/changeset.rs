use serde::Deserialize;

use crate::error::CodecError;
use crate::sync::{Change, ChangeSet, ChangeSetKind};

/**
 * A sync file in the rider's cloud storage: one device's changes, or its snapshot. Devices
 * running different Fiets versions read each other's files, so the file carries its version
 * as `format_version`, and a newer one is refused, never half read.
 */
pub(crate) struct ChangeSetCodec;

impl ChangeSetCodec {
    pub(crate) const CURRENT: u32 = 1;

    pub(crate) fn encode(set: &ChangeSet) -> Result<String, CodecError> {
        let file = v1::ChangeSet {
            format_version: Self::CURRENT,
            site: set.site.clone(),
            seq: set.seq,
            kind: match set.kind {
                ChangeSetKind::Changes => v1::Kind::Changes,
                ChangeSetKind::Snapshot => v1::Kind::Snapshot,
            },
            created_at: set.created_at,
            changes: set
                .changes
                .iter()
                .map(v1::Change::try_from)
                .collect::<Result<_, _>>()?,
        };
        Ok(serde_json::to_string(&file)?)
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<ChangeSet, CodecError> {
        #[derive(Deserialize)]
        struct Version {
            #[serde(rename = "format_version")]
            format_version: u32,
        }
        let Version { format_version } = serde_json::from_slice(bytes)?;
        match format_version {
            1 => {
                let file: v1::ChangeSet = serde_json::from_slice(bytes)?;
                Ok(ChangeSet {
                    site: file.site,
                    seq: file.seq,
                    kind: match file.kind {
                        v1::Kind::Changes => ChangeSetKind::Changes,
                        v1::Kind::Snapshot => ChangeSetKind::Snapshot,
                    },
                    created_at: file.created_at,
                    changes: file.changes.into_iter().map(Change::from).collect(),
                })
            }
            unknown => Err(CodecError::UnknownVersion(unknown)),
        }
    }
}

impl TryFrom<&Change> for v1::Change {
    type Error = CodecError;

    fn try_from(change: &Change) -> Result<v1::Change, CodecError> {
        Ok(v1::Change {
            entity: change.entity.clone(),
            key: change.key.clone(),
            field: change.field.clone(),
            value: change
                .value
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?,
            version: change.version,
            site: change.site.clone(),
        })
    }
}

impl From<v1::Change> for Change {
    fn from(change: v1::Change) -> Change {
        Change {
            entity: change.entity,
            key: change.key,
            field: change.field,
            value: change.value.map(|value| value.to_string()),
            version: change.version,
            site: change.site,
        }
    }
}

/**
 * Frozen from the first release on. Every name is spelled out, and
 * `tests/fixtures/changeset.v1.json` must keep decoding. A change is a `v2`.
 */
pub(crate) mod v1 {
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct ChangeSet {
        #[serde(rename = "format_version")]
        pub format_version: u32,
        #[serde(rename = "site")]
        pub site: String,
        #[serde(rename = "seq")]
        pub seq: u64,
        #[serde(rename = "kind")]
        pub kind: Kind,
        #[serde(rename = "created_at")]
        pub created_at: i64,
        #[serde(rename = "changes")]
        pub changes: Vec<Change>,
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub(crate) enum Kind {
        #[serde(rename = "changes")]
        Changes,
        #[serde(rename = "snapshot")]
        Snapshot,
    }

    /** One field: `value` is the group's values as a JSON array, null for the row's existence */
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Change {
        #[serde(rename = "entity")]
        pub entity: String,
        #[serde(rename = "key")]
        pub key: String,
        #[serde(rename = "field")]
        pub field: String,
        #[serde(rename = "value")]
        pub value: Option<serde_json::Value>,
        #[serde(rename = "version")]
        pub version: i64,
        #[serde(rename = "site")]
        pub site: String,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOLDEN_V1: &str = include_str!("../../tests/fixtures/changeset.v1.json");

    #[test]
    fn the_v1_golden_file_decodes() {
        assert_eq!(
            ChangeSetCodec::decode(GOLDEN_V1.as_bytes()).unwrap(),
            golden()
        );
    }

    #[test]
    fn encodes_as_the_golden_file() {
        let encoded: serde_json::Value =
            serde_json::from_str(&ChangeSetCodec::encode(&golden()).unwrap()).unwrap();
        let file: serde_json::Value = serde_json::from_str(GOLDEN_V1).unwrap();
        assert_eq!(
            encoded, file,
            "compare with the current version's golden file"
        );
    }

    #[test]
    fn a_newer_version_is_refused() {
        let error =
            ChangeSetCodec::decode(br#"{"format_version": 2, "whatever": []}"#).unwrap_err();

        assert!(matches!(error, CodecError::UnknownVersion(2)), "{error}");
    }

    fn golden() -> ChangeSet {
        ChangeSet {
            site: "a1".into(),
            seq: 3,
            kind: ChangeSetKind::Changes,
            created_at: 1_765_000_000_000,
            changes: vec![
                Change {
                    entity: "workout".into(),
                    key: "file:abc".into(),
                    field: String::new(),
                    value: None,
                    version: 1,
                    site: "a1".into(),
                },
                Change {
                    entity: "workout".into(),
                    key: "file:abc".into(),
                    field: "blocks".into(),
                    value: Some(r#"[1,"[]",0]"#.into()),
                    version: 2,
                    site: "b2".into(),
                },
                Change {
                    entity: "plan".into(),
                    key: "p1".into(),
                    field: "note".into(),
                    value: Some("[null]".into()),
                    version: 1,
                    site: "a1".into(),
                },
            ],
        }
    }
}
