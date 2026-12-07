use std::collections::HashMap;

use rusqlite::{params, OptionalExtension, Row, Transaction};
use uuid::Uuid;

use crate::database::{unix_ms_now, Database};
use crate::error::StoreError;
use crate::retry::RetryPolicy;
use crate::workout_history::{entry_from_row, HistoryEntry, ENTRY_COLUMNS, WITH_WORKOUT};
use crate::workout_library::WorkoutId;

/**
 * When the rider means to ride which library workout. A plan is done once a completed workout
 * links it (`select_planned_workout` in the app starts one that will). Whether it was missed
 * isn't stored: that depends on the rider's day, which the frontend knows.
 */
#[derive(Clone)]
pub struct PlannedWorkouts {
    database: Database,
}

/** A plan's id, the `planned_workouts` row's */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlannedWorkoutId(pub i64);

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedWorkout {
    pub id: PlannedWorkoutId,
    /** Unix ms */
    pub planned_for: i64,
    /** None once the library workout is deleted */
    pub workout_id: Option<WorkoutId>,
    /** The library workout's name, None once it is deleted */
    pub workout_name: Option<String>,
    /**
     * Whether its workout is in the library: false for the plan's own copy of an intervals.icu
     * workout (and once the workout is deleted)
     */
    pub workout_in_library: bool,
    pub note: Option<String>,
    /** Unix ms */
    pub created_at: i64,
    /** The planned workout on intervals.icu it is kept in step with */
    pub intervals_event_id: Option<i64>,
    /** The completed workouts ridden for it, the earliest first */
    pub rides: Vec<HistoryEntry>,
}

pub(crate) const PLAN_COLUMNS: &str =
    "p.id, p.planned_for, p.workout_id, w.name, p.note, p.created_at, p.intervals_event_id,
     COALESCE(w.plan_only = 0, 0)";
/** A plan `p` with its library workout `w`, if it is still there */
pub(crate) const WITH_PLAN_WORKOUT: &str = "planned_workouts p LEFT JOIN workouts w ON w.id = p.workout_id";

impl PlannedWorkouts {
    pub(crate) fn new(database: Database) -> PlannedWorkouts {
        PlannedWorkouts { database }
    }

