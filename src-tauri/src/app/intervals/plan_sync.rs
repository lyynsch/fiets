//! One sync of the plans with intervals.icu's calendar: deletes first, then both sides read,
//! `fiets_intervals::sync::reconcile`d and the actions run. The rules are in that module.

use std::collections::{HashMap, HashSet};

use chrono::{Days, NaiveDate, TimeZone};
use fiets_intervals::api::{fingerprint, EventChanges, EventId, IntervalsApi, PlannedEvent};
use fiets_intervals::error::IntervalsError;
use fiets_intervals::sync::{reconcile, LocalPlan, RemoteEvent, SyncAction};
use fiets_store::intervals::{IntervalsLinks, PulledWorkout, SyncPlan, SyncedState};
use fiets_store::planned_workouts::PlannedWorkoutId;
use fiets_workout::plan::same_targets;
use fiets_workout::workout_parser::{Block, Workout, WorkoutParser};
use fiets_workout::zwo::to_zwo;

use super::SyncError;

const LOGGER_TARGET: &str = "PlanSync";

/** The days listed: two weeks back (a plan moved to yesterday), half a year ahead */
const DAYS_BACK: u64 = 14;
const DAYS_AHEAD: u64 = 183;

/**
 * What one sync did.
 */
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanSyncReport {
    /** Plans made or changed from intervals.icu, or deleted because their event was */
    pub changed_here: usize,
    /** Events made, changed or deleted on intervals.icu */
    pub changed_there: usize,
    /** Events Fiets can't run (no steps, or ones it can't read), left alone */
    pub not_runnable: usize,
}

/**
 * Turns a plan's unix ms into its day and back, in the rider's time zone: a plan is due at the
 * start of its day, as the calendar makes them.
 */
#[derive(Debug, Clone)]
pub struct LocalDays<Tz: TimeZone> {
    zone: Tz,
}

impl<Tz: TimeZone> LocalDays<Tz> {
    pub fn new(zone: Tz) -> LocalDays<Tz> {
        LocalDays { zone }
    }

    pub fn date_of(&self, unix_ms: i64) -> NaiveDate {
        self.zone
            .timestamp_millis_opt(unix_ms)
            .earliest()
            .map_or_else(NaiveDate::default, |at| at.date_naive())
    }

    /** The first moment of the day, unix ms; a day that skips midnight starts an hour later */
    pub fn start_of(&self, date: NaiveDate) -> i64 {
        let at = |hour| {
            date.and_hms_opt(hour, 0, 0)
                .and_then(|time| self.zone.from_local_datetime(&time).earliest())
        };
        at(0)
            .or_else(|| at(1))
            .map_or(0, |at| at.timestamp_millis())
    }
}

/**
 * Brings the plans and the calendar in step. Fails on the first error calling again later may
 * fix (the network, a rate limit, a database that's busy) or that needs the rider (connect
 * again); an event intervals.icu refuses for good is logged and skipped.
 */
