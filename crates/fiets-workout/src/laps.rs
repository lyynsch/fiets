//! When a ride was in which step of its workout: a lap per step ridden, for the FIT file.

use std::ops::Range;
use std::time::Duration;

use crate::live_plan::{LivePlan, MAX_TOTAL};
use crate::plan::WorkoutPlan;
use crate::record::{Recording, WorkoutRecord};
use crate::runner::StepAction;

/**
 * A step ridden for less is no lap of its own: FIT times are whole seconds, and a step skipped
 * while paused wasn't ridden at all. Its time goes to the lap after it.
 */
const MIN_LAP_MS: u64 = 1_000;

/**
 * A step as it was ridden. Times are ms since the start, pauses included. The laps are
 * contiguous and cover the whole ride.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lap {
    pub start_ms: u64,
    pub end_ms: u64,
    /** Index of the plan's step that it is, or repeats; None for a ride without a step ridden */
    pub step: Option<usize>,
}

/**
 * The laps of a ride of `plan`, the plan of the recording's workout. At least one.
 */
pub fn laps(record: &WorkoutRecord, plan: &WorkoutPlan) -> Vec<Lap> {
    let recording = &record.recording;
    let steps = RiddenSteps::of(record, plan);

    let mut laps: Vec<Lap> = vec![];
    let mut start_ms = 0;
    for (step, end_ms) in steps.ends(record) {
        let ridden_ms = recording
            .workout_ms(end_ms)
            .saturating_sub(recording.workout_ms(start_ms));
        if ridden_ms >= MIN_LAP_MS {
            laps.push(Lap {
                start_ms,
                end_ms,
                step: Some(step),
            });
            start_ms = end_ms;
        }
    }
    match laps.last_mut() {
        Some(last) => last.end_ms = record.elapsed_ms,
        None => laps.push(Lap {
            start_ms: 0,
            end_ms: record.elapsed_ms,
            step: None,
        }),
    }
    laps
}

/** A step in the workout as it was in the end, with what the rider added */
#[derive(Debug, Clone, Copy)]
struct RiddenStep {
    start_ms: u64,
    end_ms: u64,
    planned: usize,
}

struct RiddenSteps(Vec<RiddenStep>);

impl RiddenSteps {
    /**
     * Makes the rider's changes to the plan again. They only change what is ahead of them, so
     * the plan after the last one also says where the steps before it were.
     */
    fn of(record: &WorkoutRecord, plan: &WorkoutPlan) -> RiddenSteps {
        let recording = &record.recording;
        let mut live = LivePlan::new(plan.clone());
        // The held step's start, and the time ridden when the hold began
        let mut held: Option<(u64, u64)> = None;
        for change in &recording.step_changes {
            let ridden_ms = recording.workout_ms(change.at_ms);
            let step_ms = change.step.start_ms;
            match change.action {
                StepAction::Extended { by_ms } => add_time(&mut live, step_ms, by_ms),
                StepAction::Held => held = Some((step_ms, ridden_ms)),
                StepAction::LetGo => {
                    if let Some((held_step_ms, from_ms)) = held.take() {
                        add_time(&mut live, held_step_ms, ridden_ms.saturating_sub(from_ms));
                    }
                }
                StepAction::Repeated { .. } => {
                    if let Some(step) = RiddenSteps::in_plan(&live).nearest(step_ms) {
                        live.repeat(Duration::from_millis(step.start_ms));
                    }
                }
                // Skips are in the recording's own list.
                StepAction::Skipped { .. }
                | StepAction::OffsetChanged(_)
                | StepAction::ErgOff { .. }
                | StepAction::ErgOn => {}
            }
        }
        // Held until the ride ended.
        if let Some((step_ms, from_ms)) = held {
            let held_ms = record.workout_ms().saturating_sub(from_ms);
            add_time(&mut live, step_ms, held_ms);
        }
        RiddenSteps::in_plan(&live)
    }

    fn in_plan(live: &LivePlan) -> RiddenSteps {
        let plan = live.plan();
        RiddenSteps(
            (0..plan.step_count())
                .filter_map(|index| {
                    let step = plan.step(index)?;
                    Some(RiddenStep {
                        start_ms: millis(step.start),
                        end_ms: millis(step.end),
                        planned: live.planned_index_at(step.start)?,
                    })
                })
                .collect(),
        )
    }

    /**
     * Each step the ride was in, by its index in the plan as made, and when it ended, in ms
     * since the start.
     */
    fn ends(&self, record: &WorkoutRecord) -> Vec<(usize, u64)> {
        let recording = &record.recording;
        let mut ends = vec![];
        let mut from = 0;
        let mut from_t_ms = 0;
        for skip in &recording.skips {
            let to = self.nearest_index(skip.to_ms).unwrap_or(from);
            self.push_ends(&mut ends, recording, from..to, from_t_ms..skip.at_ms);
            from = to;
            from_t_ms = skip.at_ms;
        }
        let rest = from..self.0.len();
        self.push_ends(&mut ends, recording, rest, from_t_ms..record.elapsed_ms);
        ends
    }

