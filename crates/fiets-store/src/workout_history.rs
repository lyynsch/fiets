use fiets_workout::record::{RecordEnd, WorkoutRecord};
use fiets_workout::recorder::RecordingId;
use rusqlite::{params, OptionalExtension, Row};

use crate::codec::completed_workout::CompletedWorkoutCodec;
use crate::codec::Codec;
use crate::completed_workouts::recorded_here;
use crate::database::Database;
use crate::error::StoreError;
use crate::planned_workouts::PlannedWorkoutId;
use crate::retry::RetryPolicy;
use crate::workout_library::WorkoutId;

/**
 * The completed workouts, for the history: the list, one with its series, and deleting one.
 * A workout still recording isn't one yet; `WorkoutJournal` records it, and `Recovery` brings
 * back what an earlier app run left behind.
 */
#[derive(Clone)]
pub struct WorkoutHistory {
    database: Database,
}

/** A completed workout's id, the `completed_workouts` row's */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CompletedWorkoutId(pub i64);

#[derive(Debug, Clone, PartialEq)]
pub struct CompletedWorkout {
    pub id: CompletedWorkoutId,
    /** The library workout's name, None once it is deleted */
    pub workout_name: Option<String>,
    pub links: RideLinks,
    /** Its upload to intervals.icu, None if it was never meant to go there */
    pub upload: Option<UploadState>,
    /** How hard the rider found it, None until they say */
    pub perceived_effort: Option<PerceivedEffort>,
    pub record: WorkoutRecord,
}

/**
 * What a completed workout was ridden from: the library workout and the plan, None once
 * deleted (or never there).
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RideLinks {
    pub workout_id: Option<WorkoutId>,
    pub planned_workout_id: Option<PlannedWorkoutId>,
}

/**
 * A completed workout without its series: what the history list shows. Read from the columns
 * alone, so one stored in a format this Fiets can't read still shows up.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    pub id: CompletedWorkoutId,
    /** The library workout's name, None once it is deleted */
    pub workout_name: Option<String>,
    /** Unix ms */
    pub started_at: i64,
    /** Unix ms */
    pub ended_at: i64,
    pub end: RecordEnd,
    pub elapsed_ms: u64,
    pub paused_ms: u64,
    pub links: RideLinks,
    /** Its upload to intervals.icu, None if it was never meant to go there */
    pub upload: Option<UploadState>,
    /** How hard the rider found it, None until they say */
    pub perceived_effort: Option<PerceivedEffort>,
    /**
     * False for another device's ride, synced without its record: listed and counted, but
     * its series are on that device
     */
    pub recorded_here: bool,
}

/**
 * How hard a ride felt to the rider, which they say after it.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerceivedEffort {
    Easy,
    Moderate,
    Hard,
    VeryHard,
}

impl PerceivedEffort {
    /** The `perceived_effort` column's value, which never changes */
    pub(crate) fn column(self) -> &'static str {
        match self {
            PerceivedEffort::Easy => "easy",
            PerceivedEffort::Moderate => "moderate",
            PerceivedEffort::Hard => "hard",
            PerceivedEffort::VeryHard => "very_hard",
        }
    }

    pub(crate) fn from_column(value: &str) -> Option<PerceivedEffort> {
        match value {
            "easy" => Some(PerceivedEffort::Easy),
            "moderate" => Some(PerceivedEffort::Moderate),
            "hard" => Some(PerceivedEffort::Hard),
            "very_hard" => Some(PerceivedEffort::VeryHard),
            _ => None,
        }
    }
}

/**
 * Where a completed workout's upload to intervals.icu stands.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadState {
    pub status: UploadStatus,
    /** intervals.icu's id of the activity, once uploaded (if it said) */
    pub activity_id: Option<String>,
    /** Why the last attempt failed */
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadStatus {
    /** Waiting for its turn, or to try again */
    Pending,
    Uploaded,
    /** intervals.icu refused it; it is tried again only when the rider asks */
    Failed,
}

impl UploadStatus {
    /** The `status` column's value, which never changes */
    pub(crate) fn column(self) -> &'static str {
        match self {
            UploadStatus::Pending => "pending",
            UploadStatus::Uploaded => "uploaded",
            UploadStatus::Failed => "failed",
        }
    }

    pub(crate) fn from_column(value: &str) -> Option<UploadStatus> {
        match value {
            "pending" => Some(UploadStatus::Pending),
            "uploaded" => Some(UploadStatus::Uploaded),
            "failed" => Some(UploadStatus::Failed),
            _ => None,
        }
    }
}