    /**
     * Plans the library workout for `planned_for` (unix ms), with an optional note. A note of
     * spaces only is none. A workout that isn't in the library is refused.
     */
    pub async fn plan(
        &self,
        workout_id: WorkoutId,
        planned_for: i64,
        note: Option<&str>,
    ) -> Result<PlannedWorkout, StoreError> {
        let plan_key = Uuid::new_v4().to_string();
        let note = clean_note(note);
        let created_at = unix_ms_now();

        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "INSERT INTO planned_workouts (plan_key, planned_for, workout_id, note, created_at)
                     SELECT ?1, ?2, id, ?4, ?5 FROM workouts WHERE id = ?3
                     ON CONFLICT (plan_key) DO NOTHING",
                    params![plan_key, planned_for, workout_id.0, note, created_at],
                )?;
                let id = tx
                    .query_row(
                        "SELECT id FROM planned_workouts WHERE plan_key = ?1",
                        [&plan_key],
                        |row| row.get(0),
                    )
                    .optional()?;
                // None only if nothing was inserted, now or by an earlier attempt
                let id = id.ok_or(StoreError::WorkoutNotFound(workout_id.0))?;
                find(tx, PlannedWorkoutId(id))
            })
            .await
    }

    /**
     * The plans for `from` up to `to` (unix ms, `to` excluded), the earliest first, each with
     * the completed workouts ridden for it.
     */
    pub async fn list(&self, from: i64, to: i64) -> Result<Vec<PlannedWorkout>, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, move |tx| {
                let mut statement = tx.prepare(&format!(
                    "SELECT {PLAN_COLUMNS} FROM {WITH_PLAN_WORKOUT}
                     WHERE p.planned_for >= ?1 AND p.planned_for < ?2
                     ORDER BY p.planned_for, p.id"
                ))?;
                let plans = statement
                    .query_map([from, to], plan_from_row)?
                    .collect::<Result<Vec<_>, _>>()?;
                let mut rides = rides(
                    tx,
                    "p.planned_for >= ?1 AND p.planned_for < ?2",
                    &[&from, &to],
                )?;
                Ok(plans
                    .into_iter()
                    .map(|plan| with_rides(plan, &mut rides))
                    .collect())
            })
            .await
    }

    /**
     * The plan with the completed workouts ridden for it.
     */
    pub async fn get(&self, id: PlannedWorkoutId) -> Result<PlannedWorkout, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, move |tx| find(tx, id))
            .await
    }

    /**
     * Moves the plan to `planned_for` (unix ms).
     */
    pub async fn reschedule(
        &self,
        id: PlannedWorkoutId,
        planned_for: i64,
    ) -> Result<PlannedWorkout, StoreError> {
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "UPDATE planned_workouts SET planned_for = ?1 WHERE id = ?2",
                    params![planned_for, id.0],
                )?;
                find(tx, id)
            })
            .await
    }

    /**
     * Replaces the plan's note. None, or spaces only, removes it.
     */
    pub async fn set_note(
        &self,
        id: PlannedWorkoutId,
        note: Option<&str>,
    ) -> Result<PlannedWorkout, StoreError> {
        let note = clean_note(note);
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "UPDATE planned_workouts SET note = ?1 WHERE id = ?2",
                    params![note, id.0],
                )?;
                find(tx, id)
            })
            .await
    }

    /**
     * Removes the plan. The completed workouts ridden for it stay in the history. A plan kept
     * in step with intervals.icu leaves its event to be deleted there too. Deleting a plan
     * that is already gone does nothing.
     */
    pub async fn delete(&self, id: PlannedWorkoutId) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "INSERT INTO intervals_deleted_events (event_id, athlete_id)
                     SELECT intervals_event_id, intervals_athlete_id FROM planned_workouts
                     WHERE id = ?1 AND intervals_event_id IS NOT NULL
                     ON CONFLICT DO NOTHING",
                    [id.0],
                )?;
                tx.execute("DELETE FROM planned_workouts WHERE id = ?1", [id.0])?;
                remove_unused_plan_workouts(tx)?;
                Ok(())
            })
            .await
    }
}

/**
 * Removes the workouts that came with plans from intervals.icu once neither a plan nor a
 * completed workout uses them.
 */
pub(crate) fn remove_unused_plan_workouts(tx: &Transaction<'_>) -> Result<(), StoreError> {
    tx.execute(
        "DELETE FROM workouts WHERE plan_only = 1
           AND NOT EXISTS (SELECT 1 FROM planned_workouts p WHERE p.workout_id = workouts.id)
           AND NOT EXISTS (SELECT 1 FROM completed_workouts c WHERE c.workout_id = workouts.id)",
        [],
    )?;
    Ok(())
}

/** The plan `id` with its rides, in the job's transaction */
pub(crate) fn find(tx: &Transaction<'_>, id: PlannedWorkoutId) -> Result<PlannedWorkout, StoreError> {
    let plan = tx
        .query_row(
            &format!("SELECT {PLAN_COLUMNS} FROM {WITH_PLAN_WORKOUT} WHERE p.id = ?1"),
            [id.0],
            plan_from_row,
        )
        .optional()?
        .ok_or(StoreError::PlannedWorkoutNotFound(id.0))?;
    let mut rides = rides(tx, "p.id = ?1", &[&id.0])?;
    Ok(with_rides(plan, &mut rides))
}

/**
 * The completed workouts of the plans `p` that `condition` picks, by plan, the earliest first.
 * A workout still recording isn't one yet.
 */
fn rides(
    tx: &Transaction<'_>,
    condition: &str,
    values: &[&dyn rusqlite::ToSql],
) -> Result<HashMap<i64, Vec<HistoryEntry>>, StoreError> {
    let mut statement = tx.prepare(&format!(
        "SELECT {ENTRY_COLUMNS} FROM {WITH_WORKOUT}
         JOIN planned_workouts p ON p.id = c.planned_workout_id
         WHERE {condition} AND c.status != 'recording'
         ORDER BY c.started_at, c.id"
    ))?;
    let entries = statement.query_map(values, entry_from_row)?;
    let mut rides: HashMap<i64, Vec<HistoryEntry>> = HashMap::new();
    for entry in entries {
        let entry = entry?;
        if let Some(plan) = entry.links.planned_workout_id {
            rides.entry(plan.0).or_default().push(entry);
        }
    }
    Ok(rides)
}