    /**
     * The steps ridden one after the other in `time`, from the start of the first of `steps`
     * on. The last one ends with `time`, whatever was left of it.
     */
    fn push_ends(
        &self,
        ends: &mut Vec<(usize, u64)>,
        recording: &Recording,
        steps: Range<usize>,
        time: Range<u64>,
    ) {
        let steps = self.0.get(steps).unwrap_or_default();
        let (Some(first), Some(last)) = (steps.first(), steps.len().checked_sub(1)) else {
            return;
        };
        let ridden_before = recording.workout_ms(time.start);
        let ridden_after = recording.workout_ms(time.end);
        for (index, step) in steps.iter().enumerate() {
            let ridden_ms =
                ridden_before.saturating_add(step.end_ms.saturating_sub(first.start_ms));
            if index == last || ridden_ms >= ridden_after {
                ends.push((step.planned, time.end));
                return;
            }
            ends.push((step.planned, recording.t_ms_at(ridden_ms)));
        }
    }

    /**
     * The step that starts at `start_ms`. The recorder stamps a hold's start and end some ms
     * after the runner's clock, so a step after it may be off by as much.
     */
    fn nearest(&self, start_ms: u64) -> Option<RiddenStep> {
        self.0.get(self.nearest_index(start_ms)?).copied()
    }

    fn nearest_index(&self, start_ms: u64) -> Option<usize> {
        (0..self.0.len()).min_by_key(|&index| {
            self.0
                .get(index)
                .map(|step| step.start_ms.abs_diff(start_ms))
        })
    }
}

/**
 * Makes the step that starts at `step_ms` longer. Where in it doesn't matter for its lap. No
 * more than fits in `MAX_TOTAL`: a hold that ran out is let go a moment after the last of it fit.
 */
