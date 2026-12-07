//! Keeping Fiets's plans and intervals.icu's planned workouts in step, both ways, as a pure
//! function: what is on each side goes in, what to do comes out. The app reads both sides,
//! runs the actions and remembers, per plan, the state both last agreed on.
//!
//! The rules:
//! - A plan and an event are linked by the event's id, once one was made from the other.
//! - Changed on one side since they last agreed: the change goes to the other side.
//! - Changed on both: intervals.icu wins. It is where a coach plans, and its change is the
//!   one the rider can't see in Fiets.
//! - Deleted on one side: deleted on the other (Fiets keeps the rides ridden for it).
//! - A new event Fiets can run becomes a plan; one it can't run is left alone and counted.
//! - A new plan becomes an event, keyed on the plan so a retry can't add it twice. One that is
//!   held back (made on another of the rider's devices, which puts it there itself) isn't,
//!   but is linked to its event once that is listed.

use std::collections::{HashMap, HashSet};

use crate::api::EventId;

/**
 * A plan of Fiets's, as far as the sync is concerned.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalPlan<P> {
    pub id: P,
    /** What its event is created under (`external_id`), so a retry finds the event */
    pub key: String,
    pub event: Option<EventId>,
    /** Whether its day moved since it last agreed with its event */
    pub date_changed: bool,
    /** Whether its workout or name changed since it last agreed with its event */
    pub content_changed: bool,
    /** Whether it has a workout to put on intervals.icu (its library workout may be gone) */
    pub has_workout: bool,
    /** The event's `updated` when they last agreed */
    pub synced_updated: Option<String>,
    /** Not to be created on intervals.icu (yet): another device made it and does that */
    pub held_back: bool,
}

/**
 * A planned workout on intervals.icu, as far as the sync is concerned.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEvent {
    pub id: EventId,
    pub updated: Option<String>,
    pub external_id: Option<String>,
    /** Whether Fiets can run its workout */
    pub runnable: bool,
}

/**
 * What to do to bring a plan and an event in step.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncAction<P> {
    /** Make the plan (a new one for None) what the event is, and link them */
    Pull { plan: Option<P>, event: EventId },
    /** Put the plan on intervals.icu as a new event under its key */
    Create { plan: P },
    /** Send the plan's changes to its event */
    Update {
        plan: P,
        event: EventId,
        date: bool,
        content: bool,
    },
    /** The event is gone: delete the plan */
    DeleteLocal { plan: P },
}

/**
 * What the sync decided, and the events it left alone because Fiets can't run them.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncPlan<P> {
    pub actions: Vec<SyncAction<P>>,
    pub not_runnable: Vec<EventId>,
}

/**
 * The actions for `plans` and `events`. `gone` are the events of linked plans that
 * intervals.icu said it no longer has; a linked plan whose event is in neither list (outside
 * the listed days) is left alone unless it changed.
 */
pub fn reconcile<P: Clone + Eq + std::hash::Hash>(
    plans: &[LocalPlan<P>],
    events: &[RemoteEvent],
    gone: &HashSet<EventId>,
) -> SyncPlan<P> {
    let mut actions = vec![];
    let mut not_runnable = vec![];
    let by_event: HashMap<EventId, &LocalPlan<P>> = plans
        .iter()
        .filter_map(|plan| plan.event.map(|event| (event, plan)))
        .collect();
    let by_key: HashMap<&str, &LocalPlan<P>> = plans
        .iter()
        .filter(|plan| plan.event.is_none())
        .map(|plan| (plan.key.as_str(), plan))
        .collect();
    let mut handled: HashSet<&P> = HashSet::new();

    for event in events {
        let linked = by_event.get(&event.id).copied();
        // An event Fiets created for a plan that didn't hear back (the app ended first)
        let created = || {
            event
                .external_id
                .as_deref()
                .and_then(|key| by_key.get(key).copied())
        };
        match linked.or_else(created) {
            Some(plan) => {
                handled.insert(&plan.id);
                if let Some(action) = in_step(plan, event) {
                    actions.push(action);
                }
            }
            None if event.runnable => actions.push(SyncAction::Pull {
                plan: None,
                event: event.id,
            }),
            None => not_runnable.push(event.id),
        }
    }

    for plan in plans.iter().filter(|plan| !handled.contains(&plan.id)) {
        match plan.event {
            Some(event) if gone.contains(&event) => {
                actions.push(SyncAction::DeleteLocal {
                    plan: plan.id.clone(),
                });
            }
            Some(event) if plan.has_workout && (plan.date_changed || plan.content_changed) => {
                actions.push(SyncAction::Update {
                    plan: plan.id.clone(),
                    event,
                    date: plan.date_changed,
                    content: plan.content_changed,
                });
            }
            Some(_) => {}
            None if plan.has_workout && !plan.held_back => actions.push(SyncAction::Create {
                plan: plan.id.clone(),
            }),
            None => {}
        }
    }

    SyncPlan {
        actions,
        not_runnable,
    }
}

