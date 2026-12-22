//! What Fiets keeps for intervals.icu: the account, each plan's link to its event and the state
//! they last agreed on, the events of plans deleted in Fiets, and the rides to upload.

use fiets_workout::record::WorkoutRecord;
use fiets_workout::workout_parser::{fitting_cues, Block, Cue, Workout};
use rusqlite::{params, OptionalExtension, Row, Transaction};

use crate::codec::block::{BlocksCodec, StoredBlocks};
use crate::codec::completed_workout::CompletedWorkoutCodec;
use crate::codec::Codec;
use crate::completed_workouts::recorded_here;
use crate::database::{unix_ms_now, Database};
use crate::error::StoreError;
use crate::planned_workouts::{remove_unused_plan_workouts, PlannedWorkoutId};
use crate::retry::RetryPolicy;
use crate::workout_history::{CompletedWorkoutId, PerceivedEffort, UploadStatus};
use crate::workout_library::{decode_cues, encode_cues, WorkoutId};

/**
 * Whether plan `p`'s link is to an event of the account's athlete. A link made for another
 * athlete (merged from a device that hadn't heard of the change yet) counts as none: that
 * athlete's events can't be reached with this account's token.
 */
const OWN_LINK: &str = "(p.intervals_athlete_id IS NULL
  OR p.intervals_athlete_id = (SELECT athlete_id FROM intervals_account))";

/**
 * intervals.icu's side of the database. The token isn't here: the app keeps it in the OS
 * keychain.
 */
#[derive(Clone)]
pub struct IntervalsLinks {
    database: Database,
}

/**
 * The intervals.icu account Fiets was connected to.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntervalsAccount {
    pub athlete_id: String,
    pub athlete_name: Option<String>,
    /** False once the rider disconnected; the plans keep their links for the same athlete */
    pub connected: bool,
    /** Unix ms: rides started since are uploaded */
    pub connected_at: i64,
    /** Unix ms, the last sync that went through */
    pub last_sync_at: Option<i64>,
}

/**
 * A plan, as the sync needs it.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct SyncPlan {
    pub id: PlannedWorkoutId,
    /** What its event is created under on intervals.icu */
    pub plan_key: String,
    /** Unix ms */
    pub planned_for: i64,
    pub event_id: Option<i64>,
    /** What the plan and its event last agreed on, None if they never did */
    pub synced: Option<SyncedState>,
    /** None once its library workout is deleted, or if it can't be read */
    pub workout: Option<PlanWorkout>,
    /**
     * Made on another of the rider's devices within `HOLD_BACK`, while syncing: that device
     * creates its event, and this one would make a second before the link reaches it. Later
     * any device may, should the one that made it not be connected to intervals.icu.
     */
    pub held_back: bool,
}

/** How long a plan made on another device is left to it to put on intervals.icu, in ms */
pub const HOLD_BACK_MS: i64 = 60 * 60 * 1000;

/**
 * What a plan and its event last agreed on.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncedState {
    /** Unix ms */
    pub planned_for: i64,
    /** The fingerprint of the workout's name and .zwo */
    pub content: String,
    /** The event's `updated` */
    pub updated: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanWorkout {
    pub id: WorkoutId,
    pub name: String,
    pub blocks: Vec<Block>,
    pub cues: Vec<Cue>,
}

/**
 * What a pulled event does to the plan's workout.
 */
#[derive(Debug, Clone, PartialEq)]
pub enum PulledWorkout {
    /** The plan keeps the one it has: the same targets, or one Fiets can't run */
    Keep,
    /** The plan gets its own copy of the event's, outside the library */
    Replace(Workout),
}

/**
 * A completed workout whose turn to upload it is.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct DueUpload {
    pub id: CompletedWorkoutId,
    pub recording_id: String,
    /** The workout's name, None once it is deleted */
    pub workout_name: Option<String>,
    /** The event of the plan it was ridden for */
    pub event_id: Option<i64>,
    /** The ride, or why it can't be read */
    pub record: Result<WorkoutRecord, String>,
    /** The attempts before this one */
    pub attempts: u32,
}

/**
 * An uploaded ride whose perceived effort intervals.icu doesn't have yet: rated after the
 * upload, or rated again since.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueEffort {
    pub id: CompletedWorkoutId,
    /** intervals.icu's activity */
    pub activity_id: String,
    pub effort: PerceivedEffort,
}

impl IntervalsLinks {
    pub(crate) fn new(database: Database) -> IntervalsLinks {
        IntervalsLinks { database }
    }

    pub async fn account(&self) -> Result<Option<IntervalsAccount>, StoreError> {
        self.database.read(RetryPolicy::Interactive, account).await
    }

