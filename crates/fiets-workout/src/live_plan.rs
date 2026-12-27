use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use crate::plan::WorkoutPlan;
use crate::validation::MAX_DURATION_MS;

/** The rider can't make a workout longer than this. */
pub const MAX_TOTAL: Duration = Duration::from_millis(MAX_DURATION_MS);

/**
 * A workout's plan while it is ridden: as made, plus what the rider adds on the way, time in a
 * step or a run of steps once more. Only what is still ahead changes, so the place in the
 * workout stays the time ridden plus what was skipped.
 */
#[derive(Debug)]
pub struct LivePlan {
    planned: WorkoutPlan,
    current: WorkoutPlan,
    // Beside `current`'s steps, one each.
    origins: Vec<Origin>,
    // None as planned.
    layout: Option<Arc<[LiveStep]>>,
}

/**
 * A step as it is laid out now. Offsets from the start of the workout, `start < end`.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveStep {
    pub start: Duration,
    pub end: Duration,
    /** Index of the step of the plan as made that this one is, or repeats */
    pub planned: usize,
    /** The time added to it, in order, not overlapping */
    pub added: Vec<AddedTime>,
}

/**
 * Time added to a step, in which its target stays as it was: a ramp goes on after it. `at` is
 * the time ridden in the step until then.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddedTime {
    pub at: Duration,
    pub length: Duration,
}

/** Which planned step a step is, and the time added to it */
#[derive(Debug, Clone)]
struct Origin {
    planned: usize,
    added: Vec<AddedTime>,
}

impl LivePlan {
    pub fn new(planned: WorkoutPlan) -> LivePlan {
        LivePlan {
            current: planned.clone(),
            origins: origins(0..planned.step_count()),
            planned,
            layout: None,
        }
    }

    /** The plan with what was added so far */
    pub fn plan(&self) -> &WorkoutPlan {
        &self.current
    }

    /** Index, in the plan as made, of the step at `at` */
    pub fn planned_index_at(&self, at: Duration) -> Option<usize> {
        let index = self.current.step_index_at(at)?;
        Some(self.origins.get(index)?.planned)
    }

    /** The steps as they are now, None while they are as planned */
    pub fn layout(&self) -> Option<Arc<[LiveStep]>> {
        self.layout.clone()
    }

    /**
     * Makes the step at `at` longer: the target at `at` stays for `by` more. False, and nothing
     * changed, when no step is there or the workout would get longer than `MAX_TOTAL`.
     */
    pub fn add_time(&mut self, at: Duration, by: Duration) -> bool {
        let Some(index) = self.current.step_index_at(at) else {
            return false;
        };
        let (Some(step), Some(origin)) = (self.current.step(index), self.origins.get_mut(index))
        else {
            return false;
        };
        if by.is_zero() || self.current.total().saturating_add(by) > MAX_TOTAL {
            return false;
        }
        let at_in_step = at.saturating_sub(step.start);
        match origin.added.last_mut() {
            // Still in the time added last, or right at its end.
            Some(last) if at_in_step <= last.at.saturating_add(last.length) => {
                last.length = last.length.saturating_add(by);
            }
            _ => origin.added.push(AddedTime {
                at: at_in_step,
                length: by,
            }),
        }
        self.current.insert_time(at, by);
        self.lay_out();
        true
    }

    /** How long what `repeat` adds takes; zero when no step is at `at` */
    pub fn repeat_length(&self, at: Duration) -> Duration {
        self.run_at(at)
            .and_then(|(_, run)| {
                let first = self.planned.step(run.start)?;
                let last = self.planned.step(run.end.checked_sub(1)?)?;
                Some(last.end.saturating_sub(first.start))
            })
            .unwrap_or_default()
    }

    /**
     * Rides the step at `at` once more, as planned: after its run of the repeat it is in (an on
     * and off part, a repeat group's blocks) that whole run again, or itself outside a repeat.
     * False, and nothing changed, when no step is there or the workout would get longer than
     * `MAX_TOTAL`.
     */
    pub fn repeat(&mut self, at: Duration) -> bool {
        let Some((next, run)) = self.run_at(at) else {
            return false;
        };
        if self.current.total().saturating_add(self.repeat_length(at)) > MAX_TOTAL {
            return false;
        }
        self.current.insert_steps(next, &self.planned, run.clone());
        self.origins.splice(next..next, origins(run));
        self.lay_out();
        true
    }

    /**
     * The run, as planned, of the step at `at`, and the index of the step after it now. What was
     * repeated is put after a run that has begun, so the rest of this one is as planned.
     */
    fn run_at(&self, at: Duration) -> Option<(usize, Range<usize>)> {
        let index = self.current.step_index_at(at)?;
        let planned = self.planned_index_at(at)?;
        let run = self.planned.run_of(planned);
        Some((index + run.end.saturating_sub(planned), run))
    }

