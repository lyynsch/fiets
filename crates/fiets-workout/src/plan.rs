use std::ops::Range;
use std::time::Duration;

use crate::target::Target;

use super::workout_parser::{block_starts_ms, Block, Cue, Workout};

/** W between two steps of a ramp. */
pub const POWER_STEP_WIDTH: u16 = 5;
/** How long a cue without a duration of its own is shown, ms, unless the next comes first */
pub const DEFAULT_CUE_MS: u64 = 10_000;

/**
 * One target for a span of the workout. `start` and `end` are offsets from the start of the
 * workout, `start < end`.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub start: Duration,
    pub end: Duration,
    pub target: Target,
    /** rpm, the rider's cadence target beside `target`; None for none */
    pub cadence: Option<u16>,
}

/**
 * A cue's message and when it is shown, offsets from the start of the workout, `start < end`.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueSpan {
    pub start: Duration,
    pub end: Duration,
    pub message: String,
}

/**
 * What the rider knows as an interval: a steady block, a ramp with all its segments, one on or
 * off part. Offsets from the start of the workout, `start < end`.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub start: Duration,
    pub end: Duration,
}

/** Where a step starts; it ends where the next one starts */
#[derive(Debug, Clone, PartialEq, Eq)]
struct StepStart {
    start: Duration,
    /**
     * The steps, by index in the plan as made, of the one run of the innermost repeat this step
     * is in: an interval's on and off part, a repeat group's blocks once. None outside a repeat.
     */
    run: Option<Range<usize>>,
}

/**
 * What the trainer should do when, on one clock. Segments are contiguous from zero and never
 * empty. Back-to-back segments with the same target stay separate; the writer coalesces them.
 * The cues are shown on the same clock, one at a time, in order.
 */
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkoutPlan {
    segments: Vec<Segment>,
    // In order.
    steps: Vec<StepStart>,
    ftp: u16,
    cues: Vec<CueSpan>,
}

impl WorkoutPlan {
    /**
     * Lays the blocks out back to back. Durations come from a file, so all sums saturate and
     * zero-length segments are skipped.
     */
    pub fn new(blocks: &[Block], ftp: u16) -> WorkoutPlan {
        let mut plan = WorkoutPlan {
            segments: vec![],
            steps: vec![],
            ftp,
            cues: vec![],
        };
        plan.push_blocks(blocks);
        plan
    }

    /** The workout's blocks, as `new` lays them out, and its cues */
    pub fn of_workout(workout: &Workout, ftp: u16) -> WorkoutPlan {
        let mut plan = WorkoutPlan::new(&workout.blocks, ftp);
        plan.cues = cue_spans(&workout.blocks, &workout.cues, plan.total());
        plan
    }

    #[cfg(test)]
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    pub fn cues(&self) -> &[CueSpan] {
        &self.cues
    }

    /** The cue shown at `elapsed`, if any */
    pub fn cue_at(&self, elapsed: Duration) -> Option<&CueSpan> {
        let index = self.cues.partition_point(|cue| cue.end <= elapsed);
        self.cues.get(index).filter(|cue| cue.start <= elapsed)
    }

    /** The first time after `elapsed` a cue appears or goes */
    pub fn next_cue_change(&self, elapsed: Duration) -> Option<Duration> {
        let index = self.cues.partition_point(|cue| cue.end <= elapsed);
        let cue = self.cues.get(index)?;
        Some(if cue.start > elapsed {
            cue.start
        } else {
            cue.end
        })
    }

    /** W, the FTP the powers come from. */
    pub fn ftp(&self) -> u16 {
        self.ftp
    }

    /** End of the last segment, zero for an empty plan. */
    pub fn total(&self) -> Duration {
        self.segments.last().map_or(Duration::ZERO, |s| s.end)
    }

    /** The segment with `start <= elapsed < end`, and its index. None at or after the end. */
    pub fn segment_at(&self, elapsed: Duration) -> Option<(usize, &Segment)> {
        let index = self.segments.partition_point(|s| s.end <= elapsed);
        self.segments
            .get(index)
            .filter(|s| s.start <= elapsed)
            .map(|s| (index, s))
    }

    /** The step with `start <= elapsed < end`. None at or after the end. */
    pub fn step_at(&self, elapsed: Duration) -> Option<Step> {
        self.step(self.step_index_at(elapsed)?)
    }