pub(crate) const ENTRY_COLUMNS: &str = "c.id, w.name, c.started_at, c.ended_at, c.status,
     c.elapsed_ms, c.paused_ms, c.workout_id, c.planned_workout_id, u.status, u.activity_id,
     u.error, c.perceived_effort, c.recorded_here";
/**
 * A completed workout `c` with its library workout `w`, if it is still there, and its upload
 * `u`, if it has one
 */
pub(crate) const WITH_WORKOUT: &str =
    "completed_workouts c LEFT JOIN workouts w ON w.id = c.workout_id
     LEFT JOIN intervals_uploads u ON u.completed_workout_id = c.id";
const STORED_COLUMNS: &str = "c.id, w.name, c.workout_id, c.planned_workout_id, c.format_version,
     c.data, u.status, u.activity_id, u.error, c.perceived_effort";

impl WorkoutHistory {
    pub(crate) fn new(database: Database) -> WorkoutHistory {
        WorkoutHistory { database }
    }

    /**
     * Every completed workout, the latest first. A workout still recording isn't one yet.
     */
    pub async fn list(&self) -> Result<Vec<HistoryEntry>, StoreError> {
        self.list_between(None, None).await
    }

    /**
     * The completed workouts started from `from` up to `to` (unix ms, `to` excluded; None: no
     * limit), the latest first.
     */
    pub async fn list_between(
        &self,
        from: Option<i64>,
        to: Option<i64>,
    ) -> Result<Vec<HistoryEntry>, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, move |tx| {
                let mut statement = tx.prepare(&format!(
                    "SELECT {ENTRY_COLUMNS} FROM {WITH_WORKOUT}
                     WHERE c.status != 'recording'
                       AND (?1 IS NULL OR c.started_at >= ?1)
                       AND (?2 IS NULL OR c.started_at < ?2)
                     ORDER BY c.started_at DESC, c.id DESC"
                ))?;
                let entries = statement.query_map([from, to], entry_from_row)?;
                Ok(entries.collect::<Result<Vec<_>, _>>()?)
            })
            .await
    }

    /**
     * The completed workout with its series. One stored by a newer Fiets fails with
     * `StoreError::Codec` and stays as it is.
     */
    pub async fn get(&self, id: CompletedWorkoutId) -> Result<CompletedWorkout, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, move |tx| {
                let row = tx
                    .query_row(
                        &format!(
                            "SELECT {STORED_COLUMNS} FROM {WITH_WORKOUT}
                             WHERE c.id = ?1 AND c.data IS NOT NULL"
                        ),
                        [id.0],
                        stored_from_row,
                    )
                    .optional()?;
                match row {
                    Some(row) => decode(row),
                    None if recorded_here(tx, id.0)? == Some(false) => {
                        Err(StoreError::RecordedElsewhere(id.0))
                    }
                    None => Err(StoreError::CompletedWorkoutNotFound(id.0)),
                }
            })
            .await
    }

    /**
     * Removes a completed workout. Deleting one that is already gone does nothing, and a
     * workout still recording can't be deleted.
     */
    pub async fn delete(&self, id: CompletedWorkoutId) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "DELETE FROM completed_workouts WHERE id = ?1 AND status != 'recording'",
                    [id.0],
                )?;
                Ok(())
            })
            .await
    }

    /**
     * Sets how hard the rider found a completed workout, or clears it with None. A workout
     * still recording or gone is not found.
     */
    pub async fn set_perceived_effort(
        &self,
        id: CompletedWorkoutId,
        effort: Option<PerceivedEffort>,
    ) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                let changed = tx.execute(
                    "UPDATE completed_workouts SET perceived_effort = ?1
                     WHERE id = ?2 AND status != 'recording'",
                    params![effort.map(PerceivedEffort::column), id.0],
                )?;
                if changed == 0 {
                    return Err(StoreError::CompletedWorkoutNotFound(id.0));
                }
                Ok(())
            })
            .await
    }

    /**
     * The completed workout recorded under `recording_id`. None while it is still recording,
     * or if there is none.
     */
    pub async fn find(
        &self,
        recording_id: &RecordingId,
    ) -> Result<Option<CompletedWorkout>, StoreError> {
        let recording_id = recording_id.as_str().to_owned();
        self.database
            .read(RetryPolicy::Interactive, move |tx| {
                let row = tx
                    .query_row(
                        &format!(
                            "SELECT {STORED_COLUMNS} FROM {WITH_WORKOUT}
                             WHERE c.recording_id = ?1 AND c.data IS NOT NULL"
                        ),
                        [&recording_id],
                        stored_from_row,
                    )
                    .optional()?;
                row.map(decode).transpose()
            })
            .await
    }
}

