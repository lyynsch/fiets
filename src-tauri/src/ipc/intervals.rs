use serde::Serialize;

use crate::app::intervals::{IntervalsAccountStatus, IntervalsStatus};

/**
 * The connection to intervals.icu. `IntervalsStatus` in src/profile/intervals.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntervalsStatusDto {
    /** Whether this build can connect at all */
    pub configured: bool,
    /** The account Fiets is connected to, null if none */
    pub account: Option<IntervalsAccountDto>,
    /** Waiting for the rider to sign in in the browser */
    pub connecting: bool,
    pub syncing: bool,
    /** Unix ms, the last plan sync that went through */
    pub last_sync_at: Option<i64>,
    /** What went wrong last, until something goes through */
    pub error: Option<String>,
    /** intervals.icu no longer accepts Fiets's access: connect again */
    pub needs_reconnect: bool,
    /** Planned rides on intervals.icu that Fiets can't run */
    pub not_runnable: usize,
    /**
     * While not connected here: the athlete the plans are linked to (connected on another
     * device that syncs, or here before), null if none
     */
    pub linked_athlete: Option<String>,
    /** Changes whenever the plans or the rides' uploads changed: read them again */
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntervalsAccountDto {
    pub athlete_id: String,
    pub athlete_name: Option<String>,
}

impl From<&IntervalsStatus> for IntervalsStatusDto {
    fn from(status: &IntervalsStatus) -> IntervalsStatusDto {
        IntervalsStatusDto {
            configured: status.configured,
            account: status.account.as_ref().map(IntervalsAccountDto::from),
            connecting: status.connecting,
            syncing: status.syncing,
            last_sync_at: status.last_sync_at,
            error: status.error.clone(),
            needs_reconnect: status.needs_reconnect,
            not_runnable: status.not_runnable,
            linked_athlete: status.linked_athlete.clone(),
            revision: status.revision,
        }
    }
}

impl From<&IntervalsAccountStatus> for IntervalsAccountDto {
    fn from(account: &IntervalsAccountStatus) -> IntervalsAccountDto {
        IntervalsAccountDto {
            athlete_id: account.athlete_id.clone(),
            athlete_name: account.athlete_name.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_is_camel_case() {
        let status = IntervalsStatusDto::from(&IntervalsStatus {
            configured: true,
            account: Some(IntervalsAccountStatus {
                athlete_id: "i1".into(),
                athlete_name: Some("Lyn".into()),
            }),
            connecting: false,
            syncing: true,
            last_sync_at: Some(1_000),
            error: Some("offline".into()),
            needs_reconnect: false,
            not_runnable: 2,
            linked_athlete: None,
            revision: 7,
        });

        assert_eq!(
            serde_json::to_value(status).unwrap(),
            serde_json::json!({
                "configured": true,
                "account": { "athleteId": "i1", "athleteName": "Lyn" },
                "connecting": false,
                "syncing": true,
                "lastSyncAt": 1_000,
                "error": "offline",
                "needsReconnect": false,
                "notRunnable": 2,
                "linkedAthlete": null,
                "revision": 7,
            })
        );
    }
}
