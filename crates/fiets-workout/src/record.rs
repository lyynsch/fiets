//! What a workout recording holds, and how it is built from the recorder's events. The same
//! `RecordBuilder` builds the record during the ride and, from the journal, on recovery.

use crate::intensity::Intensity;
use crate::runner::{Phase, StepAction, StepRef, WorkoutEvent};
use crate::target::Target;
use crate::workout_parser::Workout;

const LOGGER_TARGET: &str = "Record";

/**
 * One measurement during a workout. A value the device didn't send is None and adds no point
 * to its series, so a gap stays a gap instead of becoming 0.
 */
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Measurement {
    Trainer(TrainerMeasurement),
    /** bpm, None while the strap has no skin contact */
    HeartRate(Option<u16>),
}

/**
 * One Indoor Bike Data record, with what the trainer sent of it.
 */
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TrainerMeasurement {
    pub power_w: Option<i16>,
    pub cadence_rpm: Option<f32>,
    pub speed_kmh: Option<f32>,
    /** The trainer's total distance as reported, m */
    pub distance_m: Option<u32>,
}

/**
 * What a recording starts with: the workout as it was ridden, the FTP and when.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct RecordingStart {
    pub workout: Workout,
    /** W */
    pub ftp_w: u16,
    /** Unix ms */
    pub started_at: i64,
}

/**
 * Everything the recorder collects. `Started` comes first, so the events alone rebuild the
 * recording.
 */
#[derive(Debug, Clone, PartialEq)]
pub enum RecordingEvent {
    Started(RecordingStart),
    Measurement(Measurement),
    Workout(WorkoutEvent),
}

/**
 * A recording event in its place: `seq` counts from 0 within a recording, `t_ms` is ms since
 * the start, on one monotonic clock, pauses included.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct StampedEvent {
    pub seq: u64,
    pub t_ms: u64,
    pub event: RecordingEvent,
}

/**
 * The recording so far. All times are ms since the start, pauses included; `workout_ms` turns
 * them into workout time. The last pause may still be open.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub workout: Workout,
    /** W */
    pub ftp_w: u16,
    /** Unix ms */
    pub started_at: i64,
    /** In order, not overlapping */
    pub pauses: Vec<Pause>,
    /** Each change, the one the workout started with at 0 */
    pub intensities: Vec<IntensityChange>,
    /** In order */
    pub skips: Vec<Skip>,
    /** What the rider did to single steps, in order; a skip is in `skips` too */
    pub step_changes: Vec<StepChange>,
    pub series: Series,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pause {
    pub start_ms: u64,
    /** None while still paused */
    pub end_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntensityChange {
    pub at_ms: u64,
    pub intensity: Intensity,
}

/**
 * The rider skipped the rest of a step. `workout_ms` doesn't count what was skipped: it is the
 * time ridden.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Skip {
    pub at_ms: u64,
    /**
     * Where in the workout it went on: ms from its start, with what the rider had added until
     * then, a step's start
     */
    pub to_ms: u64,
}

/** What the rider did to the step they were riding */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepChange {
    pub at_ms: u64,
    pub step: StepRef,
    pub action: StepAction,
}

/**
 * The recorded values, each series with its own times.
 */
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Series {
    pub power_w: TimeSeries<i16>,
    pub cadence_rpm: TimeSeries<f32>,
    pub speed_kmh: TimeSeries<f32>,
    /** The trainer's total distance as reported, m */
    pub distance_m: TimeSeries<u32>,
    /** None: no skin contact */
    pub heart_rate_bpm: TimeSeries<Option<u16>>,
    /**
     * W, a point each time the runner set a target, after the intensity and the step's offset. What the workout
     * asked for, not a confirmation from the trainer. None while the target is free.
     */
    pub target_power_w: TimeSeries<Option<u16>>,
}

/**
 * Points as one array of times and one of values, always the same length.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct TimeSeries<T> {
    t_ms: Vec<u64>,
    values: Vec<T>,
}

/**
 * A finished recording: how and when it ended.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct WorkoutRecord {
    /** Every pause closed */
    pub recording: Recording,
    pub end: RecordEnd,
    /** Unix ms: `started_at` plus `elapsed_ms`, so it doesn't follow a wall clock that jumps */
    pub ended_at: i64,
    /** From the start to the end, pauses included */
    pub elapsed_ms: u64,
    pub paused_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordEnd {
    /** Ridden to the end, whatever was skipped on the way */
    Finished,
    /** Stopped early, or the runner went away */
    Stopped,
    /** Rebuilt from the journal after the app ended during the workout */
    Recovered,
}

