use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{sleep_until, timeout, Instant};

use crate::intensity::Intensity;
use crate::target::{Target, TargetSink};
use crate::validation::MAX_RESISTANCE;

use super::plan::WorkoutPlan;

const LOGGER_TARGET: &str = "WorkoutRunner";

/**
 * What the trainer does while the workout is paused: leave ERG, like
 * FreeRide. Resume sets the segment's target again.
 */
pub const PAUSE_TARGET: Target = Target::Free;
/**
 * How often the status refreshes `elapsed`. Targets change exactly at segment boundaries.
 */
pub const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);
/**
 * How long `WorkoutHandle::stop` waits for the runner before aborting it.
 */
pub const STOP_TIMEOUT: Duration = Duration::from_secs(1);
/**
 * How long after a step follows another a skip is ignored. The status names the new step at
 * once, so the second tap of a double tap, or a tap meant for a step that just ran out, may
 * already name the new one, and a skip can't be taken back.
 */
pub const SKIP_GUARD: Duration = Duration::from_secs(1);
const COMMAND_BUFFER: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Running,
    Paused,
    /** All segments are done. */
    Finished,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Pause,
    Resume,
    Stop,
    /** Adjusts each power target from now on, the current one included. */
    SetIntensity(Intensity),
    /**
     * Goes on with the step after the one that starts at `from`, workout time. Ignored when
     * another step is being ridden (it ended meanwhile), within `SKIP_GUARD` of the step
     * following another, skipped or ridden to its end, and for the last step: a slip must not
     * end the workout. A cue from before the new step isn't shown any more. While paused, the
     * workout stays paused.
     */
    SkipStep {
        from: Duration,
    },
    /**
     * Added to the target of the step that starts at `step`, after the intensity. Gone with
     * the next step. Leaves a target that has power at least 1 W, and a resistance within 0 to
     * 100 %. Ignored when another step is being ridden.
     */
    SetStepOffset {
        step: Duration,
        offset: StepOffset,
    },
    /**
     * Turns ERG off for the step that starts at `step`: the trainer holds `resistance` (% of
     * its range) instead of the step's power. None turns it on again, with the power's offset
     * as it was. On again by itself with the next step. Ignored when another step is being
     * ridden, and for a step without a power target.
     */
    SetErgOff {
        step: Duration,
        resistance: Option<u8>,
    },
}

/**
 * A step's offset. It says what it is for, so one tapped just before ERG went off or on doesn't
 * change the other: a step keeps one of each.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOffset {
    /** W */
    Power(i16),
    /** Percentage points */
    Resistance(i16),
}

/**
 * What happened in the workout, for the recorder. The runner sends each one exactly once, in
 * order: a target when it changes (from the first one on), a pause or resume when the clock
 * really pauses or resumes, an intensity when it changes, a skip, and the end.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkoutEvent {
    Paused,
    Resumed,
    IntensityChanged(Intensity),
    /** The rest of a step was skipped: the workout goes on at `to_ms`, a step's start */
    Skipped {
        to_ms: u64,
    },
    /** As set on the sink: adjusted by the intensity and the step's offset, `Target::Free` while paused and at the end */
    TargetChanged(Target),
    /** Finished or Stopped. A runner that is aborted sends no end; its channel closes instead. */
    Ended(Phase),
}

/**
 * Where the runner sends its `WorkoutEvent`s. Unbounded, so the runner never waits and no
 * event is dropped; a workout sends a few per minute.
 */
pub type WorkoutEvents = mpsc::UnboundedSender<WorkoutEvent>;

#[derive(Debug, Clone, PartialEq)]
pub struct WorkoutStatus {
    pub phase: Phase,
    /** Where in the workout: the time ridden plus what was skipped. Frozen while paused */
    pub elapsed: Duration,
    pub total: Duration,
    /** Index into `WorkoutPlan::segments`, None once the workout has ended */
    pub segment: Option<usize>,
    /** As set on the sink, adjusted by `intensity` and `step_offset` */
    pub target: Option<Target>,
    /** rpm, the segment's cadence target; None while paused, once ended, or for none */
    pub cadence: Option<u16>,
    /** The cue shown now; None while paused, once ended, or for none */
    pub cue: Option<String>,
    /** W, the FTP the plan was made for */
    pub ftp: u16,
    pub intensity: Intensity,
    /**
     * Added to the current step's target, W or percentage points of resistance; 0 again from
     * the next step on
     */
    pub step_offset: i16,
    /** Some while the rider has ERG off in a step with a power target */
    pub erg_off: Option<ErgOff>,
}

/** A step ridden with ERG off, though it has a power target */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErgOff {
    /** %, held instead of the power, before the step's offset */
    pub resistance: u8,
    /** W, what ERG would hold now, for the rider to aim at */
    pub planned_power: u16,
}

/** What the rider changed for one step only. Another step starts without any. */
#[derive(Debug, Default, Clone, Copy)]
struct StepChanges {
    /** The step's start */
    step: Duration,
    /** W */
    power_offset: i16,
    /** Percentage points */
    resistance_offset: i16,
    /** %, held instead of a power target */
    erg_off: Option<u8>,
}

/**
 * A started workout. There is no idle state: creating a handle starts the runner task, which
 * sets each segment's target on the sink at the segment's start. Dropping the handle aborts it.
 */
