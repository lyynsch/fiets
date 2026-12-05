use fliets_workout::intensity::Intensity;

/**
 * Frozen from the first release on, part of the journal's and the completed workout's v1. A
 * change is a `v2` of those.
 */
pub(crate) mod v1 {
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, Copy, Serialize, Deserialize)]
    #[serde(tag = "kind", content = "value", deny_unknown_fields)]
    pub(crate) enum Intensity {
        #[serde(rename = "offset")]
        Offset(i16),
        #[serde(rename = "percent")]
        Percent(u16),
    }
}

impl From<Intensity> for v1::Intensity {
    fn from(intensity: Intensity) -> v1::Intensity {
        match intensity {
            Intensity::Offset(watts) => v1::Intensity::Offset(watts),
            Intensity::Percent(percent) => v1::Intensity::Percent(percent),
        }
    }
}

impl From<v1::Intensity> for Intensity {
    fn from(intensity: v1::Intensity) -> Intensity {
        match intensity {
            v1::Intensity::Offset(watts) => Intensity::Offset(watts),
            v1::Intensity::Percent(percent) => Intensity::Percent(percent),
        }
    }
}