pub async fn sync_plans<Tz: TimeZone>(
    api: &dyn IntervalsApi,
    links: &IntervalsLinks,
    days: &LocalDays<Tz>,
    today: NaiveDate,
) -> Result<PlanSyncReport, SyncError> {
    let mut report = PlanSyncReport::default();

    for event in links.deleted_events().await? {
        api.delete_planned(EventId(event)).await?;
        links.forget_deleted_event(event).await?;
        report.changed_there += 1;
    }

    let oldest = today
        .checked_sub_days(Days::new(DAYS_BACK))
        .unwrap_or(today);
    let newest = today
        .checked_add_days(Days::new(DAYS_AHEAD))
        .unwrap_or(today);
    let mut events: HashMap<EventId, Remote> = api
        .list_planned(oldest, newest)
        .await?
        .into_iter()
        .filter(PlannedEvent::is_ride)
        .map(|event| (event.id, Remote::of(event)))
        .collect();
    let listed: Vec<i64> = events.keys().map(|id| id.0).collect();
    let after_newest = newest.checked_add_days(Days::new(1)).unwrap_or(newest);
    let plans = links
        .plans(days.start_of(oldest), days.start_of(after_newest), listed)
        .await?;

    // A linked plan whose event wasn't listed: deleted, or moved out of the listed days.
    let mut gone = HashSet::new();
    for event in plans.iter().filter_map(|plan| plan.event_id).map(EventId) {
        if events.contains_key(&event) {
            continue;
        }
        match api.get_planned(event).await? {
            Some(found) if found.is_ride() => {
                events.insert(event, Remote::of(found));
            }
            _ => {
                gone.insert(event);
            }
        }
    }

    let locals: Vec<Local> = plans.into_iter().map(Local::of).collect();
    let mut remotes: Vec<&Remote> = events.values().collect();
    remotes.sort_by_key(|remote| remote.event.id);
    let plan = reconcile(
        &locals.iter().map(Local::sync_view).collect::<Vec<_>>(),
        &remotes
            .iter()
            .map(|remote| remote.sync_view())
            .collect::<Vec<_>>(),
        &gone,
    );
    report.not_runnable = plan.not_runnable.len();

    let locals: HashMap<PlannedWorkoutId, &Local> =
        locals.iter().map(|local| (local.plan.id, local)).collect();
    for action in plan.actions {
        let result = run(&action, api, links, days, &locals, &events, &mut report).await;
        match result {
            Ok(()) => {}
            Err(SyncError::Intervals(e)) if !e.is_transient() && !is_access(&e) => {
                log::warn!(target: LOGGER_TARGET, "Skipped {action:?}: {e}");
            }
            Err(e) => return Err(e),
        }
    }
    Ok(report)
}

/** Errors about Fiets's access, which stop the sync until the rider connects again */
fn is_access(error: &IntervalsError) -> bool {
    matches!(
        error,
        IntervalsError::Unauthorized | IntervalsError::Forbidden(_)
    )
}

async fn run<Tz: TimeZone>(
    action: &SyncAction<PlannedWorkoutId>,
    api: &dyn IntervalsApi,
    links: &IntervalsLinks,
    days: &LocalDays<Tz>,
    locals: &HashMap<PlannedWorkoutId, &Local>,
    events: &HashMap<EventId, Remote>,
    report: &mut PlanSyncReport,
) -> Result<(), SyncError> {
    match action {
        SyncAction::Pull { plan, event } => {
            let Some(remote) = events.get(event) else {
                return Ok(());
            };
            let local = plan.and_then(|plan| locals.get(&plan).copied());
            let current = local.and_then(|local| local.workout.as_ref());
            let last_synced = local.and_then(|local| local.plan.synced.as_ref());
            // The content intervals.icu has, when it isn't what the plan ends up with.
            let mut theirs_differ = None;
            let (pulled, resulting) = match (&remote.workout, current) {
                (Some(theirs), Some(ours)) if same_targets(&ours.blocks, &theirs.blocks) => {
                    if ours.name == theirs.name {
                        (PulledWorkout::Keep, Some(ours.clone()))
                    } else if renamed_there(theirs, ours, last_synced) {
                        // A rename alone changes the workout too: the plan's name is its
                        // workout's. Resistances aren't in their copy, so ours stay.
                        let renamed = if ours.blocks.iter().any(Block::has_resistance) {
                            Workout {
                                name: theirs.name.clone(),
                                ..ours.clone()
                            }
                        } else {
                            theirs.clone()
                        };
                        (PulledWorkout::Replace(renamed.clone()), Some(renamed))
                    } else {
                        // Renamed here only: the plan keeps its library workout, and its name
                        // goes to intervals.icu in the next round.
                        theirs_differ = Some(content(&Workout {
                            name: theirs.name.clone(),
                            ..ours.clone()
                        }));
                        (PulledWorkout::Keep, Some(ours.clone()))
                    }
                }
                (Some(theirs), _) => (PulledWorkout::Replace(theirs.clone()), Some(theirs.clone())),
                (None, ours) => (PulledWorkout::Keep, ours.cloned()),
            };
            let planned_for = days.start_of(remote.event.date);
            let synced = SyncedState {
                planned_for,
                content: theirs_differ
                    .or_else(|| resulting.as_ref().map(content))
                    .unwrap_or_default(),
                updated: remote.event.updated.clone(),
            };
            links
                .pull(*plan, event.0, planned_for, pulled, synced)
                .await?;
            report.changed_here += 1;
        }
        SyncAction::Create { plan } => {
            let Some(local) = locals.get(plan) else {
                return Ok(());
            };
            let Some(workout) = &local.workout else {
                return Ok(());
            };
            let changes = EventChanges {
                date: Some(days.date_of(local.plan.planned_for)),
                name: Some(workout.name.clone()),
                zwo: Some(to_zwo(workout)),
            };
            let event = api.create_planned(&local.plan.plan_key, &changes).await?;
            links
                .set_synced(*plan, event.id.0, local.synced_now(event.updated))
                .await?;
            report.changed_there += 1;
        }
        SyncAction::Update {
            plan,
            event,
            date,
            content,
        } => {
            let Some(local) = locals.get(plan) else {
                return Ok(());
            };
            let Some(workout) = &local.workout else {
                return Ok(());
            };
            let changes = EventChanges {
                date: date.then(|| days.date_of(local.plan.planned_for)),
                name: content.then(|| workout.name.clone()),
                zwo: content.then(|| to_zwo(workout)),
            };
            match api.update_planned(*event, &changes).await {
                Ok(updated) => {
                    links
                        .set_synced(*plan, event.0, local.synced_now(updated.updated))
                        .await?;
                    report.changed_there += 1;
                }
                // Deleted on intervals.icu since it was listed: the next sync sees it gone.
                Err(IntervalsError::Http { status: 404, .. }) => {}
                Err(e) => return Err(e.into()),
            }
        }
        SyncAction::DeleteLocal { plan } => {
            links.delete_pulled(*plan).await?;
            report.changed_here += 1;
        }
    }
    Ok(())
}