#[derive(Debug)]
pub struct WorkoutHandle {
    commands: mpsc::Sender<Command>,
    status: watch::Receiver<WorkoutStatus>,
    sink: Arc<dyn TargetSink>,
    task: Option<JoinHandle<()>>,
}

/**
 * Where in the workout: runs with the time, jumps on a skip, frozen while paused. Uses tokio's `Instant`, so paused-time tests drive it.
 */
#[derive(Debug)]
struct Clock {
    // The position at the last resume or skip.
    banked: Duration,
    // None while paused.
    resumed_at: Option<Instant>,
}

impl Phase {
    pub fn is_active(self) -> bool {
        matches!(self, Phase::Running | Phase::Paused)
    }
}

impl WorkoutHandle {
    pub fn start(plan: WorkoutPlan, sink: Arc<dyn TargetSink>) -> WorkoutHandle {
        WorkoutHandle::spawn(plan, sink, None)
    }

    /**
     * Like `start`, and sends each `WorkoutEvent` to `events`. The caller creates the channel
     * before the runner starts, so it gets every event from the first target on.
     */
    pub fn start_observed(
        plan: WorkoutPlan,
        sink: Arc<dyn TargetSink>,
        events: WorkoutEvents,
    ) -> WorkoutHandle {
        WorkoutHandle::spawn(plan, sink, Some(events))
    }

    fn spawn(
        plan: WorkoutPlan,
        sink: Arc<dyn TargetSink>,
        events: Option<WorkoutEvents>,
    ) -> WorkoutHandle {
        let (commands, commands_rx) = mpsc::channel(COMMAND_BUFFER);
        let (status_tx, status) = watch::channel(WorkoutStatus {
            phase: Phase::Running,
            elapsed: Duration::ZERO,
            total: plan.total(),
            segment: None,
            target: None,
            cadence: None,
            cue: None,
            ftp: plan.ftp(),
            intensity: Intensity::default(),
            step_offset: 0,
            erg_off: None,
        });
        let task = tokio::spawn(run(plan, Arc::clone(&sink), commands_rx, status_tx, events));
        WorkoutHandle {
            commands,
            status,
            sink,
            task: Some(task),
        }
    }

    pub fn status(&self) -> watch::Receiver<WorkoutStatus> {
        self.status.clone()
    }

    /** W, the FTP the plan was made for. */
    pub fn ftp(&self) -> u16 {
        self.status.borrow().ftp
    }

    /** Running or Paused. */
    pub fn is_active(&self) -> bool {
        self.status.borrow().phase.is_active()
    }

    /** For commands: clone it under the state lock, send after releasing the lock. */
    pub fn commands(&self) -> mpsc::Sender<Command> {
        self.commands.clone()
    }

    /**
     * Sends Stop and waits up to `STOP_TIMEOUT` for the runner, then aborts it. Sets the free
     * target either way, so an aborted runner can't leave ERG on.
     */
    pub async fn stop(mut self) {
        if let Some(mut task) = self.task.take() {
            let stopped = timeout(STOP_TIMEOUT, async {
                // Fails only if the runner has ended already.
                let _ = self.commands.send(Command::Stop).await;
                let _ = (&mut task).await;
            })
            .await;
            if stopped.is_err() {
                log::warn!(target: LOGGER_TARGET, "The runner didn't stop in time, aborting it");
                task.abort();
            }
        }
        self.sink.set(Target::Free);
    }
}