fn add_time(live: &mut LivePlan, step_ms: u64, by_ms: u64) {
    if let Some(step) = RiddenSteps::in_plan(live).nearest(step_ms) {
        let left = MAX_TOTAL.saturating_sub(live.plan().total());
        live.add_time(
            Duration::from_millis(step.start_ms),
            Duration::from_millis(by_ms).min(left),
        );
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use tokio::sync::mpsc;
    use tokio::time::{sleep, Instant};

    use super::*;
    use crate::record::{RecordBuilder, RecordEnd, RecordingEvent, RecordingStart};
    use crate::runner::{Command, WorkoutHandle};
    use crate::testing::RecordingSink;
    use crate::workout_parser::{Block, Workout};

    const FTP: u16 = 200;

    #[tokio::test(start_paused = true)]
    async fn each_step_is_a_lap_and_a_pause_belongs_to_the_step_it_was_in() {
        let laps = ride(vec![
            (10, Command::Pause),
            (25, Command::Resume),
            // 10 + 20 s ridden: the first step ends at 45 s
        ])
        .await;

        assert_eq!(
            laps,
            [
                (0, 45, Some(0)),
                (45, 55, Some(1)),
                (55, 85, Some(2)),
                (85, 95, Some(3)),
                (95, 155, Some(4)),
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_skipped_step_ends_early_and_one_skipped_while_paused_is_no_lap() {
        let laps = ride(vec![
            (12, Command::SkipStep { from: secs(0) }),
            (15, Command::Pause),
            (17, Command::SkipStep { from: secs(30) }),
            (20, Command::SkipStep { from: secs(40) }),
            (25, Command::Resume),
        ])
        .await;

        assert_eq!(
            laps,
            [
                (0, 12, Some(0)),
                (12, 17, Some(1)),
                (17, 35, Some(3)),
                (35, 95, Some(4))
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_extended_a_held_and_a_repeated_step_are_as_long_as_they_were_ridden() {
        let laps = ride(vec![
            (
                5,
                Command::ExtendStep {
                    step: secs(0),
                    by: secs(30),
                },
            ),
            // In the first off part, 60 to 70 s
            (
                62,
                Command::SetHold {
                    step: secs(60),
                    held: true,
                },
            ),
            (64, Command::RepeatStep { step: secs(60) }),
            (70, Command::Pause),
            (75, Command::Resume),
            (
                87,
                Command::SetHold {
                    step: secs(60),
                    held: false,
                },
            ),
        ])
        .await;

        // Held for 20 s ridden and paused 5 s, so the off part ends at 95 s.
        assert_eq!(
            laps,
            [
                (0, 60, Some(0)),
                (60, 95, Some(1)),
                (95, 125, Some(0)),
                (125, 135, Some(1)),
                (135, 165, Some(2)),
                (165, 175, Some(3)),
                (175, 235, Some(4)),
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_ride_stopped_in_a_held_step_ends_with_its_lap() {
        let laps = ride(vec![
            (
                5,
                Command::SetHold {
                    step: secs(0),
                    held: true,
                },
            ),
            (100, Command::Stop),
        ])
        .await;

        assert_eq!(laps, [(0, 100, Some(0))]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_hold_that_ran_out_counts_as_far_as_it_fit() {
        let step = secs(0);
        // The blocks take 140 s, so this leaves 10 s to hold.
        let by = MAX_TOTAL - secs(150);
        let laps = ride(vec![
            (1, Command::ExtendStep { step, by }),
            (5, Command::SetHold { step, held: true }),
            (20, Command::SkipStep { from: step }),
        ])
        .await;

        assert_eq!(
            laps,
            [
                (0, 20, Some(0)),
                (20, 30, Some(1)),
                (30, 60, Some(2)),
                (60, 70, Some(3)),
                (70, 130, Some(4)),
            ]
        );
    }

    #[test]
    fn a_ride_of_nothing_is_one_lap_without_a_step() {
        let record = builder(vec![]).finish(RecordEnd::Stopped, 5_000);

        assert_eq!(
            laps(&record, &WorkoutPlan::new(&[], FTP)),
            [Lap {
                start_ms: 0,
                end_ms: 5_000,
                step: None
            }]
        );
    }

    proptest! {
        #[test]
        fn laps_cover_the_ride_whatever_was_recorded(
            events in proptest::collection::vec((0..40_000u64, 0..6u8, 0..200_000u64), 0..20),
            rest_ms in 0..200_000u64,
        ) {
            use crate::runner::{StepRef, WorkoutEvent};
            let mut builder = builder(blocks());
            let mut t_ms = 0;
            for (after_ms, kind, ms) in events {
                t_ms += after_ms;
                let change = |action| WorkoutEvent::StepChanged {
                    step: StepRef { planned: 0, start_ms: ms },
                    action,
                };
                let event = match kind {
                    0 => WorkoutEvent::Paused,
                    1 => WorkoutEvent::Resumed,
                    2 => WorkoutEvent::Skipped { to_ms: ms },
                    3 => change(StepAction::Extended { by_ms: ms }),
                    4 => change(StepAction::Held),
                    _ => change(StepAction::Repeated { by_ms: ms }),
                };
                builder.apply(t_ms, &RecordingEvent::Workout(event));
            }
            let record = builder.finish(RecordEnd::Stopped, t_ms + rest_ms);

            let laps = laps(&record, &WorkoutPlan::new(&blocks(), FTP));

            prop_assert_eq!(laps[0].start_ms, 0);
            prop_assert_eq!(laps[laps.len() - 1].end_ms, record.elapsed_ms);
            for pair in laps.windows(2) {
                prop_assert_eq!(pair[0].end_ms, pair[1].start_ms);
                prop_assert!(pair[0].end_ms - pair[0].start_ms >= MIN_LAP_MS);
            }
        }
    }

    /**
     * Rides `blocks` with the real runner, each command at its time (s), and gives the laps in
     * s: 30 s on, 10 s off, twice, then 60 s.
     */
    async fn ride(commands: Vec<(u64, Command)>) -> Vec<(u64, u64, Option<usize>)> {
        let plan = WorkoutPlan::new(&blocks(), FTP);
        let (events_tx, mut events) = mpsc::unbounded_channel();
        let started = Instant::now();
        let handle = WorkoutHandle::start_observed(plan.clone(), RecordingSink::new(), events_tx);
        let sender = handle.commands();
        tokio::spawn(async move {
            for (at, command) in commands {
                sleep(secs(at).saturating_sub(started.elapsed())).await;
                sender.send(command).await.unwrap();
            }
        });

        let mut builder = builder(blocks());
        while let Some(event) = events.recv().await {
            let t_ms = millis(started.elapsed());
            builder.apply(t_ms, &RecordingEvent::Workout(event));
        }
        let elapsed_ms = builder.last_t_ms();
        let record = builder.finish(RecordEnd::Finished, elapsed_ms);
        laps(&record, &plan)
            .into_iter()
            .map(|lap| (seconds(lap.start_ms), seconds(lap.end_ms), lap.step))
            .collect()
    }

    /** Rounded: tokio's timer is precise to a ms */
    fn seconds(ms: u64) -> u64 {
        (ms + 500) / 1_000
    }

    fn builder(blocks: Vec<Block>) -> RecordBuilder {
        RecordBuilder::new(RecordingStart {
            workout: Workout {
                name: "W".into(),
                blocks,
                cues: vec![],
            },
            ftp_w: FTP,
            started_at: 0,
        })
    }

    fn blocks() -> Vec<Block> {
        vec![
            Block::Interval {
                repeat: 2,
                on_power: 1.2,
                on_duration_ms: 30_000,
                on_cadence: None,
                off_power: 0.5,
                off_duration_ms: 10_000,
                off_cadence: None,
            },
            Block::SteadyState {
                duration_ms: 60_000,
                power: 0.6,
                cadence: None,
            },
        ]
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }
}