    /**
     * Remembers the account Fiets is now connected to. Another athlete than before finds no
     * links: the plans are unlinked, and the deletes and uploads for the previous one dropped.
     */
    pub async fn connect(
        &self,
        athlete_id: &str,
        athlete_name: Option<&str>,
    ) -> Result<IntervalsAccount, StoreError> {
        let athlete_id = athlete_id.to_owned();
        let athlete_name = athlete_name.map(str::to_owned);
        let now = unix_ms_now();
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                let previous = account(tx)?;
                if previous.is_some_and(|account| account.athlete_id != athlete_id) {
                    tx.execute_batch(
                        "UPDATE planned_workouts SET intervals_event_id = NULL,
                           synced_planned_for = NULL, synced_content = NULL,
                           synced_updated = NULL, intervals_athlete_id = NULL;
                         DELETE FROM intervals_deleted_events;
                         DELETE FROM intervals_uploads WHERE status != 'uploaded';",
                    )?;
                }
                tx.execute(
                    "INSERT INTO intervals_account
                       (id, athlete_id, athlete_name, connected, connected_at)
                     VALUES (1, ?1, ?2, 1, ?3)
                     ON CONFLICT (id) DO UPDATE SET
                       last_sync_at = CASE WHEN athlete_id = excluded.athlete_id
                                           THEN last_sync_at END,
                       athlete_id = excluded.athlete_id,
                       athlete_name = excluded.athlete_name,
                       connected = 1,
                       connected_at = excluded.connected_at",
                    params![athlete_id, athlete_name, now],
                )?;
                account(tx)?.ok_or(StoreError::IntervalsNotConnected)
            })
            .await
    }

    /** How many plans are linked to an event of the account's */
    pub async fn linked_plans(&self) -> Result<usize, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, |tx| {
                let count: i64 = tx.query_row(
                    &format!(
                        "SELECT count(*) FROM planned_workouts p
                         WHERE p.intervals_event_id IS NOT NULL AND {OWN_LINK}"
                    ),
                    [],
                    |row| row.get(0),
                )?;
                Ok(usize::try_from(count).unwrap_or(0))
            })
            .await
    }

    /**
     * Forgets that Fiets is connected. The links stay, for when the same athlete connects
     * again; uploads still waiting wait for that too.
     */
    pub async fn disconnect(&self) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Interactive, |tx| {
                tx.execute("UPDATE intervals_account SET connected = 0", [])?;
                Ok(())
            })
            .await
    }

    pub async fn set_last_sync(&self, at: i64) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Background, move |tx| {
                tx.execute("UPDATE intervals_account SET last_sync_at = ?1", [at])?;
                Ok(())
            })
            .await
    }

    /**
     * The plans the sync looks at: those from `from` up to `to` (unix ms, `to` excluded), and
     * those linked to `events` or moved since they last agreed with theirs, wherever they are
     * now.
     */
    pub async fn plans(
        &self,
        from: i64,
        to: i64,
        events: Vec<i64>,
    ) -> Result<Vec<SyncPlan>, StoreError> {
        let held_since = unix_ms_now().saturating_sub(HOLD_BACK_MS);
        self.database
            .read(RetryPolicy::Background, move |tx| {
                let events = format!(
                    "[{}]",
                    events
                        .iter()
                        .map(i64::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                );
                let mut statement = tx.prepare(&format!(
                    "SELECT p.id, p.plan_key, p.planned_for,
                       CASE WHEN {OWN_LINK} THEN p.intervals_event_id END,
                       CASE WHEN {OWN_LINK} THEN p.synced_planned_for END,
                       CASE WHEN {OWN_LINK} THEN p.synced_content END,
                       CASE WHEN {OWN_LINK} THEN p.synced_updated END,
                       w.id, w.name, w.format_version, w.blocks,
                       w.cues_format_version, w.cues,
                       EXISTS (SELECT 1 FROM sync_account) AND p.created_at >= ?4
                         AND EXISTS (SELECT 1 FROM sync_clock k
                                     WHERE k.entity = 'plan' AND k.row_key = p.plan_key
                                       AND k.field = ''
                                       AND k.site_id != (SELECT site_id FROM sync_state))
                     FROM planned_workouts p LEFT JOIN workouts w ON w.id = p.workout_id
                     WHERE (p.planned_for >= ?1 AND p.planned_for < ?2)
                        OR (p.intervals_event_id IN (SELECT value FROM json_each(?3))
                            AND {OWN_LINK})
                        OR (p.intervals_event_id IS NOT NULL AND {OWN_LINK}
                            AND p.planned_for IS NOT p.synced_planned_for)
                     ORDER BY p.planned_for, p.id",
                ))?;
                let plans = statement
                    .query_map(params![from, to, events, held_since], sync_plan_from_row)?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(plans)
            })
            .await
    }

    /**
     * Links the plan to its event, with what they now agree on.
     */
    pub async fn set_synced(
        &self,
        plan: PlannedWorkoutId,
        event_id: i64,
        synced: SyncedState,
    ) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Background, move |tx| {
                tx.execute(
                    "UPDATE planned_workouts SET intervals_event_id = ?1,
                       synced_planned_for = ?2, synced_content = ?3, synced_updated = ?4,
                       intervals_athlete_id = (SELECT athlete_id FROM intervals_account)
                     WHERE id = ?5",
                    params![
                        event_id,
                        synced.planned_for,
                        synced.content,
                        synced.updated,
                        plan.0
                    ],
                )?;
                Ok(())
            })
            .await
    }

    /**
     * Makes the plan (a new one for None) what the event is: its day and, unless kept, its
     * workout, then links them. The event's plan is found by its link too, so a repeated call
     * changes it again instead of adding a second one.
     */
    pub async fn pull(
        &self,
        plan: Option<PlannedWorkoutId>,
        event_id: i64,
        planned_for: i64,
        workout: PulledWorkout,
        synced: SyncedState,
    ) -> Result<PlannedWorkoutId, StoreError> {
        let replacement = match &workout {
            PulledWorkout::Keep => None,
            PulledWorkout::Replace(workout) => Some(PlanOwnWorkout {
                name: workout.name.clone(),
                blocks: StoredBlocks::of(&workout.blocks)?,
                duration_ms: i64::try_from(workout.duration_ms()).unwrap_or(i64::MAX),
                cues: encode_cues(&fitting_cues(&workout.blocks, workout.cues.clone()))?,
            }),
        };
        let now = unix_ms_now();
        self.database
            .write(RetryPolicy::Background, move |tx| {
                let existing = match plan {
                    Some(plan) => Some(plan.0),
                    None => tx
                        .query_row(
                            "SELECT id FROM planned_workouts WHERE intervals_event_id = ?1",
                            [event_id],
                            |row| row.get(0),
                        )
                        .optional()?,
                };
                let workout_id = match &replacement {
                    Some(own) => Some(plan_workout(
                        tx,
                        &format!("intervals:{event_id}:{}", synced.content),
                        own,
                        now,
                    )?),
                    None => None,
                };
                let id = match existing {
                    Some(id) => {
                        tx.execute(
                            "UPDATE planned_workouts SET planned_for = ?1,
                               workout_id = coalesce(?2, workout_id)
                             WHERE id = ?3",
                            params![planned_for, workout_id, id],
                        )?;
                        id
                    }
                    None => {
                        let key = format!("intervals-{event_id}");
                        tx.execute(
                            "INSERT INTO planned_workouts
                               (plan_key, planned_for, workout_id, created_at)
                             VALUES (?1, ?2, ?3, ?4)
                             ON CONFLICT (plan_key) DO UPDATE SET
                               planned_for = excluded.planned_for,
                               workout_id = coalesce(excluded.workout_id, workout_id)",
                            params![key, planned_for, workout_id, now],
                        )?;
                        tx.query_row(
                            "SELECT id FROM planned_workouts WHERE plan_key = ?1",
                            [key],
                            |row| row.get(0),
                        )?
                    }
                };
                tx.execute(
                    "UPDATE planned_workouts SET intervals_event_id = ?1,
                       synced_planned_for = ?2, synced_content = ?3, synced_updated = ?4,
                       intervals_athlete_id = (SELECT athlete_id FROM intervals_account)
                     WHERE id = ?5",
                    params![event_id, planned_for, synced.content, synced.updated, id],
                )?;
                remove_unused_plan_workouts(tx)?;
                Ok(PlannedWorkoutId(id))
            })
            .await
    }

    /**
     * Deletes a plan whose event was deleted on intervals.icu. Its rides stay in the history.
     */
    pub async fn delete_pulled(&self, plan: PlannedWorkoutId) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Background, move |tx| {
                tx.execute("DELETE FROM planned_workouts WHERE id = ?1", [plan.0])?;
                remove_unused_plan_workouts(tx)?;
                Ok(())
            })
            .await
    }

    /**
     * The events of plans deleted in Fiets, to delete on intervals.icu. Those of another
     * athlete than the account's are dropped: this account can't delete them.
     */
    pub async fn deleted_events(&self) -> Result<Vec<i64>, StoreError> {
        self.database
            .write(RetryPolicy::Background, |tx| {
                tx.execute(
                    "DELETE FROM intervals_deleted_events
                     WHERE athlete_id IS NOT (SELECT athlete_id FROM intervals_account)
                       AND athlete_id IS NOT NULL",
                    [],
                )?;
                let mut statement =
                    tx.prepare("SELECT event_id FROM intervals_deleted_events ORDER BY event_id")?;
                let ids = statement.query_map([], |row| row.get(0))?;
                Ok(ids.collect::<Result<Vec<_>, _>>()?)
            })
            .await
    }

    /** The event is deleted on intervals.icu too */
    pub async fn forget_deleted_event(&self, event_id: i64) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Background, move |tx| {
                tx.execute(
                    "DELETE FROM intervals_deleted_events WHERE event_id = ?1",
                    [event_id],
                )?;
                Ok(())
            })
            .await
    }

    /**
     * Queues the completed workouts started since Fiets was connected that aren't queued yet.
     * Nothing while it isn't connected, and never another device's ride (its record isn't
     * here; that device uploads it). They are due from `now`, so a pass that queues them
     * with its own time sends them in the same pass.
     */
    pub async fn queue_new_rides(&self, now: i64) -> Result<usize, StoreError> {
        self.database
            .write(RetryPolicy::Background, move |tx| {
                Ok(tx.execute(
                    "INSERT INTO intervals_uploads
                       (completed_workout_id, status, next_attempt_at, updated_at)
                     SELECT c.id, 'pending', ?1, ?1
                     FROM completed_workouts c JOIN intervals_account a ON a.connected = 1
                     WHERE c.status != 'recording' AND c.recorded_here = 1
                       AND c.started_at >= a.connected_at
                     ON CONFLICT DO NOTHING",
                    [now],
                )?)
            })
            .await
    }

    /**
     * Queues a completed workout the rider asked to upload, now: a new one, or one that
     * failed. One that is uploaded stays so.
     */
    pub async fn request_upload(&self, id: CompletedWorkoutId) -> Result<(), StoreError> {
        let now = unix_ms_now();
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                let inserted = tx.execute(
                    "INSERT INTO intervals_uploads
                       (completed_workout_id, status, next_attempt_at, updated_at)
                     SELECT id, 'pending', ?1, ?1 FROM completed_workouts
                     WHERE id = ?2 AND status != 'recording' AND recorded_here = 1
                     ON CONFLICT (completed_workout_id) DO UPDATE SET
                       status = 'pending', attempts = 0, next_attempt_at = ?1, error = NULL,
                       updated_at = ?1
                     WHERE status != 'uploaded'",
                    params![now, id.0],
                )?;
                if inserted > 0 {
                    return Ok(());
                }
                match recorded_here(tx, id.0)? {
                    Some(true) => Ok(()),
                    Some(false) => Err(StoreError::RecordedElsewhere(id.0)),
                    None => Err(StoreError::CompletedWorkoutNotFound(id.0)),
                }
            })
            .await
    }

    /** The queued uploads due at `now` (unix ms), the longest waiting first */
    pub async fn due_uploads(&self, now: i64, limit: u32) -> Result<Vec<DueUpload>, StoreError> {
        self.database
            .read(RetryPolicy::Background, move |tx| {
                let mut statement = tx.prepare(&format!(
                    "SELECT c.id, c.recording_id, w.name,
                       CASE WHEN {OWN_LINK} THEN p.intervals_event_id END, u.attempts,
                       c.format_version, c.data
                     FROM intervals_uploads u
                     JOIN completed_workouts c ON c.id = u.completed_workout_id
                     LEFT JOIN workouts w ON w.id = c.workout_id
                     LEFT JOIN planned_workouts p ON p.id = c.planned_workout_id
                     WHERE u.status = 'pending' AND u.next_attempt_at <= ?1
                       AND c.data IS NOT NULL
                     ORDER BY u.next_attempt_at, c.id LIMIT ?2",
                ))?;
                let rows = statement
                    .query_map(params![now, limit], |row| {
                        Ok((
                            DueUpload {
                                id: CompletedWorkoutId(row.get(0)?),
                                recording_id: row.get(1)?,
                                workout_name: row.get(2)?,
                                event_id: row.get(3)?,
                                record: Err(String::new()),
                                attempts: row.get(4)?,
                            },
                            row.get::<_, u32>(5)?,
                            row.get::<_, String>(6)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows
                    .into_iter()
                    .map(|(mut due, format_version, data)| {
                        due.record = CompletedWorkoutCodec::decode(format_version, &data)
                            .map_err(|e| e.to_string());
                        due
                    })
                    .collect())
            })
            .await
    }

    /**
     * The uploaded rides whose perceived effort intervals.icu doesn't have yet, at most
     * `limit`. A rating cleared in Fiets isn't one: intervals.icu keeps the last one sent.
     */
    pub async fn due_efforts(&self, limit: u32) -> Result<Vec<DueEffort>, StoreError> {
        self.database
            .read(RetryPolicy::Background, move |tx| {
                let mut statement = tx.prepare(
                    "SELECT c.id, u.activity_id, c.perceived_effort
                     FROM intervals_uploads u
                     JOIN completed_workouts c ON c.id = u.completed_workout_id
                     WHERE u.status = 'uploaded' AND u.activity_id IS NOT NULL
                       AND c.perceived_effort IS NOT NULL
                       AND c.perceived_effort IS NOT u.effort_sent
                     ORDER BY c.id LIMIT ?1",
                )?;
                let rows = statement
                    .query_map([limit], |row| {
                        Ok((
                            CompletedWorkoutId(row.get(0)?),
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows
                    .into_iter()
                    .filter_map(|(id, activity_id, effort)| {
                        Some(DueEffort {
                            id,
                            activity_id,
                            effort: PerceivedEffort::from_column(&effort)?,
                        })
                    })
                    .collect())
            })
            .await
    }

    /**
     * intervals.icu has `effort` for the ride now, or won't take it: it isn't due again until
     * the rider rates the ride otherwise.
     */
    pub async fn set_effort_sent(
        &self,
        id: CompletedWorkoutId,
        effort: PerceivedEffort,
    ) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Background, move |tx| {
                tx.execute(
                    "UPDATE intervals_uploads SET effort_sent = ?1 WHERE completed_workout_id = ?2",
                    params![effort.column(), id.0],
                )?;
                Ok(())
            })
            .await
    }

    pub async fn set_uploaded(
        &self,
        id: CompletedWorkoutId,
        activity_id: Option<String>,
    ) -> Result<(), StoreError> {
        self.set_upload(id, UploadStatus::Uploaded, activity_id, None, None)
            .await
    }

    /**
     * The attempt failed with `error`: tried again at `retry_at` (unix ms), or, for None,
     * failed until the rider asks again.
     */
    pub async fn set_upload_failed(
        &self,
        id: CompletedWorkoutId,
        error: String,
        retry_at: Option<i64>,
    ) -> Result<(), StoreError> {
        let status = match retry_at {
            Some(_) => UploadStatus::Pending,
            None => UploadStatus::Failed,
        };
        self.set_upload(id, status, None, Some(error), retry_at)
            .await
    }

    async fn set_upload(
        &self,
        id: CompletedWorkoutId,
        status: UploadStatus,
        activity_id: Option<String>,
        error: Option<String>,
        retry_at: Option<i64>,
    ) -> Result<(), StoreError> {
        let now = unix_ms_now();
        let counts = status != UploadStatus::Uploaded;
        self.database
            .write(RetryPolicy::Background, move |tx| {
                tx.execute(
                    "UPDATE intervals_uploads SET status = ?1, activity_id = ?2, error = ?3,
                       next_attempt_at = coalesce(?4, next_attempt_at),
                       attempts = attempts + ?5, updated_at = ?6
                     WHERE completed_workout_id = ?7",
                    params![
                        status.column(),
                        activity_id,
                        error,
                        retry_at,
                        i64::from(counts),
                        now,
                        id.0
                    ],
                )?;
                Ok(())
            })
            .await
    }
}

fn account(tx: &Transaction<'_>) -> Result<Option<IntervalsAccount>, StoreError> {
    Ok(tx
        .query_row(
            "SELECT athlete_id, athlete_name, connected, connected_at, last_sync_at
             FROM intervals_account WHERE id = 1",
            [],
            |row| {
                Ok(IntervalsAccount {
                    athlete_id: row.get(0)?,
                    athlete_name: row.get(1)?,
                    connected: row.get(2)?,
                    connected_at: row.get(3)?,
                    last_sync_at: row.get(4)?,
                })
            },
        )
        .optional()?)
}

/** A pulled event's workout, encoded for its row */
struct PlanOwnWorkout {
    name: String,
    blocks: StoredBlocks,
    duration_ms: i64,
    /** `cues_format_version` and `cues` */
    cues: (Option<u32>, Option<String>),
}

/**
 * The plan-only workout with this key, added unless it is there: a repeated pull finds it.
 */
fn plan_workout(
    tx: &Transaction<'_>,
    key: &str,
    own: &PlanOwnWorkout,
    now: i64,
) -> Result<i64, StoreError> {
    tx.execute(
        "INSERT INTO workouts
           (name, created_key, format_version, blocks, duration_ms, imported_at, plan_only,
            cues_format_version, cues)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?8)
         ON CONFLICT (created_key) DO NOTHING",
        params![
            own.name,
            key,
            own.blocks.version,
            own.blocks.json,
            own.duration_ms,
            now,
            own.cues.0,
            own.cues.1
        ],
    )?;
    Ok(tx.query_row(
        "SELECT id FROM workouts WHERE created_key = ?1",
        [key],
        |row| row.get(0),
    )?)
}

fn sync_plan_from_row(row: &Row<'_>) -> rusqlite::Result<SyncPlan> {
    let synced_planned_for: Option<i64> = row.get(4)?;
    let synced = match synced_planned_for {
        Some(planned_for) => Some(SyncedState {
            planned_for,
            content: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
            updated: row.get(6)?,
        }),
        None => None,
    };
    let workout = match row.get::<_, Option<i64>>(7)? {
        Some(id) => {
            let format_version: u32 = row.get(9)?;
            let blocks: String = row.get(10)?;
            // A workout a newer Fiets stored can't be put on intervals.icu, nor compared.
            let cues = decode_cues(row.get(11)?, row.get(12)?).ok();
            BlocksCodec::decode(format_version, &blocks)
                .ok()
                .zip(cues)
                .map(|(blocks, cues)| PlanWorkout {
                    id: WorkoutId(id),
                    name: row.get(8).unwrap_or_default(),
                    blocks,
                    cues,
                })
        }
        None => None,
    };
    Ok(SyncPlan {
        id: PlannedWorkoutId(row.get(0)?),
        plan_key: row.get(1)?,
        planned_for: row.get(2)?,
        event_id: row.get(3)?,
        synced,
        workout,
        held_back: row.get(13)?,
    })
}

#[cfg(test)]
mod tests {
    use fiets_workout::record::RecordEnd;

    use super::*;
    use crate::test_support::*;
    use crate::workout_history::UploadState;
    use crate::Store;

    // Real SQLite in a temp dir, in real time (see database.rs).

    const DAY: i64 = 86_400_000;

    #[tokio::test]
    async fn connecting_remembers_the_account_and_disconnecting_keeps_it() {
        let (_dir, store) = store();
        assert_eq!(store.intervals.account().await.unwrap(), None);

        let account = store.intervals.connect("i1", Some("Lyn")).await.unwrap();
        store.intervals.disconnect().await.unwrap();

        assert!(account.connected);
        assert_eq!(account.athlete_name.as_deref(), Some("Lyn"));
        let after = store.intervals.account().await.unwrap().unwrap();
        assert!(!after.connected);
        assert_eq!(after.athlete_id, "i1");
    }

    #[tokio::test]
    async fn another_athlete_finds_no_links() {
        let (_dir, store) = store();
        store.intervals.connect("i1", None).await.unwrap();
        let plan = pulled(&store, 10, DAY).await;
        let other = linked_plan(&store, 11).await;
        store.plans.delete(other).await.unwrap();

        store.intervals.connect("i1", None).await.unwrap();
        assert_eq!(event_of(&store, plan).await, Some(10), "the same athlete");
        store.intervals.connect("i2", None).await.unwrap();

        assert_eq!(event_of(&store, plan).await, None);
        assert!(store.intervals.deleted_events().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_pulled_event_is_a_plan_with_its_own_workout_outside_the_library() {
        let (_dir, store) = store();

        let plan = pulled(&store, 10, DAY).await;
        let again = pulled(&store, 10, DAY).await;

        assert_eq!(
            plan, again,
            "pulling the same event again changes the same plan"
        );
        let stored = store.plans.get(plan).await.unwrap();
        assert_eq!(stored.workout_name.as_deref(), Some("4x8"));
        assert_eq!(stored.intervals_event_id, Some(10));
        assert!(store.library.list().await.unwrap().is_empty());
        let workout = store.library.get(stored.workout_id.unwrap()).await.unwrap();
        assert_eq!(workout.blocks, blocks(0.9));
    }

    #[tokio::test]
    async fn a_pulled_workout_copied_to_the_library_is_listed_and_the_plan_keeps_its_own() {
        let (_dir, store) = store();
        let plan = pulled(&store, 10, DAY).await;
        let own = store.plans.get(plan).await.unwrap();
        assert!(!own.workout_in_library);
        assert!(store.library.list().await.unwrap().is_empty());

        let copy = store
            .library
            .copy_to_library(own.workout_id.unwrap())
            .await
            .unwrap();

        assert_eq!(copy.name, "4x8");
        assert_eq!(store.library.list().await.unwrap(), vec![copy]);
        assert_eq!(store.plans.get(plan).await.unwrap(), own);
    }

    #[tokio::test]
    async fn pulling_changes_replace_the_workout_and_the_old_one_goes_unless_ridden() {
        let (_dir, store) = store();
        let plan = pulled(&store, 10, DAY).await;
        let first = store.plans.get(plan).await.unwrap().workout_id.unwrap();

        store
            .intervals
            .pull(
                Some(plan),
                10,
                2 * DAY,
                PulledWorkout::Replace(Workout {
                    name: "5x8".into(),
                    blocks: blocks(1.0),
                    cues: vec![],
                }),
                synced(2 * DAY, "c2"),
            )
            .await
            .unwrap();

        let stored = store.plans.get(plan).await.unwrap();
        assert_eq!(stored.planned_for, 2 * DAY);
        assert_eq!(stored.workout_name.as_deref(), Some("5x8"));
        assert!(matches!(
            store.library.get(first).await,
            Err(StoreError::WorkoutNotFound(_))
        ));
    }

    #[tokio::test]
    async fn keeping_the_workout_moves_only_the_day() {
        let (_dir, store) = store();
        let workout = library_workout(&store, "Sweet spot").await;
        let plan = store.plans.plan(workout, DAY, None).await.unwrap();

        store
            .intervals
            .pull(
                Some(plan.id),
                10,
                3 * DAY,
                PulledWorkout::Keep,
                synced(3 * DAY, "c"),
            )
            .await
            .unwrap();

        let stored = store.plans.get(plan.id).await.unwrap();
        assert_eq!(stored.workout_id, Some(workout));
        assert_eq!(stored.planned_for, 3 * DAY);
    }

    #[tokio::test]
    async fn the_sync_sees_the_plans_in_the_range_linked_to_listed_events_or_moved() {
        let (_dir, store) = store();
        let workout = library_workout(&store, "Sweet spot").await;
        let in_range = store.plans.plan(workout, DAY, None).await.unwrap().id;
        let listed = pulled(&store, 10, 50 * DAY).await;
        let moved = pulled(&store, 11, 2 * DAY).await;
        store.plans.reschedule(moved, 60 * DAY).await.unwrap();
        pulled(&store, 12, 70 * DAY).await;

        let plans = store.intervals.plans(0, 10 * DAY, vec![10]).await.unwrap();

        let ids: Vec<_> = plans.iter().map(|plan| plan.id).collect();
        assert_eq!(ids, [in_range, listed, moved]);
        assert_eq!(plans[0].workout.as_ref().unwrap().name, "Sweet spot");
        assert_eq!(plans[0].synced, None);
        assert_eq!(plans[1].synced, Some(synced(50 * DAY, "c")));
    }

    #[tokio::test]
    async fn deleting_a_linked_plan_leaves_its_event_to_delete() {
        let (_dir, store) = store();
        let plan = pulled(&store, 10, DAY).await;
        let workout = store.plans.get(plan).await.unwrap().workout_id.unwrap();

        store.plans.delete(plan).await.unwrap();

        assert_eq!(store.intervals.deleted_events().await.unwrap(), [10]);
        store.intervals.forget_deleted_event(10).await.unwrap();
        assert!(store.intervals.deleted_events().await.unwrap().is_empty());
        assert!(
            store.library.get(workout).await.is_err(),
            "its own workout went too"
        );
    }

    #[tokio::test]
    async fn a_plan_deleted_on_intervals_leaves_nothing_to_delete() {
        let (_dir, store) = store();
        let plan = pulled(&store, 10, DAY).await;

        store.intervals.delete_pulled(plan).await.unwrap();

        assert!(store.plans.get(plan).await.is_err());
        assert!(store.intervals.deleted_events().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn rides_since_connecting_are_queued_once() {
        let (_dir, store) = store();
        let before = completed(&store, header_at(1_000), RecordEnd::Finished).await;
        assert_eq!(store.intervals.queue_new_rides(unix_ms_now()).await.unwrap(), 0);
        store.intervals.connect("i1", None).await.unwrap();
        let after = completed(&store, header_at(unix_ms_now()), RecordEnd::Finished).await;

        assert_eq!(store.intervals.queue_new_rides(unix_ms_now()).await.unwrap(), 1);
        assert_eq!(store.intervals.queue_new_rides(unix_ms_now()).await.unwrap(), 0);

        let due = store
            .intervals
            .due_uploads(unix_ms_now(), 10)
            .await
            .unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, after);
        assert!(due[0].record.is_ok());
        assert_eq!(upload_of(&store, before).await, None);
    }

    #[tokio::test]
    async fn a_failed_upload_waits_and_an_uploaded_one_shows_in_the_history() {
        let (_dir, store) = store();
        let ride = completed(&store, header_at(1_000), RecordEnd::Finished).await;
        store.intervals.request_upload(ride).await.unwrap();

        store
            .intervals
            .set_upload_failed(ride, "offline".into(), Some(i64::MAX))
            .await
            .unwrap();
        assert!(store
            .intervals
            .due_uploads(unix_ms_now(), 10)
            .await
            .unwrap()
            .is_empty());
        store.intervals.request_upload(ride).await.unwrap();
        let due = store
            .intervals
            .due_uploads(unix_ms_now(), 10)
            .await
            .unwrap();
        assert_eq!(due[0].attempts, 0, "asking again starts over");
        store
            .intervals
            .set_uploaded(ride, Some("i55".into()))
            .await
            .unwrap();
        store.intervals.request_upload(ride).await.unwrap();

        assert_eq!(
            upload_of(&store, ride).await,
            Some(UploadState {
                status: UploadStatus::Uploaded,
                activity_id: Some("i55".into()),
                error: None,
            }),
            "asking again doesn't upload it twice"
        );
    }

    #[tokio::test]
    async fn an_uploaded_ride_s_effort_is_due_until_sent_and_again_once_changed() {
        let (_dir, store) = store();
        let rated = completed(&store, header(None), RecordEnd::Finished).await;
        let unrated = completed(&store, header(None), RecordEnd::Finished).await;
        let not_uploaded = completed(&store, header(None), RecordEnd::Finished).await;
        for ride in [rated, unrated, not_uploaded] {
            store.intervals.request_upload(ride).await.unwrap();
        }
        for ride in [rated, unrated] {
            store
                .intervals
                .set_uploaded(ride, Some(format!("i{}", ride.0)))
                .await
                .unwrap();
        }
        for ride in [rated, not_uploaded] {
            store
                .history
                .set_perceived_effort(ride, Some(PerceivedEffort::Hard))
                .await
                .unwrap();
        }
        let due = || async { store.intervals.due_efforts(10).await.unwrap() };

        assert_eq!(
            due().await,
            [DueEffort {
                id: rated,
                activity_id: format!("i{}", rated.0),
                effort: PerceivedEffort::Hard,
            }]
        );
        store
            .intervals
            .set_effort_sent(rated, PerceivedEffort::Hard)
            .await
            .unwrap();
        assert!(due().await.is_empty(), "sent");

        store
            .history
            .set_perceived_effort(rated, Some(PerceivedEffort::Easy))
            .await
            .unwrap();
        let changed = due().await;
        store
            .history
            .set_perceived_effort(rated, None)
            .await
            .unwrap();
        let cleared = due().await;

        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].effort, PerceivedEffort::Easy);
        assert!(cleared.is_empty(), "a cleared rating isn't sent");
    }

    #[tokio::test]
    async fn uploading_a_ride_that_is_not_there_is_refused() {
        let (_dir, store) = store();

        let error = store
            .intervals
            .request_upload(CompletedWorkoutId(99))
            .await
            .unwrap_err();

        assert!(matches!(error, StoreError::CompletedWorkoutNotFound(99)));
    }

    fn blocks(power: f64) -> Vec<Block> {
        vec![Block::SteadyState {
            duration_ms: 480_000,
            power,
            cadence: None,
        }]
    }

    fn synced(planned_for: i64, content: &str) -> SyncedState {
        SyncedState {
            planned_for,
            content: content.into(),
            updated: Some("u1".into()),
        }
    }

    async fn pulled(store: &Store, event: i64, planned_for: i64) -> PlannedWorkoutId {
        store
            .intervals
            .pull(
                None,
                event,
                planned_for,
                PulledWorkout::Replace(Workout {
                    name: "4x8".into(),
                    blocks: blocks(0.9),
                    cues: vec![],
                }),
                synced(planned_for, "c"),
            )
            .await
            .unwrap()
    }

    async fn linked_plan(store: &Store, event: i64) -> PlannedWorkoutId {
        let workout = library_workout(store, "Sweet spot").await;
        let plan = store.plans.plan(workout, DAY, None).await.unwrap().id;
        store
            .intervals
            .set_synced(plan, event, synced(DAY, "c"))
            .await
            .unwrap();
        plan
    }

    async fn event_of(store: &Store, plan: PlannedWorkoutId) -> Option<i64> {
        store.plans.get(plan).await.unwrap().intervals_event_id
    }

    async fn upload_of(store: &Store, ride: CompletedWorkoutId) -> Option<UploadState> {
        store
            .history
            .list()
            .await
            .unwrap()
            .into_iter()
            .find(|entry| entry.id == ride)
            .and_then(|entry| entry.upload)
    }
}