    /** The index of `step_at`'s step */
    pub(crate) fn step_index_at(&self, elapsed: Duration) -> Option<usize> {
        let next = self.steps.partition_point(|step| step.start <= elapsed);
        let index = next.checked_sub(1)?;
        (elapsed < self.step(index)?.end).then_some(index)
    }

    pub(crate) fn step(&self, index: usize) -> Option<Step> {
        let start = self.steps.get(index)?.start;
        let end = self
            .steps
            .get(index + 1)
            .map_or_else(|| self.total(), |next| next.start);
        Some(Step { start, end })
    }

    /** The segments of the step at `index`: one, or a ramp's */
    pub(crate) fn segments_of(&self, index: usize) -> &[Segment] {
        let Some(step) = self.step(index) else {
            return &[];
        };
        let from = self.segments.partition_point(|s| s.start < step.start);
        let to = self.segments.partition_point(|s| s.start < step.end);
        self.segments.get(from..to).unwrap_or_default()
    }

    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    /** What riding the step at `index` again means: its run of a repeat, or only itself */
    pub(crate) fn run_of(&self, index: usize) -> Range<usize> {
        self.steps
            .get(index)
            .and_then(|step| step.run.clone())
            .unwrap_or(index..index + 1)
    }

    /**
     * Makes the segment at `at`, and so its step, `by` longer. What comes after `at` comes later:
     * the next segments and steps, and the cues not shown yet.
     */
    pub(crate) fn insert_time(&mut self, at: Duration, by: Duration) {
        let delay = |time: &mut Duration| {
            if *time > at {
                *time = time.saturating_add(by);
            }
        };
        for segment in &mut self.segments {
            delay(&mut segment.start);
            delay(&mut segment.end);
        }
        for step in &mut self.steps {
            delay(&mut step.start);
        }
        for cue in self.cues.iter_mut().filter(|cue| cue.start > at) {
            cue.start = cue.start.saturating_add(by);
            cue.end = cue.end.saturating_add(by);
        }
    }

    /**
     * Puts a copy of the steps `run` of `planned`, with their cues, before the step at `index`
     * (at the end when there is none). What comes from there on comes later.
     */
    pub(crate) fn insert_steps(&mut self, index: usize, planned: &WorkoutPlan, run: Range<usize>) {
        let (Some(first), Some(last)) = (
            planned.step(run.start),
            run.end.checked_sub(1).and_then(|last| planned.step(last)),
        ) else {
            return;
        };
        let at = self.step(index).map_or(self.total(), |step| step.start);
        let length = last.end.saturating_sub(first.start);
        let delay = |time: Duration| time.saturating_add(length);
        let copied = |time: Duration| time.saturating_sub(first.start).saturating_add(at);
        let in_run = |start: Duration| (first.start..last.end).contains(&start);

        let position = self.segments.partition_point(|s| s.start < at);
        for segment in self.segments.iter_mut().skip(position) {
            segment.start = delay(segment.start);
            segment.end = delay(segment.end);
        }
        let segments = planned.segments.iter().filter(|s| in_run(s.start));
        self.segments.splice(
            position..position,
            segments.map(|s| Segment {
                start: copied(s.start),
                end: copied(s.end),
                ..*s
            }),
        );

        for step in self.steps.iter_mut().skip(index) {
            step.start = delay(step.start);
        }
        let steps = planned.steps.iter().filter(|s| in_run(s.start));
        self.steps.splice(
            index..index,
            steps.map(|s| StepStart {
                start: copied(s.start),
                run: s.run.clone(),
            }),
        );

        let position = self.cues.partition_point(|cue| cue.start < at);
        for cue in self.cues.iter_mut().skip(position) {
            cue.start = delay(cue.start);
            cue.end = delay(cue.end);
        }
        let cues = planned.cues.iter().filter(|cue| in_run(cue.start));
        self.cues.splice(
            position..position,
            cues.map(|cue| CueSpan {
                start: copied(cue.start),
                end: copied(cue.end),
                message: cue.message.clone(),
            }),
        );
        // One at a time still: a cue that outlasts its step may run into a copied one.
        let mut next = self.total();
        for cue in self.cues.iter_mut().rev() {
            cue.end = cue.end.min(next);
            next = cue.start;
        }
    }