/**
 * Applies recording events to a `Recording`, then turns it into a `WorkoutRecord`.
 */
#[derive(Debug, Clone)]
pub struct RecordBuilder {
    recording: Recording,
    last_t_ms: u64,
}

impl Recording {
    /**
     * Workout time at `t_ms`: `t_ms` minus the pauses before it. A point during a pause gets
     * the workout time the pause started at.
     */
    pub fn workout_ms(&self, t_ms: u64) -> u64 {
        t_ms.saturating_sub(self.paused_ms_until(t_ms))
    }

    /**
     * When `workout_ms` of the workout had been ridden, the start of a pause that began then:
     * the inverse of `workout_ms`.
     */
    pub fn t_ms_at(&self, workout_ms: u64) -> u64 {
        let mut t_ms = workout_ms;
        for pause in &self.pauses {
            if t_ms <= pause.start_ms {
                break;
            }
            let end_ms = pause.end_ms.unwrap_or(pause.start_ms);
            t_ms = t_ms.saturating_add(end_ms.saturating_sub(pause.start_ms));
        }
        t_ms
    }

    /**
     * How long the workout was paused before `t_ms`, an open pause counting until then.
     */
    pub fn paused_ms_until(&self, t_ms: u64) -> u64 {
        self.pauses
            .iter()
            .map(|pause| {
                let end = pause.end_ms.unwrap_or(u64::MAX).min(t_ms);
                end.saturating_sub(pause.start_ms)
            })
            .fold(0, u64::saturating_add)
    }

    fn open_pause(&mut self) -> Option<&mut Pause> {
        self.pauses
            .last_mut()
            .filter(|pause| pause.end_ms.is_none())
    }
}

impl<T> TimeSeries<T> {
    /**
     * A series from stored arrays, None unless they have the same length.
     */
    pub fn from_parts(t_ms: Vec<u64>, values: Vec<T>) -> Option<TimeSeries<T>> {
        (t_ms.len() == values.len()).then_some(TimeSeries { t_ms, values })
    }

    pub fn push(&mut self, t_ms: u64, value: T) {
        self.t_ms.push(t_ms);
        self.values.push(value);
    }

    pub fn t_ms(&self) -> &[u64] {
        &self.t_ms
    }

    pub fn values(&self) -> &[T] {
        &self.values
    }

    pub fn len(&self) -> usize {
        self.t_ms.len()
    }

    pub fn is_empty(&self) -> bool {
        self.t_ms.is_empty()
    }

    pub fn points(&self) -> impl Iterator<Item = (u64, &T)> {
        self.t_ms.iter().copied().zip(&self.values)
    }
}

impl<T> Default for TimeSeries<T> {
    fn default() -> TimeSeries<T> {
        TimeSeries {
            t_ms: vec![],
            values: vec![],
        }
    }
}

impl WorkoutRecord {
    /** Workout time: elapsed minus paused */
    pub fn workout_ms(&self) -> u64 {
        self.elapsed_ms.saturating_sub(self.paused_ms)
    }
}

impl From<Phase> for RecordEnd {
    /** How a runner's end phase ends the record. An active phase can't be an end. */
    fn from(phase: Phase) -> RecordEnd {
        match phase {
            Phase::Finished => RecordEnd::Finished,
            Phase::Stopped | Phase::Running | Phase::Paused => RecordEnd::Stopped,
        }
    }
}

impl RecordBuilder {
    /**
     * An empty recording of `start`, at the default intensity.
     */
    pub fn new(start: RecordingStart) -> RecordBuilder {
        RecordBuilder {
            recording: Recording {
                workout: start.workout,
                ftp_w: start.ftp_w,
                started_at: start.started_at,
                pauses: vec![],
                intensities: vec![IntensityChange {
                    at_ms: 0,
                    intensity: Intensity::default(),
                }],
                skips: vec![],
                step_changes: vec![],
                series: Series::default(),
            },
            last_t_ms: 0,
        }
    }