/**
 * `STORED_COLUMNS`: a completed workout's id, its workout's name, links, format, data, upload
 * and perceived effort
 */
type StoredRecord = (
    i64,
    Option<String>,
    RideLinks,
    u32,
    String,
    Option<UploadState>,
    Option<PerceivedEffort>,
);

fn stored_from_row(row: &Row<'_>) -> rusqlite::Result<StoredRecord> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        links_from_row(row, 2)?,
        row.get(4)?,
        row.get(5)?,
        upload_from_row(row, 6)?,
        effort_from_row(row, 9)?,
    ))
}

fn decode(
    (id, workout_name, links, format_version, data, upload, perceived_effort): StoredRecord,
) -> Result<CompletedWorkout, StoreError> {
    Ok(CompletedWorkout {
        id: CompletedWorkoutId(id),
        workout_name,
        links,
        upload,
        perceived_effort,
        record: CompletedWorkoutCodec::decode(format_version, &data)?,
    })
}

/** The workout id at `first`, the plan id after it */
fn links_from_row(row: &Row<'_>, first: usize) -> rusqlite::Result<RideLinks> {
    Ok(RideLinks {
        workout_id: row.get::<_, Option<i64>>(first)?.map(WorkoutId),
        planned_workout_id: row.get::<_, Option<i64>>(first + 1)?.map(PlannedWorkoutId),
    })
}

/** `ENTRY_COLUMNS` of a completed workout: they are all set once it isn't recording. */
pub(crate) fn entry_from_row(row: &Row<'_>) -> rusqlite::Result<HistoryEntry> {
    let status: String = row.get(4)?;
    let end = match status.as_str() {
        "finished" => RecordEnd::Finished,
        "stopped" => RecordEnd::Stopped,
        "recovered" => RecordEnd::Recovered,
        _ => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                4,
                rusqlite::types::Type::Text,
                format!("not a completed workout's status: {status}").into(),
            ))
        }
    };
    Ok(HistoryEntry {
        id: CompletedWorkoutId(row.get(0)?),
        workout_name: row.get(1)?,
        started_at: row.get(2)?,
        ended_at: row.get(3)?,
        end,
        elapsed_ms: u64::try_from(row.get::<_, i64>(5)?).unwrap_or_default(),
        paused_ms: u64::try_from(row.get::<_, i64>(6)?).unwrap_or_default(),
        links: links_from_row(row, 7)?,
        upload: upload_from_row(row, 9)?,
        perceived_effort: effort_from_row(row, 12)?,
        recorded_here: row.get(13)?,
    })
}