/** The fingerprint of what a workout looks like on intervals.icu */
fn content(workout: &Workout) -> String {
    fingerprint(&workout.name, &to_zwo(workout))
}

/**
 * Whether the event's name changed since the plan and the event last agreed (`synced`), for
 * an event whose workout has the same targets as the plan's (`ours`): the agreed content is
 * then their name with our blocks and cues. Without an agreement, any other name counts.
 */
fn renamed_there(theirs: &Workout, ours: &Workout, synced: Option<&SyncedState>) -> bool {
    let Some(synced) = synced else {
        return true;
    };
    let unrenamed = Workout {
        name: theirs.name.clone(),
        ..ours.clone()
    };
    content(&unrenamed) != synced.content
}

/** A plan with what the sync works out from it */
struct Local {
    plan: SyncPlan,
    workout: Option<Workout>,
    content: Option<String>,
}

impl Local {
    fn of(plan: SyncPlan) -> Local {
        let workout = plan.workout.as_ref().map(|workout| Workout {
            name: workout.name.clone(),
            blocks: workout.blocks.clone(),
            cues: workout.cues.clone(),
        });
        let content = workout.as_ref().map(content);
        Local {
            plan,
            workout,
            content,
        }
    }

    fn sync_view(&self) -> LocalPlan<PlannedWorkoutId> {
        let synced = self.plan.synced.as_ref();
        LocalPlan {
            id: self.plan.id,
            key: self.plan.plan_key.clone(),
            event: self.plan.event_id.map(EventId),
            date_changed: synced.is_some_and(|s| s.planned_for != self.plan.planned_for),
            content_changed: synced.is_some_and(|s| Some(&s.content) != self.content.as_ref()),
            has_workout: self.workout.is_some(),
            synced_updated: synced.and_then(|s| s.updated.clone()),
            held_back: self.plan.held_back,
        }
    }

    /** What the plan as it is and its event agree on once it was sent */
    fn synced_now(&self, updated: Option<String>) -> SyncedState {
        SyncedState {
            planned_for: self.plan.planned_for,
            content: self.content.clone().unwrap_or_default(),
            updated,
        }
    }
}

/** An event with its workout, if Fiets can run it */
struct Remote {
    event: PlannedEvent,
    workout: Option<Workout>,
}