    fn push_blocks(&mut self, blocks: &[Block]) {
        let ftp = self.ftp;
        for block in blocks {
            match block {
                Block::SteadyState {
                    duration_ms,
                    power,
                    cadence,
                } => {
                    self.push_step(*duration_ms, Target::Power(watts(ftp, *power)), *cadence);
                }
                Block::Ramp {
                    duration_ms,
                    power_low,
                    power_high,
                    cadence,
                } => {
                    self.push_ramp(
                        *duration_ms,
                        watts(ftp, *power_low),
                        watts(ftp, *power_high),
                        *cadence,
                    );
                }
                Block::Interval {
                    repeat,
                    on_power,
                    on_duration_ms,
                    on_cadence,
                    off_power,
                    off_duration_ms,
                    off_cadence,
                } => {
                    let on = Target::Power(watts(ftp, *on_power));
                    let off = Target::Power(watts(ftp, *off_power));
                    for _ in 0..*repeat {
                        let from = self.steps.len();
                        self.push_step(*on_duration_ms, on, *on_cadence);
                        self.push_step(*off_duration_ms, off, *off_cadence);
                        self.end_run(from);
                    }
                }
                Block::FreeRide {
                    duration_ms,
                    cadence,
                } => self.push_step(*duration_ms, Target::Free, *cadence),
                Block::Resistance {
                    duration_ms,
                    percent,
                    cadence,
                } => self.push_step(*duration_ms, Target::Resistance(*percent), *cadence),
                Block::Repeat { repeat, blocks } => {
                    for _ in 0..*repeat {
                        let from = self.steps.len();
                        self.push_blocks(blocks);
                        self.end_run(from);
                    }
                }
            }
        }
    }

    /** The steps from `from` on are one run of a repeat; those of a repeat in it keep theirs */
    fn end_run(&mut self, from: usize) {
        let to = self.steps.len();
        for step in self.steps.iter_mut().skip(from) {
            step.run.get_or_insert(from..to);
        }
    }

    /**
     * A ramp has `1 + |high - low| / POWER_STEP_WIDTH` steps. It starts at `low` and moves
     * `POWER_STEP_WIDTH` W per step toward `high`, in both directions (a cooldown ramps down).
     * Step `k` of `n` covers `[d·k/n, d·(k+1)/n)`, so the steps add up to exactly `d`.
     */
    fn push_ramp(&mut self, duration_ms: u64, low: u16, high: u16, cadence: Option<u16>) {
        let step_count = 1 + u64::from(low.abs_diff(high) / POWER_STEP_WIDTH);
        let offset = |k: u64| {
            // offset(k) <= duration_ms, so the cast back to u64 is lossless.
            (u128::from(duration_ms) * u128::from(k) / u128::from(step_count)) as u64
        };

        self.start_step(duration_ms);
        let mut power = low;
        for k in 0..step_count {
            self.push(offset(k + 1) - offset(k), Target::Power(power), cadence);
            power = if high >= low {
                power.saturating_add(POWER_STEP_WIDTH)
            } else {
                power.saturating_sub(POWER_STEP_WIDTH)
            };
        }
    }

    /** A step of one segment */
    fn push_step(&mut self, duration_ms: u64, target: Target, cadence: Option<u16>) {
        self.start_step(duration_ms);
        self.push(duration_ms, target, cadence);
    }

    /** A step without a duration is none. */
    fn start_step(&mut self, duration_ms: u64) {
        if duration_ms > 0 {
            self.steps.push(StepStart {
                start: self.total(),
                run: None,
            });
        }
    }

    fn push(&mut self, duration_ms: u64, target: Target, cadence: Option<u16>) {
        let start = self.total();
        let end = start.saturating_add(Duration::from_millis(duration_ms));
        if end > start {
            self.segments.push(Segment {
                start,
                end,
                target,
                cadence,
            });
        }
    }
}

/**
 * When each cue is shown: from its time for its duration (`DEFAULT_CUE_MS` if it has none),
 * cut short by the next one and by the end. Cues at the same time are shown together, a line
 * each.
 */