/** What brings a plan and its event in step, None if they are */
fn in_step<P: Clone>(plan: &LocalPlan<P>, event: &RemoteEvent) -> Option<SyncAction<P>> {
    let remote_changed = plan.event.is_none() || event.updated != plan.synced_updated;
    let local_changed = plan.date_changed || plan.content_changed;
    if remote_changed {
        // A workout Fiets can't run any more still moves the plan; the app keeps the workout.
        return Some(SyncAction::Pull {
            plan: Some(plan.id.clone()),
            event: event.id,
        });
    }
    if local_changed && plan.has_workout {
        return Some(SyncAction::Update {
            plan: plan.id.clone(),
            event: event.id,
            date: plan.date_changed,
            content: plan.content_changed,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_and_events_in_step_need_nothing() {
        let result = reconcile(&[linked(1, 10, "u1")], &[event(10, "u1")], &HashSet::new());

        assert_eq!(result.actions, []);
    }

    #[test]
    fn a_new_event_becomes_a_plan_unless_fiets_cant_run_it() {
        let mut cant = event(11, "u1");
        cant.runnable = false;

        let result = reconcile::<i64>(&[], &[event(10, "u1"), cant], &HashSet::new());

        assert_eq!(
            result.actions,
            [SyncAction::Pull {
                plan: None,
                event: EventId(10)
            }]
        );
        assert_eq!(result.not_runnable, [EventId(11)]);
    }

    #[test]
    fn a_new_plan_becomes_an_event_if_it_has_a_workout() {
        let mut without = new_plan(2);
        without.has_workout = false;

        let result = reconcile(&[new_plan(1), without], &[], &HashSet::new());

        assert_eq!(result.actions, [SyncAction::Create { plan: 1 }]);
    }

    #[test]
    fn a_plan_held_back_is_not_created_but_linked_to_the_event_its_device_made() {
        let mut held = new_plan(1);
        held.held_back = true;
        let mut made = event(10, "u1");
        made.external_id = Some("key-1".into());

        assert_eq!(
            reconcile(std::slice::from_ref(&held), &[], &HashSet::new()).actions,
            []
        );
        assert_eq!(
            reconcile(&[held], &[made], &HashSet::new()).actions,
            [SyncAction::Pull {
                plan: Some(1),
                event: EventId(10)
            }]
        );
    }

    #[test]
    fn a_change_on_intervals_is_pulled() {
        let result = reconcile(&[linked(1, 10, "u1")], &[event(10, "u2")], &HashSet::new());

        assert_eq!(
            result.actions,
            [SyncAction::Pull {
                plan: Some(1),
                event: EventId(10)
            }]
        );
    }

    #[test]
    fn a_change_in_fiets_is_pushed_with_what_changed() {
        let mut moved = linked(1, 10, "u1");
        moved.date_changed = true;
        let mut outside = linked(2, 20, "u1");
        outside.content_changed = true;

        let result = reconcile(&[moved, outside], &[event(10, "u1")], &HashSet::new());

        assert_eq!(
            result.actions,
            [
                SyncAction::Update {
                    plan: 1,
                    event: EventId(10),
                    date: true,
                    content: false
                },
                SyncAction::Update {
                    plan: 2,
                    event: EventId(20),
                    date: false,
                    content: true
                }
            ],
            "the second's event wasn't listed, but it changed"
        );
    }

    #[test]
    fn changed_on_both_sides_intervals_wins() {
        let mut moved = linked(1, 10, "u1");
        moved.date_changed = true;

        let result = reconcile(&[moved], &[event(10, "u2")], &HashSet::new());

        assert_eq!(
            result.actions,
            [SyncAction::Pull {
                plan: Some(1),
                event: EventId(10)
            }]
        );
    }

    #[test]
    fn an_event_deleted_on_intervals_deletes_its_plan() {
        let gone = HashSet::from([EventId(10)]);

        let result = reconcile(&[linked(1, 10, "u1"), linked(2, 20, "u1")], &[], &gone);

        assert_eq!(result.actions, [SyncAction::DeleteLocal { plan: 1 }]);
    }

    #[test]
    fn an_event_fiets_created_without_hearing_back_is_linked_not_copied() {
        let mut created = event(10, "u1");
        created.external_id = Some("key-1".into());

        let result = reconcile(&[new_plan(1)], &[created], &HashSet::new());

        assert_eq!(
            result.actions,
            [SyncAction::Pull {
                plan: Some(1),
                event: EventId(10)
            }]
        );
    }

    fn new_plan(id: i64) -> LocalPlan<i64> {
        LocalPlan {
            id,
            key: format!("key-{id}"),
            event: None,
            date_changed: false,
            content_changed: false,
            has_workout: true,
            synced_updated: None,
            held_back: false,
        }
    }

    fn linked(id: i64, event: i64, updated: &str) -> LocalPlan<i64> {
        LocalPlan {
            event: Some(EventId(event)),
            synced_updated: Some(updated.into()),
            ..new_plan(id)
        }
    }

    fn event(id: i64, updated: &str) -> RemoteEvent {
        RemoteEvent {
            id: EventId(id),
            updated: Some(updated.into()),
            external_id: None,
            runnable: true,
        }
    }
}