fn with_rides(
    mut plan: PlannedWorkout,
    rides: &mut HashMap<i64, Vec<HistoryEntry>>,
) -> PlannedWorkout {
    plan.rides = rides.remove(&plan.id.0).unwrap_or_default();
    plan
}

/** `PLAN_COLUMNS`, without the rides */
fn plan_from_row(row: &Row<'_>) -> rusqlite::Result<PlannedWorkout> {
    Ok(PlannedWorkout {
        id: PlannedWorkoutId(row.get(0)?),
        planned_for: row.get(1)?,
        workout_id: row.get::<_, Option<i64>>(2)?.map(WorkoutId),
        workout_name: row.get(3)?,
        note: row.get(4)?,
        created_at: row.get(5)?,
        intervals_event_id: row.get(6)?,
        workout_in_library: row.get(7)?,
        rides: vec![],
    })
}

/** Trimmed, and None if nothing is left */
fn clean_note(note: Option<&str>) -> Option<String> {
    note.map(str::trim)
        .filter(|note| !note.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use fiets_workout::record::RecordEnd;
    use fiets_workout::recorder::{JournalHeader, RecordingJournal as _};

    use super::*;
    use crate::test_support::*;

    // Real SQLite in a temp dir, in real time (see database.rs).

    const DAY: i64 = 86_400_000;

    #[tokio::test]
    async fn plans_a_library_workout() {
        let (_dir, store) = store();
        let workout = library_workout(&store, "Sweet spot").await;

        let plan = store
            .plans
            .plan(workout, 2 * DAY, Some("  easy legs  "))
            .await
            .unwrap();

        assert_eq!(plan.planned_for, 2 * DAY);
        assert_eq!(plan.workout_id, Some(workout));
        assert_eq!(plan.workout_name.as_deref(), Some("Sweet spot"));
        assert!(plan.workout_in_library);
        assert_eq!(plan.note.as_deref(), Some("easy legs"));
        assert!(plan.rides.is_empty());
        assert_eq!(store.plans.get(plan.id).await.unwrap(), plan);
    }

    #[tokio::test]
    async fn a_workout_that_is_not_in_the_library_cannot_be_planned() {
        let (_dir, store) = store();

        let error = store
            .plans
            .plan(WorkoutId(999), DAY, None)
            .await
            .unwrap_err();

        assert!(matches!(error, StoreError::WorkoutNotFound(999)), "{error}");
        assert!(!error.is_transient());
        assert!(store
            .plans
            .list(i64::MIN, i64::MAX)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn the_list_has_the_plans_in_the_range_the_earliest_first() {
        let (_dir, store) = store();
        let workout = library_workout(&store, "Sweet spot").await;
        let later = store.plans.plan(workout, 3 * DAY, None).await.unwrap();
        let earlier = store.plans.plan(workout, DAY, None).await.unwrap();
        let at_the_end = store.plans.plan(workout, 4 * DAY, None).await.unwrap();
        store.plans.plan(workout, 0, None).await.unwrap();

        let listed = store.plans.list(DAY, 4 * DAY).await.unwrap();

        assert_eq!(
            ids(&listed),
            [earlier.id, later.id],
            "from included, to not"
        );
        assert_eq!(
            ids(&store.plans.list(4 * DAY, 5 * DAY).await.unwrap()),
            [at_the_end.id]
        );
    }

    #[tokio::test]
    async fn a_plan_has_the_completed_workouts_ridden_for_it_but_not_the_recording_one() {
        let (_dir, store) = store();
        let workout = library_workout(&store, "Sweet spot").await;
        let plan = store.plans.plan(workout, DAY, None).await.unwrap();
        let other = store.plans.plan(workout, DAY, None).await.unwrap();
        let second = completed(&store, ridden_for(plan.id, 2_000), RecordEnd::Finished).await;
        let first = completed(&store, ridden_for(plan.id, 1_000), RecordEnd::Stopped).await;
        store
            .journal
            .begin(&ridden_for(plan.id, 3_000))
            .await
            .unwrap();
        completed(&store, header_at(4_000), RecordEnd::Finished).await;

        let listed = store.plans.list(0, 2 * DAY).await.unwrap();

        assert_eq!(ids(&listed), [plan.id, other.id]);
        let rides: Vec<_> = listed[0].rides.iter().map(|ride| ride.id).collect();
        assert_eq!(rides, [first, second]);
        assert!(listed[1].rides.is_empty());
        assert_eq!(
            store.plans.get(plan.id).await.unwrap().rides,
            listed[0].rides
        );
    }

    #[tokio::test]
    async fn rescheduling_moves_the_plan_and_keeps_the_rest() {
        let (_dir, store) = store();
        let workout = library_workout(&store, "Sweet spot").await;
        let plan = store.plans.plan(workout, DAY, Some("hard")).await.unwrap();

        let moved = store.plans.reschedule(plan.id, 5 * DAY).await.unwrap();

        assert_eq!(
            moved,
            PlannedWorkout {
                planned_for: 5 * DAY,
                ..plan
            }
        );
    }

    #[tokio::test]
    async fn the_note_can_be_replaced_and_removed() {
        let (_dir, store) = store();
        let workout = library_workout(&store, "Sweet spot").await;
        let plan = store.plans.plan(workout, DAY, None).await.unwrap();

        let noted = store
            .plans
            .set_note(plan.id, Some(" tired "))
            .await
            .unwrap();
        let blank = store.plans.set_note(plan.id, Some("   ")).await.unwrap();

        assert_eq!(noted.note.as_deref(), Some("tired"));
        assert_eq!(blank.note, None);
    }

    #[tokio::test]
    async fn a_plan_that_is_gone_is_not_found() {
        let (_dir, store) = store();
        let id = PlannedWorkoutId(999);

        let errors = [
            store.plans.get(id).await.unwrap_err(),
            store.plans.reschedule(id, DAY).await.unwrap_err(),
            store.plans.set_note(id, None).await.unwrap_err(),
        ];

        for error in errors {
            assert!(
                matches!(error, StoreError::PlannedWorkoutNotFound(999)),
                "{error}"
            );
            assert!(!error.is_transient());
        }
    }

    #[tokio::test]
    async fn deleting_can_be_repeated_and_keeps_the_rides() {
        let (_dir, store) = store();
        let workout = library_workout(&store, "Sweet spot").await;
        let plan = store.plans.plan(workout, DAY, None).await.unwrap();
        completed(&store, ridden_for(plan.id, 1_000), RecordEnd::Finished).await;

        store.plans.delete(plan.id).await.unwrap();
        store.plans.delete(plan.id).await.unwrap();

        assert!(store
            .plans
            .list(i64::MIN, i64::MAX)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(store.history.list().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_plan_follows_its_workout_s_name_and_has_none_once_it_is_deleted() {
        let (_dir, store) = store();
        let workout = library_workout(&store, "Sweet spot").await;
        let plan = store.plans.plan(workout, DAY, None).await.unwrap();

        store.library.rename(workout, "Over-unders").await.unwrap();
        let renamed = store.plans.get(plan.id).await.unwrap();
        store.library.delete(workout).await.unwrap();
        let deleted = store.plans.get(plan.id).await.unwrap();

        assert_eq!(renamed.workout_name.as_deref(), Some("Over-unders"));
        assert_eq!((deleted.workout_id, deleted.workout_name), (None, None));
        assert!(!deleted.workout_in_library);
    }

    fn ridden_for(plan: PlannedWorkoutId, started_at: i64) -> JournalHeader {
        JournalHeader {
            planned_id: Some(plan.0),
            ..header_at(started_at)
        }
    }

    fn ids(plans: &[PlannedWorkout]) -> Vec<PlannedWorkoutId> {
        plans.iter().map(|plan| plan.id).collect()
    }
}