    /**
     * Rebuilds a recording from its events in `seq` order, as the journal keeps them. None if
     * they don't start with `Started`.
     */
    pub fn from_events<'a>(
        events: impl IntoIterator<Item = &'a StampedEvent>,
    ) -> Option<RecordBuilder> {
        let mut events = events.into_iter();
        let RecordingEvent::Started(start) = &events.next()?.event else {
            return None;
        };
        let mut builder = RecordBuilder::new(start.clone());
        for event in events {
            builder.apply(event.t_ms, &event.event);
        }
        Some(builder)
    }

    pub fn recording(&self) -> &Recording {
        &self.recording
    }

    /** The time of the latest event applied */
    pub fn last_t_ms(&self) -> u64 {
        self.last_t_ms
    }

    pub fn apply(&mut self, t_ms: u64, event: &RecordingEvent) {
        self.last_t_ms = self.last_t_ms.max(t_ms);
        match event {
            RecordingEvent::Started(_) => {
                log::warn!(target: LOGGER_TARGET, "A second start at {t_ms} ms is ignored");
            }
            RecordingEvent::Measurement(measurement) => self.add_measurement(t_ms, measurement),
            RecordingEvent::Workout(event) => self.add_workout_event(t_ms, *event),
        }
    }

    /**
     * The finished record. An open pause ends at `elapsed_ms`, which is never before the last
     * event.
     */
    pub fn finish(mut self, end: RecordEnd, elapsed_ms: u64) -> WorkoutRecord {
        let elapsed_ms = elapsed_ms.max(self.last_t_ms);
        self.close_pause(elapsed_ms);
        let paused_ms = self.recording.paused_ms_until(elapsed_ms);
        let elapsed = i64::try_from(elapsed_ms).unwrap_or(i64::MAX);
        WorkoutRecord {
            ended_at: self.recording.started_at.saturating_add(elapsed),
            recording: self.recording,
            end,
            elapsed_ms,
            paused_ms,
        }
    }

    fn add_measurement(&mut self, t_ms: u64, measurement: &Measurement) {
        let series = &mut self.recording.series;
        match *measurement {
            Measurement::Trainer(trainer) => {
                if let Some(power) = trainer.power_w {
                    series.power_w.push(t_ms, power);
                }
                if let Some(cadence) = trainer.cadence_rpm {
                    series.cadence_rpm.push(t_ms, cadence);
                }
                if let Some(speed) = trainer.speed_kmh {
                    series.speed_kmh.push(t_ms, speed);
                }
                if let Some(distance) = trainer.distance_m {
                    series.distance_m.push(t_ms, distance);
                }
            }
            Measurement::HeartRate(bpm) => series.heart_rate_bpm.push(t_ms, bpm),
        }
    }

    fn add_workout_event(&mut self, t_ms: u64, event: WorkoutEvent) {
        match event {
            WorkoutEvent::Paused => {
                if self.recording.open_pause().is_none() {
                    self.recording.pauses.push(Pause {
                        start_ms: t_ms,
                        end_ms: None,
                    });
                }
            }
            WorkoutEvent::Resumed | WorkoutEvent::Ended(_) => self.close_pause(t_ms),
            WorkoutEvent::IntensityChanged(intensity) => {
                self.recording.intensities.push(IntensityChange {
                    at_ms: t_ms,
                    intensity,
                });
            }
            WorkoutEvent::Skipped { to_ms } => {
                self.recording.skips.push(Skip { at_ms: t_ms, to_ms });
            }
            WorkoutEvent::StepChanged { step, action } => {
                self.recording.step_changes.push(StepChange {
                    at_ms: t_ms,
                    step,
                    action,
                });
            }
            WorkoutEvent::TargetChanged(target) => {
                let watts = match target {
                    Target::Power(watts) => Some(watts),
                    Target::Resistance(_) | Target::Free => None,
                };
                self.recording.series.target_power_w.push(t_ms, watts);
            }
        }
    }

    fn close_pause(&mut self, t_ms: u64) {
        if let Some(pause) = self.recording.open_pause() {
            pause.end_ms = Some(t_ms.max(pause.start_ms));
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::workout_parser::Block;

    #[test]
    fn a_new_recording_is_empty_at_the_default_intensity() {
        let builder = RecordBuilder::new(start());

        let recording = builder.recording();
        assert_eq!(recording.workout, start().workout);
        assert_eq!(recording.ftp_w, 250);
        assert!(recording.pauses.is_empty());
        assert_eq!(
            recording.intensities,
            [IntensityChange {
                at_ms: 0,
                intensity: Intensity::Percent(100)
            }]
        );
        assert_eq!(recording.series, Series::default());
    }

    #[test]
    fn each_value_goes_to_its_own_series_and_a_missing_one_adds_no_point() {
        let mut builder = RecordBuilder::new(start());

        builder.apply(1_000, &trainer(Some(200), Some(90.0), Some(30.5), Some(10)));
        builder.apply(2_000, &trainer(None, Some(91.0), None, Some(18)));
        builder.apply(2_500, &heart_rate(Some(142)));
        builder.apply(3_500, &heart_rate(None));

        let series = &builder.recording().series;
        assert_eq!(points(&series.power_w), [(1_000, 200)]);
        assert_eq!(points(&series.cadence_rpm), [(1_000, 90.0), (2_000, 91.0)]);
        assert_eq!(points(&series.speed_kmh), [(1_000, 30.5)]);
        assert_eq!(points(&series.distance_m), [(1_000, 10), (2_000, 18)]);
        assert_eq!(
            points(&series.heart_rate_bpm),
            [(2_500, Some(142)), (3_500, None)]
        );
    }

    #[test]
    fn targets_are_points_and_a_free_target_is_none() {
        let mut builder = RecordBuilder::new(start());

        builder.apply(0, &workout(WorkoutEvent::TargetChanged(Target::Power(200))));
        builder.apply(30_000, &workout(WorkoutEvent::TargetChanged(Target::Free)));

        assert_eq!(
            points(&builder.recording().series.target_power_w),
            [(0, Some(200)), (30_000, None)]
        );
    }

    #[test]
    fn pauses_open_and_close_once() {
        let mut builder = RecordBuilder::new(start());

        builder.apply(10_000, &workout(WorkoutEvent::Paused));
        builder.apply(12_000, &workout(WorkoutEvent::Paused));
        builder.apply(20_000, &workout(WorkoutEvent::Resumed));
        builder.apply(25_000, &workout(WorkoutEvent::Resumed));
        builder.apply(40_000, &workout(WorkoutEvent::Paused));

        assert_eq!(
            builder.recording().pauses,
            [pause(10_000, Some(20_000)), pause(40_000, None)]
        );
    }

    #[test]
    fn a_skip_is_kept_and_not_counted_as_ridden() {
        let mut builder = RecordBuilder::new(start());

        builder.apply(5_000, &workout(WorkoutEvent::Skipped { to_ms: 60_000 }));
        let record = builder.finish(RecordEnd::Finished, 8_000);

        assert_eq!(
            record.recording.skips,
            [Skip {
                at_ms: 5_000,
                to_ms: 60_000
            }]
        );
        assert_eq!(record.workout_ms(), 8_000);
    }

    #[test]
    fn what_the_rider_did_to_a_step_is_kept_with_its_time() {
        let mut builder = RecordBuilder::new(start());
        let step = StepRef {
            planned: 1,
            start_ms: 3_000,
        };
        let action = StepAction::Extended { by_ms: 30_000 };

        builder.apply(5_000, &workout(WorkoutEvent::StepChanged { step, action }));

        assert_eq!(
            builder.recording().step_changes,
            [StepChange {
                at_ms: 5_000,
                step,
                action
            }]
        );
    }

    #[test]
    fn intensity_changes_are_kept_in_order() {
        let mut builder = RecordBuilder::new(start());

        builder.apply(
            5_000,
            &workout(WorkoutEvent::IntensityChanged(Intensity::Offset(-10))),
        );

        assert_eq!(
            builder.recording().intensities[1..],
            [IntensityChange {
                at_ms: 5_000,
                intensity: Intensity::Offset(-10)
            }]
        );
    }

    #[test]
    fn finishing_closes_an_open_pause_and_sums_the_pauses() {
        let mut builder = RecordBuilder::new(start());
        builder.apply(10_000, &workout(WorkoutEvent::Paused));
        builder.apply(20_000, &workout(WorkoutEvent::Resumed));
        builder.apply(50_000, &workout(WorkoutEvent::Paused));

        let record = builder.finish(RecordEnd::Stopped, 60_000);

        assert_eq!(record.recording.pauses[1], pause(50_000, Some(60_000)));
        assert_eq!(record.elapsed_ms, 60_000);
        assert_eq!(record.paused_ms, 20_000);
        assert_eq!(record.workout_ms(), 40_000);
        assert_eq!(record.ended_at, START_AT + 60_000);
        assert_eq!(record.end, RecordEnd::Stopped);
    }

    #[test]
    fn the_end_closes_a_pause_and_elapsed_is_never_before_the_last_event() {
        let mut builder = RecordBuilder::new(start());
        builder.apply(10_000, &workout(WorkoutEvent::Paused));
        builder.apply(15_000, &workout(WorkoutEvent::Ended(Phase::Stopped)));

        let record = builder.finish(RecordEnd::Stopped, 12_000);

        assert_eq!(record.elapsed_ms, 15_000);
        assert_eq!(record.recording.pauses, [pause(10_000, Some(15_000))]);
    }

    #[test]
    fn a_recording_without_any_event_still_finishes() {
        let record = RecordBuilder::new(start()).finish(RecordEnd::Stopped, 0);

        assert_eq!(record.elapsed_ms, 0);
        assert_eq!(record.paused_ms, 0);
        assert_eq!(record.ended_at, START_AT);
        assert_eq!(record.recording.series, Series::default());
    }

    #[test]
    fn workout_time_leaves_the_pauses_out() {
        let recording = recording_with(&[pause(10_000, Some(20_000)), pause(30_000, None)]);

        assert_eq!(recording.workout_ms(5_000), 5_000, "before the pauses");
        assert_eq!(recording.workout_ms(10_000), 10_000, "a pause's start");
        assert_eq!(recording.workout_ms(15_000), 10_000, "during a pause");
        assert_eq!(recording.workout_ms(20_000), 10_000, "a pause's end");
        assert_eq!(recording.workout_ms(25_000), 15_000, "between pauses");
        assert_eq!(
            recording.workout_ms(45_000),
            20_000,
            "during the open pause"
        );
    }

    #[test]
    fn rebuilding_from_the_events_needs_the_start_first() {
        let events = [stamped(0, 0, workout(WorkoutEvent::Paused))];

        assert!(RecordBuilder::from_events(&events).is_none());
        assert!(RecordBuilder::from_events(&[]).is_none());
    }

    #[test]
    fn a_runner_end_phase_is_how_the_record_ends() {
        assert_eq!(RecordEnd::from(Phase::Finished), RecordEnd::Finished);
        assert_eq!(RecordEnd::from(Phase::Stopped), RecordEnd::Stopped);
    }

    #[test]
    fn a_time_series_from_parts_needs_matching_lengths() {
        assert!(TimeSeries::from_parts(vec![1, 2], vec![10, 20]).is_some());
        assert!(TimeSeries::<u8>::from_parts(vec![1, 2], vec![10]).is_none());
    }

    proptest! {
        #[test]
        fn pauses_are_in_order_and_paused_time_fits_in_elapsed(
            events in events(),
            extra_ms in 0..100_000u64,
        ) {
            let builder = RecordBuilder::from_events(&events).unwrap();
            let elapsed_ms = builder.last_t_ms() + extra_ms;

            let record = builder.finish(RecordEnd::Stopped, elapsed_ms);

            prop_assert!(record.paused_ms <= record.elapsed_ms);
            let mut previous_end = 0;
            for pause in &record.recording.pauses {
                let end = pause.end_ms.unwrap();
                prop_assert!(pause.start_ms >= previous_end);
                prop_assert!(end >= pause.start_ms);
                prop_assert!(end <= record.elapsed_ms);
                previous_end = end;
            }
        }

        #[test]
        fn building_in_parts_equals_building_in_one_go(
            events in events(),
            split in any::<prop::sample::Index>(),
        ) {
            let whole = RecordBuilder::from_events(&events).unwrap();
            let at = split.index(events.len());
            let mut parts = RecordBuilder::from_events(&events[..at.max(1)]).unwrap();
            for event in &events[at.max(1)..] {
                parts.apply(event.t_ms, &event.event);
            }

            prop_assert_eq!(parts.recording(), whole.recording());
            prop_assert_eq!(
                parts.finish(RecordEnd::Recovered, 0),
                whole.finish(RecordEnd::Recovered, 0)
            );
        }

        #[test]
        fn workout_time_never_runs_backwards_or_ahead(
            events in events(),
            times in prop::collection::vec(0..200_000u64, 1..20),
        ) {
            let builder = RecordBuilder::from_events(&events).unwrap();
            let recording = builder.recording();
            let mut times = times;
            times.sort_unstable();

            let mut previous = 0;
            for t_ms in times {
                let workout_ms = recording.workout_ms(t_ms);
                prop_assert!(workout_ms <= t_ms);
                prop_assert!(workout_ms >= previous);
                previous = workout_ms;
            }
        }
    }

    const START_AT: i64 = 1_761_475_200_000;

    /// A recording's events as the recorder stamps them: `Started` first, then any events at
    /// times that never go back.
    fn events() -> impl Strategy<Value = Vec<StampedEvent>> {
        let event = prop_oneof![
            Just(WorkoutEvent::Paused),
            Just(WorkoutEvent::Resumed),
            (0..300u16).prop_map(|watts| WorkoutEvent::TargetChanged(Target::Power(watts))),
            Just(WorkoutEvent::TargetChanged(Target::Free)),
            (0..600_000u64).prop_map(|to_ms| WorkoutEvent::Skipped { to_ms }),
            (50..150u16).prop_map(|p| WorkoutEvent::IntensityChanged(Intensity::Percent(p))),
        ]
        .prop_map(workout)
        .boxed();
        let measurement = (
            any::<Option<i16>>(),
            any::<Option<u32>>(),
            any::<Option<u16>>(),
        )
            .prop_map(|(power, distance, bpm)| {
                if power.is_some() {
                    trainer(power, None, None, distance)
                } else {
                    heart_rate(bpm)
                }
            })
            .boxed();
        prop::collection::vec((0..5_000u64, prop_oneof![event, measurement]), 0..40).prop_map(
            |steps| {
                let mut t_ms = 0;
                let mut events = vec![stamped(0, 0, RecordingEvent::Started(start()))];
                for (seq, (gap, event)) in (1..).zip(steps) {
                    t_ms += gap;
                    events.push(stamped(seq, t_ms, event));
                }
                events
            },
        )
    }

    fn start() -> RecordingStart {
        RecordingStart {
            workout: Workout {
                name: "Sweet spot".into(),
                blocks: vec![Block::SteadyState {
                    duration_ms: 600_000,
                    power: 0.9,
                    cadence: None,
                }],
                cues: vec![],
            },
            ftp_w: 250,
            started_at: START_AT,
        }
    }

    fn recording_with(pauses: &[Pause]) -> Recording {
        let mut builder = RecordBuilder::new(start());
        builder.recording.pauses = pauses.to_vec();
        builder.recording
    }

    fn trainer(
        power_w: Option<i16>,
        cadence_rpm: Option<f32>,
        speed_kmh: Option<f32>,
        distance_m: Option<u32>,
    ) -> RecordingEvent {
        RecordingEvent::Measurement(Measurement::Trainer(TrainerMeasurement {
            power_w,
            cadence_rpm,
            speed_kmh,
            distance_m,
        }))
    }

    fn heart_rate(bpm: Option<u16>) -> RecordingEvent {
        RecordingEvent::Measurement(Measurement::HeartRate(bpm))
    }

    fn workout(event: WorkoutEvent) -> RecordingEvent {
        RecordingEvent::Workout(event)
    }

    fn stamped(seq: u64, t_ms: u64, event: RecordingEvent) -> StampedEvent {
        StampedEvent { seq, t_ms, event }
    }

    fn pause(start_ms: u64, end_ms: Option<u64>) -> Pause {
        Pause { start_ms, end_ms }
    }

    fn points<T: Copy>(series: &TimeSeries<T>) -> Vec<(u64, T)> {
        series
            .points()
            .map(|(t_ms, value)| (t_ms, *value))
            .collect()
    }
}