/** The perceived effort at `index`; a value this Fiets doesn't know reads as none */
fn effort_from_row(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<PerceivedEffort>> {
    let effort: Option<String> = row.get(index)?;
    Ok(effort.as_deref().and_then(PerceivedEffort::from_column))
}

/** The upload's status at `first`, its activity id and error after it */
fn upload_from_row(row: &Row<'_>, first: usize) -> rusqlite::Result<Option<UploadState>> {
    let status: Option<String> = row.get(first)?;
    Ok(status
        .as_deref()
        .and_then(UploadStatus::from_column)
        .map(|status| UploadState {
            status,
            activity_id: row.get(first + 1).ok().flatten(),
            error: row.get(first + 2).ok().flatten(),
        }))
}

#[cfg(test)]
mod tests {
    use fiets_workout::recorder::{JournalHeader, RecordingJournal as _};
    use fiets_workout::workout_parser::Workout;

    use super::*;
    use crate::test_support::*;

    // Real SQLite in a temp dir, in real time (see database.rs).

    #[tokio::test]
    async fn the_list_has_the_completed_workouts_latest_first_and_not_the_recording_one() {
        let (_dir, store) = store();
        let earlier = completed(&store, header_at(1_000), RecordEnd::Finished).await;
        let later = completed(&store, header_at(2_000), RecordEnd::Stopped).await;
        store.journal.begin(&header_at(3_000)).await.unwrap();

        let list = store.history.list().await.unwrap();

        assert_eq!(
            list.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            [later, earlier]
        );
        assert_eq!(
            list[0],
            HistoryEntry {
                id: later,
                workout_name: None,
                started_at: 2_000,
                ended_at: 1_761_475_203_000,
                end: RecordEnd::Stopped,
                elapsed_ms: 3_000,
                paused_ms: 1_000,
                links: RideLinks::default(),
                upload: None,
                perceived_effort: None,
                recorded_here: true,
            }
        );
    }

    #[tokio::test]
    async fn the_name_is_the_library_workout_s_and_none_once_it_is_deleted() {
        let (_dir, store) = store();
        let workout = Workout {
            name: "Sweet spot".into(),
            blocks: vec![],
            cues: vec![],
        };
        let entry = store.library.import(b"file", &workout).await.unwrap();
        let id = completed(&store, header(Some(entry.id.0)), RecordEnd::Finished).await;
        let names = || async {
            let listed = store.history.list().await.unwrap().remove(0).workout_name;
            let got = store.history.get(id).await.unwrap().workout_name;
            (listed, got)
        };

        store.library.rename(entry.id, "Over-unders").await.unwrap();
        let renamed = names().await;
        store.library.delete(entry.id).await.unwrap();
        let deleted = names().await;

        let over_unders = Some("Over-unders".to_string());
        assert_eq!(renamed, (over_unders.clone(), over_unders));
        assert_eq!(deleted, (None, None));
    }

    #[tokio::test]
    async fn the_list_between_has_the_workouts_started_in_the_range() {
        let (_dir, store) = store();
        let before = completed(&store, header_at(1_000), RecordEnd::Finished).await;
        let first = completed(&store, header_at(2_000), RecordEnd::Finished).await;
        let last = completed(&store, header_at(2_999), RecordEnd::Finished).await;
        let after = completed(&store, header_at(3_000), RecordEnd::Finished).await;
        let ids = |entries: Vec<HistoryEntry>| -> Vec<_> {
            entries.iter().map(|entry| entry.id).collect()
        };

        let between = store.history.list_between(Some(2_000), Some(3_000)).await;
        let from = store.history.list_between(Some(2_999), None).await;
        let to = store.history.list_between(None, Some(2_000)).await;

        assert_eq!(
            ids(between.unwrap()),
            [last, first],
            "from included, to not"
        );
        assert_eq!(ids(from.unwrap()), [after, last]);
        assert_eq!(ids(to.unwrap()), [before]);
    }

    #[tokio::test]
    async fn a_completed_workout_has_its_links() {
        let (_dir, store) = store();
        let workout = Workout {
            name: "Sweet spot".into(),
            blocks: vec![],
            cues: vec![],
        };
        let entry = store.library.import(b"file", &workout).await.unwrap();
        let plan = store.plans.plan(entry.id, 0, None).await.unwrap();
        let header = JournalHeader {
            planned_id: Some(plan.id.0),
            ..header(Some(entry.id.0))
        };
        let id = completed(&store, header, RecordEnd::Finished).await;

        let listed = store.history.list().await.unwrap().remove(0).links;
        let got = store.history.get(id).await.unwrap().links;

        let links = RideLinks {
            workout_id: Some(entry.id),
            planned_workout_id: Some(plan.id),
        };
        assert_eq!((listed, got), (links, links));
    }

    #[tokio::test]
    async fn the_list_reads_the_columns_alone() {
        let (dir, store) = store();
        let id = completed(&store, header(None), RecordEnd::Finished).await;
        connection(&dir)
            .execute("UPDATE completed_workouts SET format_version = 2", [])
            .unwrap();

        let list = store.history.list().await.unwrap();
        let error = store.history.get(id).await.unwrap_err();

        assert_eq!(list.len(), 1, "a newer format still shows up");
        assert!(matches!(error, StoreError::Codec(_)), "{error}");
    }

    #[tokio::test]
    async fn gets_a_completed_workout_with_its_series() {
        let (_dir, store) = store();
        let id = completed(&store, header(None), RecordEnd::Finished).await;

        let found = store.history.get(id).await.unwrap();

        assert_eq!(found.id, id);
        assert_eq!(
            found.record,
            finished(&events(), RecordEnd::Finished, 3_000)
        );
    }

    #[tokio::test]
    async fn a_workout_still_recording_or_gone_is_not_found() {
        let (_dir, store) = store();
        let header = header(None);
        store.journal.begin(&header).await.unwrap();
        let recording = CompletedWorkoutId(row_id(&store, &header).await);

        for id in [recording, CompletedWorkoutId(999)] {
            let error = store.history.get(id).await.unwrap_err();
            assert!(
                matches!(error, StoreError::CompletedWorkoutNotFound(_)),
                "{error}"
            );
            assert!(!error.is_transient());
        }
    }

    #[tokio::test]
    async fn the_perceived_effort_is_set_changed_and_cleared() {
        let (_dir, store) = store();
        let id = completed(&store, header(None), RecordEnd::Finished).await;
        let effort = || async {
            let listed = store
                .history
                .list()
                .await
                .unwrap()
                .remove(0)
                .perceived_effort;
            let got = store.history.get(id).await.unwrap().perceived_effort;
            (listed, got)
        };

        let before = effort().await;
        store
            .history
            .set_perceived_effort(id, Some(PerceivedEffort::Hard))
            .await
            .unwrap();
        let hard = effort().await;
        store
            .history
            .set_perceived_effort(id, Some(PerceivedEffort::VeryHard))
            .await
            .unwrap();
        let very_hard = effort().await;
        store.history.set_perceived_effort(id, None).await.unwrap();
        let cleared = effort().await;

        assert_eq!(before, (None, None));
        let both = |effort| (Some(effort), Some(effort));
        assert_eq!(hard, both(PerceivedEffort::Hard));
        assert_eq!(very_hard, both(PerceivedEffort::VeryHard));
        assert_eq!(cleared, (None, None));
    }

    #[tokio::test]
    async fn every_perceived_effort_is_stored_as_the_schema_allows() {
        let (_dir, store) = store();
        let id = completed(&store, header(None), RecordEnd::Finished).await;

        for effort in [
            PerceivedEffort::Easy,
            PerceivedEffort::Moderate,
            PerceivedEffort::Hard,
            PerceivedEffort::VeryHard,
        ] {
            store
                .history
                .set_perceived_effort(id, Some(effort))
                .await
                .unwrap();
            assert_eq!(
                store.history.get(id).await.unwrap().perceived_effort,
                Some(effort)
            );
        }
    }

    #[tokio::test]
    async fn a_recording_or_gone_workout_has_no_perceived_effort_to_set() {
        let (_dir, store) = store();
        let header = header(None);
        store.journal.begin(&header).await.unwrap();
        let recording = CompletedWorkoutId(row_id(&store, &header).await);

        for id in [recording, CompletedWorkoutId(999)] {
            let error = store
                .history
                .set_perceived_effort(id, Some(PerceivedEffort::Easy))
                .await
                .unwrap_err();
            assert!(
                matches!(error, StoreError::CompletedWorkoutNotFound(_)),
                "{error}"
            );
        }
    }

    #[tokio::test]
    async fn deleting_can_be_repeated_and_leaves_a_recording_alone() {
        let (dir, store) = store();
        let id = completed(&store, header(None), RecordEnd::Finished).await;
        let recording = header(None);
        store.journal.begin(&recording).await.unwrap();
        store
            .journal
            .append(&recording.recording_id, &events())
            .await
            .unwrap();
        let recording_id = CompletedWorkoutId(row_id(&store, &recording).await);

        store.history.delete(id).await.unwrap();
        store.history.delete(id).await.unwrap();
        store.history.delete(recording_id).await.unwrap();

        assert!(store.history.list().await.unwrap().is_empty());
        assert_eq!(row_count(&dir), 1);
        assert_eq!(
            store
                .journal
                .journal(&recording.recording_id)
                .await
                .unwrap(),
            events()
        );
    }
}