impl Drop for WorkoutHandle {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

async fn run(
    plan: WorkoutPlan,
    sink: Arc<dyn TargetSink>,
    mut commands: mpsc::Receiver<Command>,
    status: watch::Sender<WorkoutStatus>,
    events: Option<WorkoutEvents>,
) {
    // The recorder may be gone; the workout goes on without it.
    let emit = |event| {
        if let Some(events) = &events {
            let _ = events.send(event);
        }
    };
    let total = plan.total();
    let ftp = plan.ftp();
    let mut intensity = Intensity::default();
    let mut clock = Clock::started();
    let mut changes = StepChanges::default();
    // When the step being ridden followed another, None for the first.
    let mut step_began: Option<Instant> = None;
    // Where the last skip went.
    let mut skipped_to = Duration::ZERO;
    let mut last_target = None;
    let end = loop {
        let elapsed = clock.elapsed();
        let (Some((index, segment)), Some(step)) =
            (plan.segment_at(elapsed), plan.step_at(elapsed))
        else {
            break Phase::Finished;
        };
        if step.start != changes.step {
            changes = StepChanges {
                step: step.start,
                ..StepChanges::default()
            };
            step_began = Some(Instant::now());
        }
        let (step_target, step_offset, erg_off) = changes.apply(intensity.adjust(segment.target));
        let (phase, target, cadence, cue) = if clock.is_paused() {
            (Phase::Paused, PAUSE_TARGET, None, None)
        } else {
            (
                Phase::Running,
                step_target,
                segment.cadence,
                // A cue can outlast its step, but not the skip of it.
                plan.cue_at(elapsed)
                    .filter(|cue| cue.start >= skipped_to)
                    .map(|cue| cue.message.clone()),
            )
        };
        // The writer only writes changes, and only changes are events.
        sink.set(target);
        if last_target != Some(target) {
            emit(WorkoutEvent::TargetChanged(target));
            last_target = Some(target);
        }
        status.send_replace(WorkoutStatus {
            phase,
            elapsed,
            total,
            segment: Some(index),
            target: Some(target),
            cadence,
            cue,
            ftp,
            intensity,
            step_offset,
            erg_off,
        });

        // A cue appears and goes on time, like a target, not at the next progress.
        let next_change = plan
            .next_cue_change(elapsed)
            .map_or(segment.end, |cue| cue.min(segment.end));
        let progress = Instant::now() + PROGRESS_INTERVAL;
        let wake = clock
            .deadline(next_change)
            .map_or(progress, |deadline| deadline.min(progress));
        tokio::select! {
            _ = sleep_until(wake), if !clock.is_paused() => {}
            command = commands.recv() => match command {
                Some(Command::Pause) if !clock.is_paused() => {
                    clock.pause();
                    emit(WorkoutEvent::Paused);
                }
                Some(Command::Resume) if clock.is_paused() => {
                    clock.resume();
                    emit(WorkoutEvent::Resumed);
                }
                Some(Command::Pause | Command::Resume) => {}
                Some(Command::SetIntensity(new)) => {
                    log::info!(target: LOGGER_TARGET, "Intensity {new:?}");
                    if new != intensity {
                        intensity = new;
                        emit(WorkoutEvent::IntensityChanged(new));
                    }
                }
                Some(Command::SkipStep { from }) => {
                    let just_began = step_began.is_some_and(|at| at.elapsed() < SKIP_GUARD);
                    if from == step.start && step.end < total && !just_began {
                        skipped_to = step.end;
                        clock.jump_to(step.end);
                        let to_ms = u64::try_from(step.end.as_millis()).unwrap_or(u64::MAX);
                        log::info!(target: LOGGER_TARGET, "Skipped to {to_ms} ms");
                        emit(WorkoutEvent::Skipped { to_ms });
                    }
                }
                Some(Command::SetStepOffset { step: at, offset }) => {
                    if at == step.start {
                        log::info!(target: LOGGER_TARGET, "Step offset {offset:?}");
                        match offset {
                            StepOffset::Power(watts) => changes.power_offset = watts,
                            StepOffset::Resistance(points) => changes.resistance_offset = points,
                        }
                    }
                }
                Some(Command::SetErgOff { step: at, resistance }) => {
                    if at == step.start && matches!(segment.target, Target::Power(_)) {
                        log::info!(target: LOGGER_TARGET, "ERG off: {resistance:?} %");
                        changes.erg_off = resistance.map(|percent| percent.min(MAX_RESISTANCE));
                        changes.resistance_offset = 0;
                    }
                }
                Some(Command::Stop) | None => break Phase::Stopped,
            },
        }
    };

    log::info!(target: LOGGER_TARGET, "Workout {end:?}");
    sink.set(Target::Free);
    if last_target != Some(Target::Free) {
        emit(WorkoutEvent::TargetChanged(Target::Free));
    }
    emit(WorkoutEvent::Ended(end));
    status.send_replace(WorkoutStatus {
        phase: end,
        elapsed: clock.elapsed(),
        total,
        segment: None,
        target: Some(Target::Free),
        cadence: None,
        cue: None,
        ftp,
        intensity,
        step_offset: 0,
        erg_off: None,
    });
}

impl StepChanges {
    /**
     * What the trainer does for `target` (adjusted by the intensity already), with the offset
     * in it and, when ERG is off, what that replaces.
     */
    fn apply(&self, target: Target) -> (Target, i16, Option<ErgOff>) {
        match (target, self.erg_off) {
            (Target::Power(_), Some(resistance)) => {
                let planned_power = match offset_target(target, self.power_offset) {
                    Target::Power(watts) => watts,
                    Target::Resistance(_) | Target::Free => 0,
                };
                let held = offset_target(Target::Resistance(resistance), self.resistance_offset);
                let erg_off = ErgOff {
                    resistance,
                    planned_power,
                };
                (held, self.resistance_offset, Some(erg_off))
            }
            (Target::Resistance(_), _) => (
                offset_target(target, self.resistance_offset),
                self.resistance_offset,
                None,
            ),
            (Target::Power(_), None) => (
                offset_target(target, self.power_offset),
                self.power_offset,
                None,
            ),
            (Target::Free, _) => (Target::Free, 0, None),
        }
    }
}

/**
 * `target` with a step's `offset`. A target that has power keeps at least 1 W: the
 * intensity may go down after the offset was set, and 0 W would leave nothing to ride.
 */
fn offset_target(target: Target, offset: i16) -> Target {
    match target {
        Target::Power(power) if power > 0 => {
            Target::Power(Intensity::Offset(offset).apply(power).max(1))
        }
        Target::Resistance(percent) => {
            let percent = i16::from(percent).saturating_add(offset);
            // Clamped to what a u8 holds, so the cast is lossless.
            Target::Resistance(percent.clamp(0, i16::from(MAX_RESISTANCE)) as u8)
        }
        Target::Power(_) | Target::Free => Intensity::Offset(offset).adjust(target),
    }
}

impl Clock {
    fn started() -> Clock {
        Clock {
            banked: Duration::ZERO,
            resumed_at: Some(Instant::now()),
        }
    }

    fn elapsed(&self) -> Duration {
        let running = self.resumed_at.map_or(Duration::ZERO, |at| at.elapsed());
        self.banked.saturating_add(running)
    }

    fn is_paused(&self) -> bool {
        self.resumed_at.is_none()
    }

