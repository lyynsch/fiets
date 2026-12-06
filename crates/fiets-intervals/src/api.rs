//! What Fiets does on intervals.icu, without HTTP: the `IntervalsApi` the app calls and the
//! values it trades. `IntervalsClient` is the real one, `testing::FakeIntervals` the double.

use std::fmt;

use async_trait::async_trait;
use chrono::NaiveDate;
use sha2::{Digest, Sha256};

use crate::error::IntervalsError;

/** An event's id on intervals.icu's calendar */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EventId(pub i64);

/**
 * What lets Fiets act for the rider. Never logged: `Debug` hides it.
 */
#[derive(Clone, PartialEq, Eq)]
pub struct AccessToken(String);

impl AccessToken {
    pub fn new(token: impl Into<String>) -> AccessToken {
        AccessToken(token.into())
    }

    pub fn secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccessToken(..)")
    }
}

/**
 * The rider's intervals.icu account.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Athlete {
    /** Such as "i12345" */
    pub id: String,
    pub name: Option<String>,
}

/**
 * A planned workout on the rider's calendar, as listed.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedEvent {
    pub id: EventId,
    /** The day it is planned for, in the rider's time zone */
    pub date: NaiveDate,
    pub name: String,
    /** When it last changed on intervals.icu, as it says it; compared, never parsed */
    pub updated: Option<String>,
    /** Fiets's plan key, on the events Fiets created */
    pub external_id: Option<String>,
    /** The sport, such as "Ride" or "VirtualRide" */
    pub sport: Option<String>,
    /** The workout as a .zwo file; None for an event without steps intervals.icu can write so */
    pub zwo: Option<String>,
}

impl PlannedEvent {
    /** Whether the event is a bike ride Fiets can run */
    pub fn is_ride(&self) -> bool {
        matches!(
            self.sport.as_deref(),
            None | Some("Ride" | "VirtualRide" | "GravelRide" | "MountainBikeRide")
        )
    }
}

/**
 * A planned workout Fiets puts on the calendar, or the parts of one it changes. A field that is
 * None stays as it is on an update.
 */
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EventChanges {
    pub date: Option<NaiveDate>,
    pub name: Option<String>,
    /** The workout as a .zwo file */
    pub zwo: Option<String>,
}

/**
 * A ride for the rider's activities.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct ActivityUpload {
    /** The FIT file */
    pub fit: Vec<u8>,
    pub name: String,
    /** Fiets's id of the ride, so intervals.icu knows where it came from */
    pub external_id: String,
    /** The planned workout it was ridden for, which intervals.icu then marks as done */
    pub paired_event: Option<EventId>,
}

/**
 * The activity intervals.icu made of an upload. None if it said it had the file already but
 * not under which id.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadedActivity {
    pub activity_id: Option<String>,
}

/**
 * What Fiets does on the rider's intervals.icu account.
 */
#[async_trait]
pub trait IntervalsApi: Send + Sync {
    /** The workouts planned from `oldest` to `newest`, both included, with their .zwo */
    async fn list_planned(
        &self,
        oldest: NaiveDate,
        newest: NaiveDate,
    ) -> Result<Vec<PlannedEvent>, IntervalsError>;

    /** One planned workout, None if it was deleted */
    async fn get_planned(&self, id: EventId) -> Result<Option<PlannedEvent>, IntervalsError>;

    /**
     * Puts a planned workout on the calendar, or updates the one Fiets put there under the same
     * `key` before: repeating the call can't add it twice. `changes` has every field.
     */
    async fn create_planned(
        &self,
        key: &str,
        changes: &EventChanges,
    ) -> Result<PlannedEvent, IntervalsError>;

    /** Changes what `changes` has of a planned workout */
    async fn update_planned(
        &self,
        id: EventId,
        changes: &EventChanges,
    ) -> Result<PlannedEvent, IntervalsError>;

    /** Removes a planned workout; one that is gone already is fine */
    async fn delete_planned(&self, id: EventId) -> Result<(), IntervalsError>;

    /** Adds a ride to the activities; the same file again is recognized, not added twice */
    async fn upload_activity(
        &self,
        upload: &ActivityUpload,
    ) -> Result<UploadedActivity, IntervalsError>;

    /**
     * Sets how hard the rider found an activity: its RPE, on intervals.icu's scale from 1 (very
     * easy) to 10 (max effort).
     */
    async fn set_activity_rpe(&self, activity_id: &str, rpe: u8) -> Result<(), IntervalsError>;

    /** Ends Fiets's access to the account; a token that no longer works has nothing to end */
    async fn revoke(&self) -> Result<(), IntervalsError>;
}

/**
 * What a planned workout looks like, as one string to compare: its name and its .zwo. Fiets
 * keeps the one last in step with intervals.icu to tell whether it changed since.
 */
pub fn fingerprint(name: &str, zwo: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(name.as_bytes());
    hasher.update([0]);
    hasher.update(zwo.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_never_printed() {
        let token = AccessToken::new("secret");

        assert_eq!(format!("{token:?}"), "AccessToken(..)");
        assert_eq!(token.secret(), "secret");
    }

    #[test]
    fn the_fingerprint_tells_name_and_workout_apart() {
        assert_eq!(fingerprint("a", "b"), fingerprint("a", "b"));
        assert_ne!(fingerprint("a", "b"), fingerprint("a", "c"));
        assert_ne!(fingerprint("ab", ""), fingerprint("a", "b"));
    }
}