impl Remote {
    fn of(event: PlannedEvent) -> Remote {
        let workout = event.zwo.as_deref().and_then(|zwo| {
            let parsed = WorkoutParser::new().parse(zwo, &event.name);
            if let Err(e) = &parsed {
                log::info!(target: LOGGER_TARGET, "Can't run event {}: {e}", event.id.0);
            }
            let mut workout = parsed.ok().filter(|w| !w.blocks.is_empty())?;
            if !event.name.trim().is_empty() {
                workout.name = event.name.trim().to_owned();
            }
            Some(workout)
        });
        Remote { event, workout }
    }

    fn sync_view(&self) -> RemoteEvent {
        RemoteEvent {
            id: self.event.id,
            updated: self.event.updated.clone(),
            external_id: self.event.external_id.clone(),
            runnable: self.workout.is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, Utc};
    use fiets_intervals::testing::FakeIntervals;
    use fiets_store::workout_library::WorkoutLabels;
    use fiets_store::Store;
    use fiets_workout::workout_parser::Block;

    use super::*;

    // Real SQLite in a temp dir, in real time.

    const DAY: i64 = 86_400_000;

    #[test]
    fn a_plans_day_is_in_the_riders_time_zone() {
        let vienna = LocalDays::new(FixedOffset::east_opt(3_600).unwrap());
        let date = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();

        let start = vienna.start_of(date);

        assert_eq!(start, 1_795_474_800_000, "2026-11-23T23:00Z");
        assert_eq!(vienna.date_of(start), date);
        assert_eq!(vienna.date_of(start - 1), date.pred_opt().unwrap());
    }

    #[tokio::test]
    async fn an_event_on_intervals_becomes_a_plan_and_is_kept_in_step() {
        let (_dir, store, fake) = setup();
        let event = fake.add_event(day(3), "4x8 threshold", Some(ZWO));

        let report = sync(&fake, &store).await.unwrap();

        assert_eq!(report.changed_here, 1);
        let plans = store.plans.list(i64::MIN, i64::MAX).await.unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].planned_for, 3 * DAY);
        assert_eq!(plans[0].workout_name.as_deref(), Some("4x8 threshold"));
        assert_eq!(plans[0].intervals_event_id, Some(event.id.0));
        assert!(store.library.list().await.unwrap().is_empty());