    /** No-op while paused. */
    fn pause(&mut self) {
        if !self.is_paused() {
            self.banked = self.elapsed();
            self.resumed_at = None;
        }
    }

    /** Goes on at `position`; a paused clock stays paused. */
    fn jump_to(&mut self, position: Duration) {
        self.banked = position;
        if !self.is_paused() {
            self.resumed_at = Some(Instant::now());
        }
    }

    /** No-op while running. */
    fn resume(&mut self) {
        if self.is_paused() {
            self.resumed_at = Some(Instant::now());
        }
    }

    /**
     * When workout time reaches `at`. None while paused, or if `at` is too far out for an
     * `Instant` (durations come from a file).
     */
    fn deadline(&self, at: Duration) -> Option<Instant> {
        self.resumed_at?.checked_add(at.saturating_sub(self.banked))
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::sleep;

    use super::*;
    use crate::{
        testing::RecordingSink,
        workout_parser::{Block, Cue, Workout},
    };

    #[tokio::test(start_paused = true)]
    async fn intervals_set_targets_exactly_at_segment_boundaries() {
        guard(async {
            let sink = RecordingSink::new();
            let handle = WorkoutHandle::start(intervals(3, 30, 120), sink.clone());

            let end = wait_for_end(&handle).await;

            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(250)),
                    (secs(30), Target::Power(125)),
                    (secs(150), Target::Power(250)),
                    (secs(180), Target::Power(125)),
                    (secs(300), Target::Power(250)),
                    (secs(330), Target::Power(125)),
                    (secs(450), Target::Free),
                ]
            );
            assert_eq!(end, (Phase::Finished, secs(450)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn tabata_efforts_and_the_last_recovery_are_on_time() {
        guard(async {
            let sink = RecordingSink::new();
            let handle = WorkoutHandle::start(intervals(8, 20, 10), sink.clone());

            wait_for_end(&handle).await;

            let targets = sink.targets();
            assert_eq!(targets.len(), 17);
            assert_eq!(targets[14], (secs(210), Target::Power(250)));
            assert_eq!(targets[15], (secs(230), Target::Power(125)));
            assert_eq!(targets[16], (secs(240), Target::Free));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn pause_sets_the_pause_target_and_freezes_the_workout() {
        guard(async {
            let sink = RecordingSink::new();
            let plan = WorkoutPlan::new(&[steady(30, 1.0), steady(30, 0.5)], 200);
            let handle = WorkoutHandle::start(plan, sink.clone());

            sleep(secs(10)).await;
            handle.commands().try_send(Command::Pause).unwrap();
            sleep(secs(60)).await;
            handle.commands().try_send(Command::Resume).unwrap();
            wait_for_end(&handle).await;

            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(200)),
                    (secs(10), PAUSE_TARGET),
                    (secs(70), Target::Power(200)),
                    (secs(90), Target::Power(100)),
                    (secs(120), Target::Free),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_intensity_adjusts_the_current_and_the_later_targets() {
        guard(async {
            let sink = RecordingSink::new();
            let plan = WorkoutPlan::new(&[steady(30, 1.0), steady(30, 0.5)], 200);
            let handle = WorkoutHandle::start(plan, sink.clone());

            sleep(secs(10)).await;
            set_intensity(&handle, Intensity::Percent(110));
            sleep(secs(10)).await;
            set_intensity(&handle, Intensity::Offset(-10));
            let end = wait_for_end(&handle).await;

            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(200)),
                    (secs(10), Target::Power(220)),
                    (secs(20), Target::Power(190)),
                    (secs(30), Target::Power(90)),
                    (secs(60), Target::Free),
                ]
            );
            assert_eq!(end, (Phase::Finished, secs(60)));
            let status = handle.status();
            assert_eq!(status.borrow().ftp, 200);
            assert_eq!(status.borrow().intensity, Intensity::Offset(-10));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_intensity_set_while_paused_applies_on_resume() {
        guard(async {
            let sink = RecordingSink::new();
            let plan = WorkoutPlan::new(&[steady(60, 1.0)], 200);
            let handle = WorkoutHandle::start(plan, sink.clone());

            sleep(secs(10)).await;
            handle.commands().try_send(Command::Pause).unwrap();
            set_intensity(&handle, Intensity::Percent(95));
            sleep(secs(5)).await;
            handle.commands().try_send(Command::Resume).unwrap();
            settle().await;

            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(200)),
                    (secs(10), PAUSE_TARGET),
                    (secs(15), Target::Power(190)),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_intensity_in_a_ramp_keeps_its_steps_and_adjusts_their_powers() {
        guard(async {
            let sink = RecordingSink::new();
            let ramp = Block::Ramp {
                duration_ms: 100_000,
                power_low: 0.5,
                power_high: 1.0,
                cadence: None,
            };
            // 100 to 200 W in 21 steps.
            let handle = WorkoutHandle::start(WorkoutPlan::new(&[ramp], 200), sink.clone());

            sleep(secs(50)).await;
            set_intensity(&handle, Intensity::Offset(10));
            let end = wait_for_end(&handle).await;

            let targets = sink.targets();
            let at = targets
                .iter()
                .position(|t| t.0 == secs(50))
                .expect("no target at 50 s");
            assert_eq!(
                targets[at - 1..=at + 1],
                [
                    (Duration::from_millis(47_619), Target::Power(150)),
                    (secs(50), Target::Power(160)),
                    (Duration::from_millis(52_380), Target::Power(165)),
                ]
            );
            assert_eq!(
                targets[targets.len() - 2..],
                [
                    (Duration::from_millis(95_238), Target::Power(210)),
                    (secs(100), Target::Free),
                ]
            );
            assert_eq!(end, (Phase::Finished, secs(100)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn elapsed_grows_while_running_and_stays_frozen_while_paused() {
        guard(async {
            let plan = WorkoutPlan::new(&[steady(60, 1.0)], 200);
            let handle = WorkoutHandle::start(plan, RecordingSink::new());
            let status = handle.status();

            sleep(Duration::from_millis(3_500)).await;
            assert_eq!(status.borrow().elapsed, secs(3));

            handle.commands().try_send(Command::Pause).unwrap();
            settle().await;
            assert_eq!(status.borrow().phase, Phase::Paused);
            assert_eq!(status.borrow().elapsed, Duration::from_millis(3_500));

            sleep(secs(10)).await;
            assert_eq!(status.borrow().elapsed, Duration::from_millis(3_500));

            handle.commands().try_send(Command::Resume).unwrap();
            sleep(PROGRESS_INTERVAL).await;
            settle().await;
            assert_eq!(status.borrow().phase, Phase::Running);
            assert_eq!(status.borrow().elapsed, Duration::from_millis(4_500));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_status_has_the_segments_cadence_except_while_paused_and_after_the_end() {
        guard(async {
            let blocks = [
                Block::SteadyState {
                    duration_ms: 10_000,
                    power: 1.0,
                    cadence: Some(95),
                },
                Block::FreeRide {
                    duration_ms: 10_000,
                    cadence: None,
                },
            ];
            let handle = WorkoutHandle::start(WorkoutPlan::new(&blocks, 200), RecordingSink::new());
            let status = handle.status();

            sleep(secs(1)).await;
            assert_eq!(status.borrow().cadence, Some(95));

            handle.commands().try_send(Command::Pause).unwrap();
            settle().await;
            assert_eq!(status.borrow().cadence, None, "paused");

            handle.commands().try_send(Command::Resume).unwrap();
            settle().await;
            assert_eq!(status.borrow().cadence, Some(95));

            sleep(secs(10)).await;
            assert_eq!(status.borrow().cadence, None, "the free ride has none");

            wait_for_end(&handle).await;
            assert_eq!(status.borrow().cadence, None);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn stop_sets_free_and_ends_the_runner_in_time() {
        guard(async {
            let sink = RecordingSink::new();
            let plan = WorkoutPlan::new(&[steady(60, 1.0)], 200);
            let handle = WorkoutHandle::start(plan, sink.clone());
            let status = handle.status();
            sleep(secs(5)).await;

            let before = Instant::now();
            handle.stop().await;

            assert!(before.elapsed() <= STOP_TIMEOUT);
            assert_eq!(status.borrow().phase, Phase::Stopped);
            assert_eq!(sink.targets().last(), Some(&(secs(5), Target::Free)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_empty_plan_finishes_right_away() {
        guard(async {
            let sink = RecordingSink::new();
            let handle = WorkoutHandle::start(WorkoutPlan::default(), sink.clone());

            let end = wait_for_end(&handle).await;

            assert_eq!(end, (Phase::Finished, Duration::ZERO));
            assert_eq!(sink.targets(), vec![(Duration::ZERO, Target::Free)]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_the_handle_ends_the_runner() {
        guard(async {
            let plan = WorkoutPlan::new(&[steady(60, 1.0)], 200);
            let handle = WorkoutHandle::start(plan, RecordingSink::new());
            let mut status = handle.status();
            settle().await;

            drop(handle);

            // The status sender is dropped with the aborted task.
            while status.changed().await.is_ok() {}
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn sends_each_event_once_in_order() {
        guard(async {
            let (events, mut received) = mpsc::unbounded_channel();
            let plan = WorkoutPlan::new(&[steady(30, 1.0), steady(30, 0.5)], 200);
            let handle = WorkoutHandle::start_observed(plan, RecordingSink::new(), events);

            sleep(secs(10)).await;
            send(&handle, Command::Pause);
            send(&handle, Command::Pause);
            sleep(secs(5)).await;
            send(&handle, Command::Resume);
            send(&handle, Command::Resume);
            send(&handle, Command::SetIntensity(Intensity::Percent(110)));
            send(&handle, Command::SetIntensity(Intensity::Percent(110)));
            wait_for_end(&handle).await;

            assert_eq!(
                drain(&mut received),
                vec![
                    WorkoutEvent::TargetChanged(Target::Power(200)),
                    WorkoutEvent::Paused,
                    WorkoutEvent::TargetChanged(PAUSE_TARGET),
                    WorkoutEvent::Resumed,
                    // One command per loop: the target is set again before the intensity.
                    WorkoutEvent::TargetChanged(Target::Power(200)),
                    WorkoutEvent::IntensityChanged(Intensity::Percent(110)),
                    WorkoutEvent::TargetChanged(Target::Power(220)),
                    WorkoutEvent::TargetChanged(Target::Power(110)),
                    WorkoutEvent::TargetChanged(Target::Free),
                    WorkoutEvent::Ended(Phase::Finished),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_stopped_workout_ends_with_the_free_target_and_stopped() {
        guard(async {
            let (events, mut received) = mpsc::unbounded_channel();
            let plan = WorkoutPlan::new(&[steady(60, 1.0)], 200);
            let handle = WorkoutHandle::start_observed(plan, RecordingSink::new(), events);
            sleep(secs(5)).await;

            handle.stop().await;

            assert_eq!(
                drain(&mut received),
                vec![
                    WorkoutEvent::TargetChanged(Target::Power(200)),
                    WorkoutEvent::TargetChanged(Target::Free),
                    WorkoutEvent::Ended(Phase::Stopped),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_free_ride_at_the_end_is_not_sent_twice() {
        guard(async {
            let (events, mut received) = mpsc::unbounded_channel();
            let free = Block::FreeRide {
                duration_ms: 10_000,
                cadence: None,
            };
            let plan = WorkoutPlan::new(&[free], 200);
            let handle = WorkoutHandle::start_observed(plan, RecordingSink::new(), events);

            wait_for_end(&handle).await;

            assert_eq!(
                drain(&mut received),
                vec![
                    WorkoutEvent::TargetChanged(Target::Free),
                    WorkoutEvent::Ended(Phase::Finished),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_workout_goes_on_when_nobody_listens_to_its_events() {
        guard(async {
            let (events, received) = mpsc::unbounded_channel();
            drop(received);
            let sink = RecordingSink::new();
            let plan = WorkoutPlan::new(&[steady(30, 1.0)], 200);
            let handle = WorkoutHandle::start_observed(plan, sink.clone(), events);

            let end = wait_for_end(&handle).await;

            assert_eq!(end, (Phase::Finished, secs(30)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_cue_appears_and_goes_on_time() {
        guard(async {
            let workout = Workout {
                name: "W".into(),
                blocks: vec![steady(60, 1.0)],
                cues: vec![Cue {
                    block: 0,
                    offset_ms: 2_500,
                    message: "Up!".into(),
                    duration_ms: Some(4_000),
                }],
            };
            let handle =
                WorkoutHandle::start(WorkoutPlan::of_workout(&workout, 200), RecordingSink::new());
            let mut status = handle.status();

            let shown = status.wait_for(|s| s.cue.is_some()).await.unwrap().clone();
            let gone = status.wait_for(|s| s.cue.is_none()).await.unwrap().clone();

            assert_eq!(shown.cue.as_deref(), Some("Up!"));
            assert_eq!(shown.elapsed, Duration::from_millis(2_500));
            assert_eq!(gone.elapsed, Duration::from_millis(6_500));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_skip_goes_on_with_the_next_step_and_ends_the_workout_earlier() {
        guard(async {
            let sink = RecordingSink::new();
            let (events, mut received) = mpsc::unbounded_channel();
            let plan = intervals(2, 30, 60);
            let handle = WorkoutHandle::start_observed(plan, sink.clone(), events);

            sleep(secs(10)).await;
            skip(&handle, 0);
            // The second tap of a double tap still means the first step.
            skip(&handle, 0);
            let end = wait_for_end(&handle).await;

            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(250)),
                    (secs(10), Target::Power(125)),
                    (secs(70), Target::Power(250)),
                    (secs(100), Target::Power(125)),
                    (secs(160), Target::Free),
                ]
            );
            assert_eq!(end, (Phase::Finished, secs(180)));
            assert_eq!(
                drain(&mut received)[..3],
                [
                    WorkoutEvent::TargetChanged(Target::Power(250)),
                    WorkoutEvent::Skipped { to_ms: 30_000 },
                    WorkoutEvent::TargetChanged(Target::Power(125)),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_double_tap_skips_one_step_even_when_it_names_the_new_one() {
        guard(async {
            let handle = WorkoutHandle::start(intervals(2, 30, 60), RecordingSink::new());

            sleep(secs(10)).await;
            skip(&handle, 0);
            sleep(Duration::from_millis(200)).await;
            skip(&handle, 30);
            settle().await;
            assert_eq!(handle.status().borrow().segment, Some(1));

            sleep(SKIP_GUARD).await;
            skip(&handle, 30);
            settle().await;
            assert_eq!(handle.status().borrow().segment, Some(2));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_skip_just_after_a_step_ran_out_leaves_the_next_one() {
        guard(async {
            let handle = WorkoutHandle::start(intervals(2, 30, 60), RecordingSink::new());

            sleep(Duration::from_millis(30_200)).await;
            skip(&handle, 30);
            settle().await;
            assert_eq!(handle.status().borrow().segment, Some(1));

            sleep(SKIP_GUARD).await;
            skip(&handle, 30);
            settle().await;
            assert_eq!(handle.status().borrow().segment, Some(2));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_skip_leaves_the_skipped_steps_cue_behind() {
        guard(async {
            let cue = |block, offset_ms, message: &str| Cue {
                block,
                offset_ms,
                message: message.to_owned(),
                duration_ms: None,
            };
            let workout = Workout {
                name: "Cues".to_owned(),
                blocks: vec![steady(60, 1.0), steady(60, 0.5)],
                cues: vec![cue(0, 55_000, "All out"), cue(1, 7_000, "Easy")],
            };
            let plan = WorkoutPlan::of_workout(&workout, 200);
            // Shown past the step's end when that is ridden.
            assert!(plan.cue_at(secs(61)).is_some());
            let handle = WorkoutHandle::start(plan, RecordingSink::new());

            sleep(secs(20)).await;
            skip(&handle, 0);
            settle().await;
            assert_eq!(handle.status().borrow().elapsed, secs(60));
            assert_eq!(handle.status().borrow().cue, None);

            sleep(secs(8)).await;
            assert_eq!(handle.status().borrow().cue.as_deref(), Some("Easy"));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_skip_leaves_a_whole_ramp() {
        guard(async {
            let sink = RecordingSink::new();
            let ramp = Block::Ramp {
                duration_ms: 60_000,
                power_low: 0.5,
                power_high: 0.75,
                cadence: None,
            };
            let plan = WorkoutPlan::new(&[ramp, steady(30, 1.0)], 200);
            let handle = WorkoutHandle::start(plan, sink.clone());

            sleep(secs(1)).await;
            skip(&handle, 0);
            settle().await;

            assert_eq!(
                sink.targets(),
                vec![(secs(0), Target::Power(100)), (secs(1), Target::Power(200)),]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_skip_while_paused_stays_paused() {
        guard(async {
            let sink = RecordingSink::new();
            let plan = WorkoutPlan::new(&[steady(30, 1.0), steady(30, 0.5)], 200);
            let handle = WorkoutHandle::start(plan, sink.clone());

            sleep(secs(10)).await;
            send(&handle, Command::Pause);
            skip(&handle, 0);
            sleep(secs(20)).await;
            let paused = handle.status().borrow().clone();
            send(&handle, Command::Resume);
            wait_for_end(&handle).await;

            assert_eq!((paused.phase, paused.elapsed), (Phase::Paused, secs(30)));
            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(200)),
                    (secs(10), PAUSE_TARGET),
                    (secs(30), Target::Power(100)),
                    (secs(60), Target::Free),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_last_step_cannot_be_skipped() {
        guard(async {
            let plan = WorkoutPlan::new(&[steady(30, 1.0)], 200);
            let handle = WorkoutHandle::start(plan, RecordingSink::new());

            sleep(secs(10)).await;
            skip(&handle, 0);
            settle().await;

            assert!(handle.is_active());
            assert_eq!(wait_for_end(&handle).await, (Phase::Finished, secs(30)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_resistance_step_takes_the_offset_but_not_the_intensity() {
        guard(async {
            let sink = RecordingSink::new();
            let sprint = Block::Resistance {
                duration_ms: 30_000,
                percent: 60,
                cadence: None,
            };
            let plan = WorkoutPlan::new(&[sprint, steady(30, 0.5)], 200);
            let handle = WorkoutHandle::start(plan, sink.clone());

            set_intensity(&handle, Intensity::Percent(110));
            sleep(secs(5)).await;
            offset_resistance(&handle, 0, 5);
            sleep(secs(5)).await;
            offset_resistance(&handle, 0, 100);
            wait_for_end(&handle).await;

            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Resistance(60)),
                    (secs(5), Target::Resistance(65)),
                    (secs(10), Target::Resistance(100)),
                    (secs(30), Target::Power(110)),
                    (secs(60), Target::Free),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn erg_goes_off_and_on_within_a_step_and_each_keeps_its_offset() {
        guard(async {
            let sink = RecordingSink::new();
            let handle =
                WorkoutHandle::start(WorkoutPlan::new(&[steady(60, 1.0)], 200), sink.clone());

            sleep(secs(5)).await;
            offset_step(&handle, 0, 10);
            sleep(secs(5)).await;
            erg_off(&handle, 0, Some(40));
            // Tapped before ERG went off, but sent after it: not the resistance's.
            offset_step(&handle, 0, 20);
            sleep(secs(5)).await;
            offset_resistance(&handle, 0, 5);
            settle().await;
            let status = handle.status().borrow().clone();
            assert_eq!(status.step_offset, 5);
            assert_eq!(
                status.erg_off,
                Some(ErgOff {
                    resistance: 40,
                    planned_power: 220
                })
            );
            // `settle` took 1 ms.
            sleep(Duration::from_millis(4_999)).await;
            erg_off(&handle, 0, None);
            settle().await;
            assert_eq!(handle.status().borrow().step_offset, 20);
            assert_eq!(handle.status().borrow().erg_off, None);
            wait_for_end(&handle).await;

            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(200)),
                    (secs(5), Target::Power(210)),
                    (secs(10), Target::Resistance(40)),
                    (secs(15), Target::Resistance(45)),
                    (secs(20), Target::Power(220)),
                    (secs(60), Target::Free),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn erg_is_on_again_with_the_next_step_and_off_through_a_pause() {
        guard(async {
            let sink = RecordingSink::new();
            let plan = WorkoutPlan::new(&[steady(30, 1.0), steady(30, 0.5)], 200);
            let handle = WorkoutHandle::start(plan, sink.clone());

            sleep(secs(10)).await;
            erg_off(&handle, 0, Some(200));
            sleep(secs(10)).await;
            send(&handle, Command::Pause);
            sleep(secs(10)).await;
            send(&handle, Command::Resume);
            sleep(secs(15)).await;
            // Meant for the first step, but it has ended.
            erg_off(&handle, 0, Some(40));
            wait_for_end(&handle).await;

            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(200)),
                    (secs(10), Target::Resistance(100)),
                    (secs(20), PAUSE_TARGET),
                    (secs(30), Target::Resistance(100)),
                    (secs(40), Target::Power(100)),
                    (secs(70), Target::Free),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_free_ride_has_no_erg_to_turn_off() {
        guard(async {
            let sink = RecordingSink::new();
            let free = Block::FreeRide {
                duration_ms: 30_000,
                cadence: None,
            };
            let handle = WorkoutHandle::start(WorkoutPlan::new(&[free], 200), sink.clone());

            erg_off(&handle, 0, Some(40));
            settle().await;

            assert_eq!(handle.status().borrow().erg_off, None);
            assert_eq!(sink.targets(), vec![(secs(0), Target::Free)]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_step_offset_comes_after_the_intensity_and_goes_with_the_step() {
        guard(async {
            let sink = RecordingSink::new();
            let plan = WorkoutPlan::new(&[steady(30, 1.0), steady(30, 0.5)], 200);
            let handle = WorkoutHandle::start(plan, sink.clone());

            set_intensity(&handle, Intensity::Percent(110));
            sleep(secs(10)).await;
            offset_step(&handle, 0, 10);
            settle().await;
            assert_eq!(handle.status().borrow().step_offset, 10);
            sleep(secs(25)).await;
            // Sent for the first step, but it has ended.
            offset_step(&handle, 0, 20);
            settle().await;
            assert_eq!(handle.status().borrow().step_offset, 0);
            wait_for_end(&handle).await;

            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(200)),
                    (secs(0), Target::Power(220)),
                    (secs(10), Target::Power(230)),
                    (secs(30), Target::Power(110)),
                    (secs(60), Target::Free),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_eased_step_keeps_some_power_when_the_intensity_goes_down() {
        guard(async {
            let sink = RecordingSink::new();
            let handle =
                WorkoutHandle::start(WorkoutPlan::new(&[steady(30, 0.5)], 210), sink.clone());

            offset_step(&handle, 0, -100);
            settle().await;
            set_intensity(&handle, Intensity::Percent(90));
            settle().await;

            let powers: Vec<Target> = sink.targets().into_iter().map(|(_, t)| t).collect();
            assert_eq!(
                powers,
                vec![Target::Power(105), Target::Power(5), Target::Power(1)]
            );
        })
        .await;
    }

    #[test]
    fn an_offset_leaves_a_rest_at_0_w_and_a_free_ride_as_they_are() {
        assert_eq!(offset_target(Target::Power(0), -5), Target::Power(0));
        assert_eq!(offset_target(Target::Power(0), 5), Target::Power(5));
        assert_eq!(offset_target(Target::Free, -5), Target::Free);
    }

    #[test]
    fn huge_deadlines_do_not_overflow() {
        let clock = Clock {
            banked: Duration::ZERO,
            resumed_at: Some(Instant::now()),
        };

        assert_eq!(clock.deadline(Duration::MAX), None);
    }

    /**
     * Waits for Finished or Stopped and returns the phase and the workout time it ended at.
     */
    async fn wait_for_end(handle: &WorkoutHandle) -> (Phase, Duration) {
        let mut status = handle.status();
        let end = status.wait_for(|s| !s.phase.is_active()).await.unwrap();
        (end.phase, end.elapsed)
    }

    fn intervals(repeat: u8, on_secs: u64, off_secs: u64) -> WorkoutPlan {
        let block = Block::Interval {
            repeat,
            on_power: 1.0,
            on_duration_ms: on_secs * 1_000,
            off_power: 0.5,
            off_duration_ms: off_secs * 1_000,
            on_cadence: None,
            off_cadence: None,
        };
        WorkoutPlan::new(&[block], 250)
    }

    fn send(handle: &WorkoutHandle, command: Command) {
        handle.commands().try_send(command).unwrap();
    }

    fn skip(handle: &WorkoutHandle, from_secs: u64) {
        send(
            handle,
            Command::SkipStep {
                from: secs(from_secs),
            },
        );
    }

    fn offset_step(handle: &WorkoutHandle, step_secs: u64, offset: i16) {
        send(
            handle,
            Command::SetStepOffset {
                step: secs(step_secs),
                offset: StepOffset::Power(offset),
            },
        );
    }

    fn offset_resistance(handle: &WorkoutHandle, step_secs: u64, offset: i16) {
        send(
            handle,
            Command::SetStepOffset {
                step: secs(step_secs),
                offset: StepOffset::Resistance(offset),
            },
        );
    }

    fn erg_off(handle: &WorkoutHandle, step_secs: u64, resistance: Option<u8>) {
        send(
            handle,
            Command::SetErgOff {
                step: secs(step_secs),
                resistance,
            },
        );
    }

    fn drain(received: &mut mpsc::UnboundedReceiver<WorkoutEvent>) -> Vec<WorkoutEvent> {
        let mut events = vec![];
        while let Ok(event) = received.try_recv() {
            events.push(event);
        }
        events
    }

    fn set_intensity(handle: &WorkoutHandle, intensity: Intensity) {
        handle
            .commands()
            .try_send(Command::SetIntensity(intensity))
            .unwrap();
    }

    fn steady(duration_secs: u64, power: f64) -> Block {
        Block::SteadyState {
            duration_ms: duration_secs * 1_000,
            power,
            cadence: None,
        }
    }

    /**
     * Fails a test that deadlocks instead of hanging the suite. With paused time, the runtime
     * jumps to the timeout as soon as every task is blocked. Longer than any test workout,
     * since the workouts run on the same paused clock.
     */
    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(3_600), test)
            .await
            .expect("deadlock or hang");
    }

    async fn settle() {
        sleep(Duration::from_millis(1)).await;
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }
}