    fn lay_out(&mut self) {
        self.layout = Some(
            self.origins
                .iter()
                .enumerate()
                .filter_map(|(index, origin)| {
                    let step = self.current.step(index)?;
                    Some(LiveStep {
                        start: step.start,
                        end: step.end,
                        planned: origin.planned,
                        added: origin.added.clone(),
                    })
                })
                .collect(),
        );
    }
}

fn origins(planned: Range<usize>) -> Vec<Origin> {
    planned
        .map(|planned| Origin {
            planned,
            added: vec![],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::{
        target::Target,
        workout_parser::{Block, Cue, Workout},
    };

    #[test]
    fn a_plan_nobody_changed_has_no_layout() {
        let live = LivePlan::new(WorkoutPlan::new(&[steady(60, 1.0)], 200));

        assert_eq!(live.layout(), None);
        assert_eq!(live.plan(), &WorkoutPlan::new(&[steady(60, 1.0)], 200));
    }

    #[test]
    fn added_time_makes_the_step_longer_and_the_rest_later() {
        let mut live = LivePlan::new(WorkoutPlan::new(&[steady(60, 1.0), steady(30, 0.5)], 200));

        assert!(live.add_time(secs(10), secs(30)));
        assert!(live.add_time(secs(20), secs(30)));
        assert!(live.add_time(secs(100), secs(5)));

        assert_eq!(
            segments(&live),
            [(0, 125, Target::Power(200)), (125, 155, Target::Power(100))]
        );
        let layout = live.layout().unwrap();
        assert_eq!(
            layout[0].added,
            [
                AddedTime {
                    at: secs(10),
                    length: secs(60)
                },
                AddedTime {
                    at: secs(100),
                    length: secs(5)
                }
            ]
        );
        assert_eq!((layout[1].start, layout[1].planned), (secs(125), 1));
    }

    #[test]
    fn a_ramp_stays_at_its_power_for_the_time_added_and_then_goes_on() {
        let ramp = Block::Ramp {
            duration_ms: 30_000,
            power_low: 0.5,
            power_high: 0.55,
            cadence: None,
        };
        let mut live = LivePlan::new(WorkoutPlan::new(&[ramp], 200));

        assert!(live.add_time(secs(12), secs(20)));

        assert_eq!(
            segments(&live),
            [
                (0, 10, Target::Power(100)),
                (10, 40, Target::Power(105)),
                (40, 50, Target::Power(110)),
            ]
        );
        assert_eq!(live.layout().unwrap().len(), 1);
    }

    #[test]
    fn an_on_or_off_part_is_repeated_as_a_pair_after_the_off_part() {
        for at in [5, 35] {
            let mut live = LivePlan::new(WorkoutPlan::new(
                &[intervals(2, 30, 10), steady(60, 0.4)],
                200,
            ));

            assert_eq!(live.repeat_length(secs(at)), secs(40));
            assert!(live.repeat(secs(at)));

            assert_eq!(origins_of(&live), [0, 1, 0, 1, 2, 3, 4], "at {at} s");
            assert_eq!(live.plan().total(), secs(180));
        }
    }

    #[test]
    fn a_repeat_can_be_repeated_and_added_time_is_not() {
        let mut live = LivePlan::new(WorkoutPlan::new(&[intervals(1, 30, 10)], 200));

        assert!(live.repeat(secs(5)));
        assert!(live.add_time(secs(45), secs(20)));
        // In the copy's off part, 40 s + 50 s on.
        assert!(live.repeat(secs(92)));

        assert_eq!(origins_of(&live), [0, 1, 0, 1, 0, 1]);
        assert_eq!(live.plan().total(), secs(40 + 60 + 40));
        assert_eq!(live.layout().unwrap()[4].added, []);
    }

    #[test]
    fn a_step_in_a_group_repeats_the_groups_run_and_an_interval_in_it_only_its_pair() {
        let set = Block::Repeat {
            repeat: 2,
            blocks: vec![intervals(2, 15, 45), steady(300, 0.4)],
        };
        let plan = WorkoutPlan::new(&[set, steady(60, 0.4)], 200);

        let mut sprint = LivePlan::new(plan.clone());
        assert!(sprint.repeat(secs(1)));
        assert_eq!(
            origins_of(&sprint),
            [0, 1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
        );
        // The rest after it still means its whole set, as planned.
        assert!(sprint.repeat(secs(200)));
        assert_eq!(
            origins_of(&sprint),
            [0, 1, 0, 1, 2, 3, 4, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
        );
        assert_eq!(sprint.repeat_length(secs(200)), secs(420));
    }

    #[test]
    fn a_step_outside_a_repeat_is_repeated_alone_also_the_last() {
        let mut live = LivePlan::new(WorkoutPlan::new(&[steady(60, 1.0), steady(30, 0.5)], 200));

        assert!(live.repeat(secs(70)));
        assert!(live.repeat(secs(0)));

        assert_eq!(origins_of(&live), [0, 0, 1, 1]);
        assert_eq!(live.plan().total(), secs(180));
        assert!(!live.repeat(secs(180)));
        assert!(!live.add_time(secs(180), secs(1)));
    }

    #[test]
    fn cues_ahead_come_later_and_come_again_with_a_repeat() {
        let cue = |block, seconds: u64, message: &str| Cue {
            block,
            offset_ms: seconds * 1_000,
            message: message.to_owned(),
            duration_ms: None,
        };
        let workout = Workout {
            name: "Cues".to_owned(),
            blocks: vec![steady(60, 1.0), steady(60, 0.5)],
            cues: vec![cue(0, 0, "Go"), cue(0, 55, "Nearly"), cue(1, 20, "Easy")],
        };
        let mut live = LivePlan::new(WorkoutPlan::of_workout(&workout, 200));

        live.add_time(secs(5), secs(30));
        live.repeat(secs(6));

        let shown: Vec<_> = live
            .plan()
            .cues()
            .iter()
            .map(|cue| (cue.start.as_secs(), cue.end.as_secs(), cue.message.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                (0, 10, "Go"),
                (85, 90, "Nearly"),
                (90, 100, "Go"),
                (145, 155, "Nearly"),
                (170, 180, "Easy"),
            ]
        );
    }

    #[test]
    fn a_workout_gets_no_longer_than_a_day() {
        let mut live = LivePlan::new(WorkoutPlan::new(&[steady(60, 1.0)], 200));

        assert!(!live.add_time(secs(1), MAX_TOTAL));
        assert!(live.add_time(secs(1), MAX_TOTAL - secs(60)));
        assert!(!live.repeat(secs(1)));

        assert_eq!(live.plan().total(), MAX_TOTAL);
    }

    proptest! {
        #[test]
        fn changes_leave_what_was_ridden_and_a_contiguous_plan(
            changes in proptest::collection::vec((0..700u64, 0..90u64), 1..12),
        ) {
            let plan = WorkoutPlan::new(
                &[
                    // 12 steps of 5 s, so whole seconds compare exactly.
                    Block::Ramp { duration_ms: 60_000, power_low: 0.4, power_high: 0.675, cadence: None },
                    Block::Repeat { repeat: 2, blocks: vec![intervals(2, 20, 40), steady(50, 0.4)] },
                    steady(100, 0.5),
                ],
                200,
            );
            let mut live = LivePlan::new(plan);
            let mut now = 0;
            for (forward, add) in changes {
                now += forward / 4;
                let before = segments(&live);
                let total = live.plan().total();
                let at = secs(now);
                // 0 s stands for a repeat.
                let added = if add == 0 { live.repeat_length(at) } else { secs(add) };
                let changed = if add == 0 { live.repeat(at) } else { live.add_time(at, added) };

                prop_assert_eq!(changed, at < total);
                if changed {
                    prop_assert_eq!(live.plan().total(), total + added);
                }
                let after = segments(&live);
                let mut end = 0;
                for (start, segment_end, _) in &after {
                    prop_assert_eq!(*start, end);
                    prop_assert!(segment_end > start);
                    end = *segment_end;
                }
                for (before, after) in before.iter().zip(&after).filter(|(s, _)| s.0 <= now) {
                    prop_assert_eq!((before.0, before.2), (after.0, after.2));
                }
                if let Some(layout) = live.layout() {
                    prop_assert_eq!(layout.len(), live.plan().step_count());
                    for (index, step) in layout.iter().enumerate() {
                        let planned = live.planned.step(step.planned).unwrap();
                        let added: Duration = step.added.iter().map(|added| added.length).sum();
                        prop_assert_eq!(step.end - step.start, planned.end - planned.start + added);
                        prop_assert_eq!(live.plan().step(index).unwrap().start, step.start);
                    }
                }
            }
        }
    }

    fn origins_of(live: &LivePlan) -> Vec<usize> {
        live.layout().unwrap().iter().map(|s| s.planned).collect()
    }

    fn segments(live: &LivePlan) -> Vec<(u64, u64, Target)> {
        live.plan()
            .segments()
            .iter()
            .map(|s| (s.start.as_secs(), s.end.as_secs(), s.target))
            .collect()
    }

    fn intervals(repeat: u8, on_secs: u64, off_secs: u64) -> Block {
        Block::Interval {
            repeat,
            on_power: 1.2,
            on_duration_ms: on_secs * 1_000,
            on_cadence: None,
            off_power: 0.5,
            off_duration_ms: off_secs * 1_000,
            off_cadence: None,
        }
    }

    fn steady(duration_secs: u64, power: f64) -> Block {
        Block::SteadyState {
            duration_ms: duration_secs * 1_000,
            power,
            cadence: None,
        }
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }
}