        let again = sync(&fake, &store).await.unwrap();
        assert_eq!(again, PlanSyncReport::default(), "nothing changed since");
        assert_eq!(fake.calls(), ["list", "list"]);
    }

    #[tokio::test]
    async fn a_plan_made_in_fiets_goes_to_intervals_once() {
        let (_dir, store, fake) = setup();
        let workout = library_workout(&store).await;
        store.plans.plan(workout, 2 * DAY, None).await.unwrap();

        sync(&fake, &store).await.unwrap();
        sync(&fake, &store).await.unwrap();

        let events = fake.events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].date, day(2));
        assert_eq!(events[0].name, "Sweet spot");
        let zwo = events[0].zwo.as_deref().unwrap();
        assert_eq!(
            WorkoutParser::new().parse(zwo, "").unwrap().blocks,
            sweet_spot()
        );
        assert_eq!(
            fake.calls()
                .iter()
                .filter(|c| c.starts_with("create"))
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn moving_a_plan_in_fiets_moves_its_event_and_deleting_it_deletes_the_event() {
        let (_dir, store, fake) = setup();
        let workout = library_workout(&store).await;
        let plan = store.plans.plan(workout, 2 * DAY, None).await.unwrap();
        sync(&fake, &store).await.unwrap();

        store.plans.reschedule(plan.id, 5 * DAY).await.unwrap();
        sync(&fake, &store).await.unwrap();
        assert_eq!(fake.events()[0].date, day(5));
        assert!(fake.events()[0].zwo.is_some());

        store.plans.delete(plan.id).await.unwrap();
        sync(&fake, &store).await.unwrap();
        assert!(fake.events().is_empty());
    }

    #[tokio::test]
    async fn a_change_on_intervals_wins_over_one_in_fiets() {
        let (_dir, store, fake) = setup();
        let event = fake.add_event(day(3), "4x8 threshold", Some(ZWO));
        sync(&fake, &store).await.unwrap();
        let plan = store.plans.list(i64::MIN, i64::MAX).await.unwrap()[0].id;

        store.plans.reschedule(plan, 4 * DAY).await.unwrap();
        fake.edit_event(event.id, |event| event.date = day(6));
        sync(&fake, &store).await.unwrap();

        assert_eq!(store.plans.get(plan).await.unwrap().planned_for, 6 * DAY);
        assert_eq!(fake.events()[0].date, day(6));
    }

    #[tokio::test]
    async fn the_same_workout_written_differently_keeps_the_library_workout() {
        let (_dir, store, fake) = setup();
        let workout = library_workout(&store).await;
        let plan = store.plans.plan(workout, 2 * DAY, None).await.unwrap();
        sync(&fake, &store).await.unwrap();
        let event = fake.events()[0].id;

        // intervals.icu writes the steady block as two halves, and the coach moves it.
        fake.edit_event(event, |event| {
            event.date = day(3);
            event.zwo = Some(
                r#"<workout_file><workout>
                <SteadyState Duration="300" Power="0.88"/><SteadyState Duration="300" Power="0.88"/>
                </workout></workout_file>"#
                    .into(),
            );
        });
        sync(&fake, &store).await.unwrap();

        let stored = store.plans.get(plan.id).await.unwrap();
        assert_eq!(stored.planned_for, 3 * DAY);
        assert_eq!(stored.workout_id, Some(workout));
    }

    #[tokio::test]
    async fn a_rename_here_survives_a_move_there_and_goes_to_intervals() {
        let (_dir, store, fake) = setup();
        let workout = library_workout(&store).await;
        let plan = store.plans.plan(workout, 2 * DAY, None).await.unwrap();
        sync(&fake, &store).await.unwrap();
        let event = fake.events()[0].id;

        store.library.rename(workout, "Sweet spot, long").await.unwrap();
        fake.edit_event(event, |event| event.date = day(3));
        sync(&fake, &store).await.unwrap();

        let stored = store.plans.get(plan.id).await.unwrap();
        assert_eq!(stored.planned_for, 3 * DAY);
        assert_eq!(stored.workout_id, Some(workout), "still the library's");
        assert_eq!(stored.workout_name.as_deref(), Some("Sweet spot, long"));
        sync(&fake, &store).await.unwrap();
        assert_eq!(fake.events()[0].name, "Sweet spot, long");
        let again = sync(&fake, &store).await.unwrap();
        assert_eq!(again, PlanSyncReport::default(), "in step after the rename");
    }

    #[tokio::test]
    async fn an_event_renamed_on_intervals_renames_its_plan_and_leaves_the_library_alone() {
        let (_dir, store, fake) = setup();
        let workout = library_workout(&store).await;
        let plan = store.plans.plan(workout, 2 * DAY, None).await.unwrap();
        sync(&fake, &store).await.unwrap();
        let event = fake.events()[0].id;

        fake.edit_event(event, |event| {
            event.name = "Sweet spot, shorter rests".into()
        });
        let report = sync(&fake, &store).await.unwrap();

        assert_eq!(report.changed_here, 1);
        let stored = store.plans.get(plan.id).await.unwrap();
        assert_eq!(
            stored.workout_name.as_deref(),
            Some("Sweet spot, shorter rests")
        );
        assert_eq!(stored.planned_for, 2 * DAY);
        let library = store.library.get(workout).await.unwrap();
        assert_eq!(library.entry.name, "Sweet spot");
        assert_eq!(library.blocks, sweet_spot());
        let again = sync(&fake, &store).await.unwrap();
        assert_eq!(again, PlanSyncReport::default(), "in step after the rename");
        assert_eq!(fake.events()[0].name, "Sweet spot, shorter rests");
    }

    #[tokio::test]
    async fn a_resistance_survives_an_event_moved_and_renamed_on_intervals() {
        let (_dir, store, fake) = setup();
        let blocks = vec![Block::Resistance {
            duration_ms: 15_000,
            percent: 60,
            cadence: None,
        }];
        let sprint = Workout::new("Sprint", blocks.clone());
        let labels = WorkoutLabels::default();
        let workout = store.library.create(&sprint, &labels).await.unwrap().id;
        let plan = store.plans.plan(workout, 2 * DAY, None).await.unwrap();
        sync(&fake, &store).await.unwrap();
        let event = fake.events()[0].id;

        fake.edit_event(event, |event| event.date = day(3));
        sync(&fake, &store).await.unwrap();
        fake.edit_event(event, |event| event.name = "Sprint by feel".into());
        sync(&fake, &store).await.unwrap();

        let stored = store.plans.get(plan.id).await.unwrap();
        assert_eq!(stored.workout_name.as_deref(), Some("Sprint by feel"));
        assert_eq!(stored.planned_for, 3 * DAY);
        let own = stored.workout_id.unwrap();
        assert_eq!(store.library.get(own).await.unwrap().blocks, blocks);
        let again = sync(&fake, &store).await.unwrap();
        assert_eq!(again, PlanSyncReport::default());
    }

    #[tokio::test]
    async fn an_event_deleted_on_intervals_deletes_its_plan_one_moved_away_moves_it() {
        let (_dir, store, fake) = setup();
        let deleted = fake.add_event(day(3), "Deleted", Some(ZWO));
        let moved = fake.add_event(day(4), "Moved", Some(ZWO));
        sync(&fake, &store).await.unwrap();

        fake.remove_event(deleted.id);
        fake.edit_event(moved.id, |event| event.date = day(400));
        sync(&fake, &store).await.unwrap();

        let plans = store.plans.list(i64::MIN, i64::MAX).await.unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].intervals_event_id, Some(moved.id.0));
        assert_eq!(plans[0].planned_for, 400 * DAY);
    }

    #[tokio::test]
    async fn an_event_fiets_cant_run_is_left_alone() {
        let (_dir, store, fake) = setup();
        fake.add_event(day(3), "Easy spin, no steps", None);
        fake.add_event(
            day(3),
            "Odd",
            Some("<workout_file><workout><Swim Duration=\"60\"/></workout></workout_file>"),
        );

        let report = sync(&fake, &store).await.unwrap();

        assert_eq!(report.not_runnable, 2);
        assert!(store
            .plans
            .list(i64::MIN, i64::MAX)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn a_network_failure_stops_the_sync_and_the_next_one_catches_up() {
        let (_dir, store, fake) = setup();
        let workout = library_workout(&store).await;
        store.plans.plan(workout, 2 * DAY, None).await.unwrap();
        fake.fail_next(IntervalsError::Network("offline".into()));

        assert!(sync(&fake, &store).await.is_err());
        sync(&fake, &store).await.unwrap();

        assert_eq!(fake.events().len(), 1);
    }

    const ZWO: &str = r#"<workout_file><name>ignored</name><workout>
        <SteadyState Duration="600" Power="0.5"/>
        <IntervalsT Repeat="4" OnDuration="480" OffDuration="120" OnPower="1.0" OffPower="0.5"/>
        </workout></workout_file>"#;

    fn setup() -> (tempfile::TempDir, Store, FakeIntervals) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("fiets.db"), std::sync::Arc::new(|_| {}));
        (dir, store, FakeIntervals::default())
    }

    async fn sync(fake: &FakeIntervals, store: &Store) -> Result<PlanSyncReport, SyncError> {
        sync_plans(fake, &store.intervals, &LocalDays::new(Utc), day(0)).await
    }

    /** Day `n` after the epoch, which the tests take for today */
    fn day(n: u64) -> NaiveDate {
        NaiveDate::default().checked_add_days(Days::new(n)).unwrap()
    }

    fn sweet_spot() -> Vec<Block> {
        vec![Block::SteadyState {
            duration_ms: 600_000,
            power: 0.88,
            cadence: None,
        }]
    }

    async fn library_workout(store: &Store) -> fiets_store::workout_library::WorkoutId {
        store
            .library
            .create(
                &Workout {
                    name: "Sweet spot".into(),
                    blocks: sweet_spot(),
                    cues: vec![],
                },
                &Default::default(),
            )
            .await
            .unwrap()
            .id
    }
}