fn cue_spans(blocks: &[Block], cues: &[Cue], total: Duration) -> Vec<CueSpan> {
    let starts = block_starts_ms(blocks);
    let mut timed: Vec<(Duration, Duration, &str)> = cues
        .iter()
        .filter_map(|cue| {
            let start = starts.get(cue.block)?.saturating_add(cue.offset_ms);
            let end = start.saturating_add(cue.duration_ms.unwrap_or(DEFAULT_CUE_MS));
            Some((
                Duration::from_millis(start),
                Duration::from_millis(end),
                cue.message.as_str(),
            ))
        })
        .collect();
    // Stable: cues at the same time keep their order.
    timed.sort_by_key(|&(start, _, _)| start);

    let mut spans: Vec<CueSpan> = vec![];
    for (start, end, message) in timed {
        match spans.last_mut() {
            Some(last) if last.start == start => {
                last.message.push('\n');
                last.message.push_str(message);
                last.end = last.end.max(end);
            }
            Some(last) => {
                last.end = last.end.min(start);
                spans.push(CueSpan {
                    start,
                    end,
                    message: message.to_owned(),
                });
            }
            None => spans.push(CueSpan {
                start,
                end,
                message: message.to_owned(),
            }),
        }
    }
    for span in &mut spans {
        span.end = span.end.min(total);
    }
    spans.retain(|span| span.start < span.end);
    spans
}

/**
 * Whether two workouts set the same targets for the same times, however their blocks write it:
 * an interval block or its steps one by one, a warm-up or a ramp, powers that differ by a
 * rounding (0.2 % of FTP at most). A resistance counts as a free ride, which is all a .zwo can
 * say of it: a workout that went through one is still the same.
 */
pub fn same_targets(a: &[Block], b: &[Block]) -> bool {
    /** An FTP that makes 0.1 % of it 1 W */
    const FTP: u16 = 1_000;
    const TOLERANCE_W: u16 = 2;
    let (a, b) = (
        coalesced(WorkoutPlan::new(a, FTP)),
        coalesced(WorkoutPlan::new(b, FTP)),
    );
    a.len() == b.len()
        && a.iter().zip(&b).all(|(a, b)| {
            let same_target = match (a.target, b.target) {
                (Target::Power(x), Target::Power(y)) => x.abs_diff(y) <= TOLERANCE_W,
                (a, b) => a == b,
            };
            same_target && a.start == b.start && a.end == b.end && a.cadence == b.cadence
        })
}

/**
 * The plan's segments, a resistance as a free ride, back-to-back ones with the same target and
 * cadence as one
 */
fn coalesced(plan: WorkoutPlan) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::with_capacity(plan.segments.len());
    for mut segment in plan.segments {
        if let Target::Resistance(_) = segment.target {
            segment.target = Target::Free;
        }
        match segments.last_mut() {
            Some(last) if last.target == segment.target && last.cadence == segment.cadence => {
                last.end = segment.end;
            }
            _ => segments.push(segment),
        }
    }
    segments
}

/**
 * `floor(ftp × fraction)`. The `as` cast saturates: negative fractions and NaN give 0, huge
 * ones give `u16::MAX`.
 */
fn watts(ftp: u16, fraction: f64) -> u16 {
    (f64::from(ftp) * fraction).floor() as u16
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::workout_parser::WorkoutParser;

    #[test]
    fn each_interval_part_and_each_whole_ramp_is_a_step() {
        let blocks = [
            Block::Ramp {
                duration_ms: 10_000,
                power_low: 0.5,
                power_high: 1.0,
                cadence: None,
            },
            Block::FreeRide {
                duration_ms: 0,
                cadence: None,
            },
            Block::Repeat {
                repeat: 2,
                blocks: vec![Block::Interval {
                    repeat: 1,
                    on_power: 1.0,
                    on_duration_ms: 3_000,
                    on_cadence: None,
                    off_power: 0.5,
                    off_duration_ms: 2_000,
                    off_cadence: None,
                }],
            },
        ];
        let plan = WorkoutPlan::new(&blocks, 200);
        let step_at = |ms| {
            plan.step_at(Duration::from_millis(ms))
                .map(|step| (step.start.as_millis(), step.end.as_millis()))
        };

        assert_eq!(step_at(0), Some((0, 10_000)));
        assert_eq!(step_at(9_999), Some((0, 10_000)));
        assert_eq!(step_at(10_000), Some((10_000, 13_000)));
        assert_eq!(step_at(13_000), Some((13_000, 15_000)));
        assert_eq!(step_at(19_999), Some((18_000, 20_000)));
        assert_eq!(step_at(20_000), None);
        assert_eq!(WorkoutPlan::new(&[], 200).step_at(Duration::ZERO), None);
    }

    #[test]
    fn cues_are_timed_from_their_blocks_start_and_shown_until_the_next() {
        let steady = |seconds: u64| Block::SteadyState {
            duration_ms: seconds * 1_000,
            power: 0.5,
            cadence: None,
        };
        let cue = |block: usize, seconds: u64, message: &str, duration_ms: Option<u64>| Cue {
            block,
            offset_ms: seconds * 1_000,
            message: message.into(),
            duration_ms,
        };
        let workout = Workout {
            name: "W".into(),
            blocks: vec![steady(60), steady(60)],
            cues: vec![
                cue(0, 0, "Go", None),
                cue(0, 5, "Spin up", Some(30_000)),
                cue(0, 50, "Soon harder", None),
                cue(1, 0, "Harder", Some(3_000)),
                cue(1, 0, "Stay seated", None),
                cue(1, 55, "Done", None),
            ],
        };

        let plan = WorkoutPlan::of_workout(&workout, 200);

        let spans: Vec<_> = plan
            .cues()
            .iter()
            .map(|cue| (cue.start.as_secs(), cue.end.as_secs(), cue.message.as_str()))
            .collect();
        assert_eq!(
            spans,
            vec![
                (0, 5, "Go"),
                (5, 35, "Spin up"),
                (50, 60, "Soon harder"),
                (60, 70, "Harder\nStay seated"),
                (115, 120, "Done"),
            ]
        );
        let message_at = |at| plan.cue_at(secs(at)).map(|cue| cue.message.as_str());
        assert_eq!(message_at(4), Some("Go"));
        assert_eq!(message_at(35), None);
        assert_eq!(message_at(119), Some("Done"));
        assert_eq!(plan.next_cue_change(secs(0)), Some(secs(5)));
        assert_eq!(plan.next_cue_change(secs(40)), Some(secs(50)));
        assert_eq!(plan.next_cue_change(secs(115)), Some(secs(120)));
        assert_eq!(plan.next_cue_change(secs(120)), None);
    }

    #[test]
    fn the_same_targets_written_differently_are_the_same() {
        let steady = |seconds: u64, power: f64| Block::SteadyState {
            duration_ms: seconds * 1_000,
            power,
            cadence: None,
        };
        let interval = Block::Interval {
            repeat: 2,
            on_power: 1.05,
            on_duration_ms: 60_000,
            on_cadence: None,
            off_power: 0.5,
            off_duration_ms: 60_000,
            off_cadence: None,
        };
        let steps = [
            steady(60, 1.05),
            steady(60, 0.5),
            steady(60, 1.049_999),
            steady(30, 0.5),
            steady(30, 0.5),
        ];

        assert!(same_targets(std::slice::from_ref(&interval), &steps));
        assert!(!same_targets(std::slice::from_ref(&interval), &steps[..4]));
        assert!(!same_targets(&[interval], &[steady(240, 0.8)]));
        assert!(!same_targets(&[steady(60, 0.8)], &[steady(60, 0.81)]));
    }

    #[test]
    fn a_resistance_is_a_target_of_its_own_but_the_same_as_a_free_ride_elsewhere() {
        let resistance = |percent| Block::Resistance {
            duration_ms: 10_000,
            percent,
            cadence: None,
        };
        let free = |seconds: u64| Block::FreeRide {
            duration_ms: seconds * 1_000,
            cadence: None,
        };
        let blocks = [resistance(40), resistance(60), free(10)];

        assert_eq!(
            spans(&WorkoutPlan::new(&blocks, 200)),
            vec![
                (0, 10, Target::Resistance(40)),
                (10, 20, Target::Resistance(60)),
                (20, 30, Target::Free),
            ]
        );
        assert!(same_targets(&blocks, &[free(30)]));
        assert!(!same_targets(&blocks, &[free(20)]));
    }

    #[test]
    fn intervals_alternate_on_and_off_on_one_clock() {
        let block = Block::Interval {
            repeat: 3,
            on_power: 1.0,
            on_duration_ms: 30_000,
            off_power: 0.5,
            off_duration_ms: 120_000,
            on_cadence: None,
            off_cadence: None,
        };

        let plan = WorkoutPlan::new(&[block], 250);

        assert_eq!(
            spans(&plan),
            vec![
                (0, 30, Target::Power(250)),
                (30, 150, Target::Power(125)),
                (150, 180, Target::Power(250)),
                (180, 300, Target::Power(125)),
                (300, 330, Target::Power(250)),
                (330, 450, Target::Power(125)),
            ]
        );
    }

    #[test]
    fn a_repeat_group_lays_its_blocks_out_again_and_again() {
        let blocks = [
            Block::Repeat {
                repeat: 2,
                blocks: vec![
                    Block::SteadyState {
                        duration_ms: 60_000,
                        power: 1.0,
                        cadence: Some(100),
                    },
                    Block::FreeRide {
                        duration_ms: 30_000,
                        cadence: None,
                    },
                ],
            },
            Block::SteadyState {
                duration_ms: 10_000,
                power: 0.5,
                cadence: Some(85),
            },
        ];

        let plan = WorkoutPlan::new(&blocks, 200);

        assert_eq!(
            spans(&plan),
            vec![
                (0, 60, Target::Power(200)),
                (60, 90, Target::Free),
                (90, 150, Target::Power(200)),
                (150, 180, Target::Free),
                (180, 190, Target::Power(100)),
            ]
        );
        let cadences: Vec<_> = plan.segments().iter().map(|s| s.cadence).collect();
        assert_eq!(cadences, [Some(100), None, Some(100), None, Some(85)]);
        assert_eq!(
            plan.total(),
            Duration::from_millis(
                crate::workout_parser::Workout {
                    name: String::new(),
                    blocks: blocks.to_vec(),
                    cues: vec![],
                }
                .duration_ms()
            )
        );
    }

    #[test]
    fn each_step_of_a_ramp_and_each_part_of_an_interval_has_its_cadence() {
        let blocks = [
            Block::Ramp {
                duration_ms: 10_000,
                power_low: 0.5,
                power_high: 0.55,
                cadence: Some(90),
            },
            Block::Interval {
                repeat: 1,
                on_power: 1.0,
                on_duration_ms: 10_000,
                on_cadence: Some(110),
                off_power: 0.5,
                off_duration_ms: 10_000,
                off_cadence: Some(80),
            },
        ];

        let plan = WorkoutPlan::new(&blocks, 200);

        let cadences: Vec<_> = plan.segments().iter().map(|s| s.cadence).collect();
        assert_eq!(
            cadences,
            [Some(90), Some(90), Some(90), Some(110), Some(80)]
        );
    }

    #[test]
    fn tabata_efforts_start_every_30_seconds() {
        let block = Block::Interval {
            repeat: 8,
            on_power: 1.7,
            on_duration_ms: 20_000,
            off_power: 0.5,
            off_duration_ms: 10_000,
            on_cadence: None,
            off_cadence: None,
        };

        let plan = WorkoutPlan::new(&[block], 200);
        let segments = plan.segments();

        assert_eq!(segments.len(), 16);
        for k in 0..8 {
            assert_eq!(segments[2 * k].start, secs(30 * k as u64));
        }
        assert_eq!(segments[14].start, secs(210));
        assert_eq!(
            (segments[15].start, segments[15].end),
            (secs(230), secs(240))
        );
    }

    #[test]
    fn rising_ramp_steps_up() {
        let block = Block::Ramp {
            duration_ms: 300_000,
            power_low: 0.25,
            power_high: 0.75,
            cadence: None,
        };

        let plan = WorkoutPlan::new(&[block], 180);

        assert_eq!(powers(&plan), (45..=135).step_by(5).collect::<Vec<_>>());
        assert_ramp_timing(&plan, 300_000);
    }

    #[test]
    fn falling_ramp_steps_down() {
        let block = Block::Ramp {
            duration_ms: 300_000,
            power_low: 0.75,
            power_high: 0.25,
            cadence: None,
        };

        let plan = WorkoutPlan::new(&[block], 180);

        assert_eq!(
            powers(&plan),
            (45..=135).rev().step_by(5).collect::<Vec<_>>()
        );
        assert_ramp_timing(&plan, 300_000);
    }

    #[test]
    fn sample_workout_is_contiguous() {
        let xml = include_str!("../../../assets/workouts/sample.xml");
        let blocks = WorkoutParser::new().parse(xml, "sample").unwrap().blocks;

        let plan = WorkoutPlan::new(&blocks, 250);
        let segments = plan.segments();

        assert_eq!(segments[0].start, Duration::ZERO);
        for pair in segments.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
        }
        assert_eq!(plan.total(), secs(3150));
        let free: Vec<_> = segments
            .iter()
            .filter(|s| s.target == Target::Free)
            .collect();
        assert_eq!(free.len(), 1);
        assert_eq!((free[0].start, free[0].end), (secs(1350), secs(1950)));
    }

    #[test]
    fn segment_at_finds_the_segment_containing_elapsed() {
        let block = Block::Interval {
            repeat: 1,
            on_power: 1.0,
            on_duration_ms: 30_000,
            off_power: 0.5,
            off_duration_ms: 30_000,
            on_cadence: None,
            off_cadence: None,
        };
        let plan = WorkoutPlan::new(&[block], 200);

        assert_eq!(plan.segment_at(Duration::ZERO).map(|(i, _)| i), Some(0));
        assert_eq!(
            plan.segment_at(Duration::from_millis(29_999))
                .map(|(i, _)| i),
            Some(0)
        );
        assert_eq!(plan.segment_at(secs(30)).map(|(i, _)| i), Some(1));
        assert_eq!(plan.segment_at(plan.total()), None);
    }

    #[test]
    fn empty_plan_has_no_segment_and_zero_total() {
        let plan = WorkoutPlan::new(&[], 200);

        assert_eq!(plan.segment_at(Duration::ZERO), None);
        assert_eq!(plan.total(), Duration::ZERO);
    }

    #[test]
    fn zero_repeats_and_zero_length_blocks_give_no_segments() {
        let blocks = [
            Block::Interval {
                repeat: 0,
                on_power: 1.0,
                on_duration_ms: 30_000,
                off_power: 0.5,
                off_duration_ms: 30_000,
                on_cadence: None,
                off_cadence: None,
            },
            Block::SteadyState {
                duration_ms: 0,
                power: 0.5,
                cadence: None,
            },
            Block::Ramp {
                duration_ms: 0,
                power_low: 0.25,
                power_high: 0.75,
                cadence: None,
            },
            Block::FreeRide {
                duration_ms: 0,
                cadence: None,
            },
        ];

        let plan = WorkoutPlan::new(&blocks, 200);

        assert!(plan.segments().is_empty());
    }

    #[test]
    fn flat_ramp_has_one_step() {
        let block = Block::Ramp {
            duration_ms: 60_000,
            power_low: 0.5,
            power_high: 0.5,
            cadence: None,
        };

        let plan = WorkoutPlan::new(&[block], 200);

        assert_eq!(spans(&plan), vec![(0, 60, Target::Power(100))]);
    }

    #[test]
    fn hostile_values_do_not_panic() {
        let blocks = [
            Block::SteadyState {
                duration_ms: u64::MAX,
                power: f64::NAN,
                cadence: None,
            },
            Block::Ramp {
                duration_ms: u64::MAX,
                power_low: -1.0,
                power_high: 1e300,
                cadence: None,
            },
            Block::Interval {
                repeat: u8::MAX,
                on_power: f64::INFINITY,
                on_duration_ms: u64::MAX,
                off_power: f64::NEG_INFINITY,
                off_duration_ms: u64::MAX,
                on_cadence: None,
                off_cadence: None,
            },
            Block::FreeRide {
                duration_ms: u64::MAX,
                cadence: None,
            },
        ];

        let plan = WorkoutPlan::new(&blocks, u16::MAX);

        assert_eq!(plan.segments()[0].target, Target::Power(0));
        assert!(plan.segment_at(Duration::MAX).is_none());
    }

    #[test]
    fn watts_saturate() {
        assert_eq!(watts(200, f64::NAN), 0);
        assert_eq!(watts(200, -0.5), 0);
        assert_eq!(watts(200, 1e9), u16::MAX);
        assert_eq!(watts(250, 0.605), 151);
    }

    proptest! {
        #[test]
        fn segments_are_contiguous_and_non_empty(
            blocks in prop::collection::vec(any_block(), 0..12),
            ftp in any::<u16>(),
        ) {
            let plan = WorkoutPlan::new(&blocks, ftp);
            let segments = plan.segments();

            if let Some(first) = segments.first() {
                prop_assert_eq!(first.start, Duration::ZERO);
            }
            for segment in segments {
                prop_assert!(segment.start < segment.end);
            }
            for pair in segments.windows(2) {
                prop_assert_eq!(pair[0].end, pair[1].start);
            }
        }

        #[test]
        fn total_is_the_sum_of_the_block_durations(
            blocks in prop::collection::vec(realistic_block(), 0..12),
            ftp in 50..=500u16,
        ) {
            let plan = WorkoutPlan::new(&blocks, ftp);

            let expected: u64 = blocks.iter().map(Block::duration_ms).sum();
            prop_assert_eq!(plan.total(), Duration::from_millis(expected));
        }

        #[test]
        fn ramp_steps_move_toward_the_end_value(
            duration_ms in 1_000..=3_600_000u64,
            power_low in 0.0..2.0f64,
            power_high in 0.0..2.0f64,
            ftp in 50..=500u16,
        ) {
            let block = Block::Ramp { duration_ms, power_low, power_high, cadence: None };
            let (low, high) = (watts(ftp, power_low), watts(ftp, power_high));

            let plan = WorkoutPlan::new(&[block], ftp);
            let steps = powers(&plan);

            prop_assert_eq!(steps.first(), Some(&low));
            for pair in steps.windows(2) {
                prop_assert_eq!(pair[0].abs_diff(pair[1]), POWER_STEP_WIDTH);
                prop_assert_eq!(pair[1] > pair[0], high > low);
            }
            let last = *steps.last().unwrap();
            prop_assert!(last.abs_diff(high) < POWER_STEP_WIDTH);
            prop_assert!(last.abs_diff(low) <= high.abs_diff(low));
            prop_assert_eq!(plan.total(), Duration::from_millis(duration_ms));
        }

        #[test]
        fn segment_at_agrees_with_a_linear_scan(
            blocks in prop::collection::vec(realistic_block(), 0..8),
            ftp in 50..=500u16,
            fraction in 0.0..1.1f64,
        ) {
            let plan = WorkoutPlan::new(&blocks, ftp);
            // A random time, plus every boundary and just before it, where off-by-ones hide.
            let mut times = vec![plan.total().mul_f64(fraction)];
            for segment in plan.segments() {
                for boundary in [segment.start, segment.end] {
                    times.push(boundary);
                    times.push(boundary.saturating_sub(Duration::from_millis(1)));
                }
            }

            for elapsed in times {
                let expected = plan
                    .segments()
                    .iter()
                    .position(|s| s.start <= elapsed && elapsed < s.end);
                prop_assert_eq!(plan.segment_at(elapsed).map(|(i, _)| i), expected);
            }
        }
    }

    fn assert_ramp_timing(plan: &WorkoutPlan, duration_ms: u64) {
        let segments = plan.segments();
        let n = segments.len() as u64;
        for (k, segment) in segments.iter().enumerate() {
            assert_eq!(
                segment.start,
                Duration::from_millis(duration_ms * k as u64 / n)
            );
        }
        assert_eq!(plan.total(), Duration::from_millis(duration_ms));
    }

    fn spans(plan: &WorkoutPlan) -> Vec<(u64, u64, Target)> {
        plan.segments()
            .iter()
            .map(|s| (s.start.as_secs(), s.end.as_secs(), s.target))
            .collect()
    }

    fn powers(plan: &WorkoutPlan) -> Vec<u16> {
        plan.segments()
            .iter()
            .filter_map(|s| match s.target {
                Target::Power(w) => Some(w),
                Target::Resistance(_) | Target::Free => None,
            })
            .collect()
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    /** Any block, including hostile durations and powers (NaN, negative, huge). */
    fn any_block() -> impl Strategy<Value = Block> {
        let duration = prop_oneof![0..=3_600_000u64, any::<u64>()];
        let power = prop_oneof![0.0..2.0f64, any::<f64>()];
        block(duration, power)
    }

    /** Blocks up to an hour each, at up to 200 % FTP, so sums don't saturate. */
    fn realistic_block() -> impl Strategy<Value = Block> {
        block(0..=3_600_000u64, 0.0..2.0f64)
    }

    fn block(
        duration: impl Strategy<Value = u64> + Clone,
        power: impl Strategy<Value = f64> + Clone,
    ) -> impl Strategy<Value = Block> {
        prop_oneof![
            (duration.clone(), power.clone()).prop_map(|(duration_ms, power)| Block::SteadyState {
                duration_ms,
                power,
                cadence: None
            }),
            (duration.clone(), power.clone(), power.clone()).prop_map(
                |(duration_ms, power_low, power_high)| Block::Ramp {
                    duration_ms,
                    power_low,
                    power_high,
                    cadence: None,
                }
            ),
            (
                0..=20u8,
                power.clone(),
                duration.clone(),
                power,
                duration.clone()
            )
                .prop_map(
                    |(repeat, on_power, on_duration_ms, off_power, off_duration_ms)| {
                        Block::Interval {
                            repeat,
                            on_power,
                            on_duration_ms,
                            off_power,
                            off_duration_ms,
                            on_cadence: None,
                            off_cadence: None,
                        }
                    }
                ),
            duration.prop_map(|duration_ms| Block::FreeRide {
                duration_ms,
                cadence: None
            }),
        ]
    }
}
