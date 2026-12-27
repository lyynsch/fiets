use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{sleep_until, timeout, Instant};

use crate::intensity::Intensity;
use crate::live_plan::{LivePlan, LiveStep};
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
 * How long after a step follows another a skip, more time, a repeat or a hold is ignored. The
 * status names the new step at once, so the second tap of a double tap, or a tap meant for a
 * step that just ran out, may already name the new one, and none of these can be taken back
 * (a hold leaves the step longer).
 */
pub const STEP_GUARD: Duration = Duration::from_secs(1);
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
     * another step is being ridden (it ended meanwhile), within `STEP_GUARD` of the step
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
    /**
     * Makes the step that starts at `step` longer by `by`, whole ms: its target now stays for
     * that much more, then the step goes on (a ramp from where it was). Ignored when another
     * step is being ridden, and within `STEP_GUARD` of the step following another.
     */
    ExtendStep {
        step: Duration,
        by: Duration,
    },
    /**
     * Holds the step that starts at `step`: it goes on at its target now, the time left in it
     * standing still, until `held` is false again or the step is skipped. Ignored when another
     * step is being ridden, and `held` true within `STEP_GUARD` of the step following another.
     */
    SetHold {
        step: Duration,
        held: bool,
    },
    /**
     * Rides the step that starts at `step` once more, as planned (`LivePlan::repeat`): its run
     * of an interval or repeat group after that run, or itself after itself. Ignored when
     * another step is being ridden, and within `STEP_GUARD` of the step following another.
     */
    RepeatStep {
        step: Duration,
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
 * really pauses or resumes, an intensity when it changes, what the rider does to a step when it
 * changes something, a skip, and the end.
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
    /** What the rider did to the step being ridden. A skip comes as both, this one first. */
    StepChanged {
        step: StepRef,
        action: StepAction,
    },
    /** As set on the sink: adjusted by the intensity and the step's offset, `Target::Free` while paused and at the end */
    TargetChanged(Target),
    /** Finished or Stopped. A runner that is aborted sends no end; its channel closes instead. */
    Ended(Phase),
}

/** The step an event is about */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepRef {
    /** Index of the plan's step that it is, or repeats: those with a duration, in order */
    pub planned: usize,
    /** Where it starts in the workout as ridden, ms: tells a step from its repeats */
    pub start_ms: u64,
}

/** What the rider did to a step. An offset, a hold and ERG off end with the step by themselves. */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepAction {
    /** The step got longer */
    Extended {
        by_ms: u64,
    },
    /** Held from here on: the time left stands still */
    Held,
    LetGo,
    /** The step, with its run of a repeat, comes once more, which takes `by_ms` */
    Repeated {
        by_ms: u64,
    },
    /** The rest of the step, `left_ms`, was skipped */
    Skipped {
        left_ms: u64,
    },
    /** The step's offset is this now */
    OffsetChanged(StepOffset),
    /** %, held instead of the step's power */
    ErgOff {
        resistance: u8,
    },
    ErgOn,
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
    /** With what the rider added */
    pub total: Duration,
    /** Index into the segments as they are now, None once the workout has ended */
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
    /** The current step is held: it goes on until the rider lets it */
    pub held: bool,
    /** How long repeating the current step now would add, zero once the workout has ended */
    pub repeat_length: Duration,
    /** The steps as they are now; None while the rider added nothing */
    pub steps: Option<Arc<[LiveStep]>>,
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
    /** While held, up to where the time was added to it, whole ms */
    held_to: Option<Duration>,
}

/** What became of a step's hold as the time went on */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    /** Still held, or not held before either */
    AsItWas,
    /** The workout can't get longer, so the step isn't held any more and runs out */
    RanOut,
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
            held: false,
            repeat_length: Duration::ZERO,
            steps: None,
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
    // The step that starts at `start`, as it is in `live` now.
    let step_ref = |live: &LivePlan, start| StepRef {
        planned: live.planned_index_at(start).unwrap_or_default(),
        start_ms: millis(start),
    };
    let ftp = plan.ftp();
    let mut live = LivePlan::new(plan);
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
        if changes.hold(&mut live, elapsed) == Hold::RanOut {
            emit(WorkoutEvent::StepChanged {
                step: step_ref(&live, changes.step),
                action: StepAction::LetGo,
            });
        }
        let plan = live.plan();
        let (Some((index, &segment)), Some(step)) =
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
            total: plan.total(),
            segment: Some(index),
            target: Some(target),
            cadence,
            cue,
            ftp,
            intensity,
            step_offset,
            erg_off,
            held: changes.held_to.is_some(),
            repeat_length: live.repeat_length(elapsed),
            steps: live.layout(),
        });

        // A cue appears and goes on time, like a target, not at the next progress.
        let next_change = if changes.held_to.is_some() {
            // What is ahead stays as far ahead: only the cue shown now can go.
            plan.cue_at(elapsed).map(|cue| cue.end)
        } else {
            let cue = plan.next_cue_change(elapsed);
            Some(cue.map_or(segment.end, |cue| cue.min(segment.end)))
        };
        let progress = Instant::now() + PROGRESS_INTERVAL;
        let wake = next_change
            .and_then(|at| clock.deadline(at))
            .map_or(progress, |deadline| deadline.min(progress));
        let command = tokio::select! {
            _ = sleep_until(wake), if !clock.is_paused() => continue,
            command = commands.recv() => command,
        };
        // A held step grew since, and a skip goes to its end.
        let now = clock.elapsed();
        let hold = changes.hold(&mut live, now);
        let step = match changes.held_to {
            Some(_) => live.plan().step_at(now).unwrap_or(step),
            None => step,
        };
        // As it is before the command, which may add steps after it but none before.
        let changed_step = step_ref(&live, step.start);
        let emit_step = |action| {
            emit(WorkoutEvent::StepChanged {
                step: changed_step,
                action,
            });
        };
        if hold == Hold::RanOut {
            emit_step(StepAction::LetGo);
        }
        // A tap may have been meant for the step before.
        let just_began = step_began.is_some_and(|at| at.elapsed() < STEP_GUARD);
        match command {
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
                if from == step.start && step.end < live.plan().total() && !just_began {
                    // Or it would grow by what was skipped.
                    if changes.held_to.take().is_some() {
                        emit_step(StepAction::LetGo);
                    }
                    emit_step(StepAction::Skipped {
                        left_ms: millis(step.end.saturating_sub(now)),
                    });
                    skipped_to = step.end;
                    clock.jump_to(step.end);
                    let to_ms = millis(step.end);
                    log::info!(target: LOGGER_TARGET, "Skipped to {to_ms} ms");
                    emit(WorkoutEvent::Skipped { to_ms });
                }
            }
            Some(Command::SetStepOffset { step: at, offset }) => {
                if at == step.start {
                    log::info!(target: LOGGER_TARGET, "Step offset {offset:?}");
                    let (current, new) = match offset {
                        StepOffset::Power(watts) => (&mut changes.power_offset, watts),
                        StepOffset::Resistance(points) => (&mut changes.resistance_offset, points),
                    };
                    if *current != new {
                        *current = new;
                        emit_step(StepAction::OffsetChanged(offset));
                    }
                }
            }
            Some(Command::SetErgOff {
                step: at,
                resistance,
            }) => {
                if at == step.start && matches!(segment.target, Target::Power(_)) {
                    log::info!(target: LOGGER_TARGET, "ERG off: {resistance:?} %");
                    let erg_off = resistance.map(|percent| percent.min(MAX_RESISTANCE));
                    // Each time ERG is off starts without an offset.
                    if changes.resistance_offset != 0 {
                        changes.resistance_offset = 0;
                        emit_step(StepAction::OffsetChanged(StepOffset::Resistance(0)));
                    }
                    if erg_off != changes.erg_off {
                        emit_step(erg_off.map_or(StepAction::ErgOn, |resistance| {
                            StepAction::ErgOff { resistance }
                        }));
                    }
                    changes.erg_off = erg_off;
                }
            }
            Some(Command::ExtendStep { step: at, by }) => {
                // The step may have run out just now: then it is too late.
                if at == step.start && now < step.end && !just_began {
                    let extended = live.add_time(changes.held_to.unwrap_or(whole_ms(now)), by);
                    log::info!(target: LOGGER_TARGET, "Extended by {by:?}: {extended}");
                    if extended {
                        emit_step(StepAction::Extended { by_ms: millis(by) });
                    }
                }
            }
            Some(Command::SetHold { step: at, held }) => {
                let too_soon = held && just_began;
                if at == step.start
                    && now < step.end
                    && held != changes.held_to.is_some()
                    && !too_soon
                {
                    log::info!(target: LOGGER_TARGET, "Held: {held}");
                    changes.held_to = held.then(|| whole_ms(now));
                    emit_step(if held {
                        StepAction::Held
                    } else {
                        StepAction::LetGo
                    });
                }
            }
            Some(Command::RepeatStep { step: at }) => {
                if at == step.start && now < step.end && !just_began {
                    let by_ms = millis(live.repeat_length(now));
                    let repeated = live.repeat(now);
                    log::info!(target: LOGGER_TARGET, "Repeated: {repeated}");
                    if repeated {
                        emit_step(StepAction::Repeated { by_ms });
                    }
                }
            }
            Some(Command::Stop) | None => break Phase::Stopped,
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
        total: live.plan().total(),
        segment: None,
        target: Some(Target::Free),
        cadence: None,
        cue: None,
        ftp,
        intensity,
        step_offset: 0,
        erg_off: None,
        held: false,
        repeat_length: Duration::ZERO,
        steps: live.layout(),
    });
}

impl StepChanges {
    /**
     * Lets a held step grow with the time ridden since it last did, so as much of it is left.
     * By whole ms, as the frontend names a step by its start in ms.
     */
    fn hold(&mut self, live: &mut LivePlan, elapsed: Duration) -> Hold {
        let to = whole_ms(elapsed);
        let Some(from) = self.held_to.filter(|from| *from < to) else {
            return Hold::AsItWas;
        };
        if live.add_time(from, to.saturating_sub(from)) {
            self.held_to = Some(to);
            Hold::AsItWas
        } else {
            self.held_to = None;
            Hold::RanOut
        }
    }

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

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn whole_ms(duration: Duration) -> Duration {
    duration.saturating_sub(Duration::from_nanos(u64::from(
        duration.subsec_nanos() % 1_000_000,
    )))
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
        live_plan::MAX_TOTAL,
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
                drain(&mut received)[..4],
                [
                    WorkoutEvent::TargetChanged(Target::Power(250)),
                    WorkoutEvent::StepChanged {
                        step: StepRef {
                            planned: 0,
                            start_ms: 0
                        },
                        action: StepAction::Skipped { left_ms: 20_000 },
                    },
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

            sleep(STEP_GUARD).await;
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

            sleep(STEP_GUARD).await;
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

    #[tokio::test(start_paused = true)]
    async fn an_extended_step_ends_later_and_so_does_the_workout() {
        guard(async {
            let sink = RecordingSink::new();
            let plan = WorkoutPlan::new(&[steady(30, 1.0), steady(30, 0.5)], 200);
            let handle = WorkoutHandle::start(plan, sink.clone());

            sleep(Duration::from_millis(10_300)).await;
            extend(&handle, 0, 30);
            extend(&handle, 0, 30);
            settle().await;
            let status = handle.status().borrow().clone();
            assert_eq!(status.total, secs(120));
            assert_eq!(status.steps.unwrap()[1].start, secs(90));
            sleep(secs(85)).await;
            // Meant for the first step, but it has ended.
            extend(&handle, 0, 30);
            let end = wait_for_end(&handle).await;

            assert_eq!(end, (Phase::Finished, secs(120)));
            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(200)),
                    (secs(90), Target::Power(100)),
                    (secs(120), Target::Free),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_held_step_goes_on_with_as_much_left_until_it_is_let_go() {
        guard(async {
            let sink = RecordingSink::new();
            let plan = WorkoutPlan::new(&[steady(30, 1.0), steady(30, 0.5)], 200);
            let handle = WorkoutHandle::start(plan, sink.clone());
            let left = || {
                let status = handle.status().borrow().clone();
                status.steps.unwrap()[0].end - status.elapsed
            };

            sleep(Duration::from_millis(29_500)).await;
            hold(&handle, 0, true);
            for _ in 0..10 {
                sleep(Duration::from_millis(3_700)).await;
                assert!(handle.status().borrow().held);
                assert_eq!(left(), Duration::from_millis(500));
            }
            hold(&handle, 0, false);
            let end = wait_for_end(&handle).await;

            assert_eq!(end, (Phase::Finished, secs(97)));
            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(200)),
                    (secs(67), Target::Power(100)),
                    (secs(97), Target::Free),
                ]
            );
        })
        .await;
    }

    /** The clock runs in ns, so a hold may begin less than a ms before the step ends. */
    #[test]
    fn a_hold_in_a_steps_last_ms_keeps_it_from_ending() {
        let mut live = LivePlan::new(WorkoutPlan::new(&[steady(1, 1.0), steady(1, 0.5)], 200));
        let mut now = Duration::from_nanos(999_999_999);
        let mut changes = StepChanges {
            held_to: Some(whole_ms(now)),
            ..StepChanges::default()
        };

        for _ in 0..1_000 {
            now += Duration::from_nanos(1_234_567);
            assert_eq!(changes.hold(&mut live, now), Hold::AsItWas);
            let step = live.plan().step_at(now).unwrap();
            assert_eq!(step.start, Duration::ZERO);
            assert_eq!(step.end, whole_ms(step.end));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_held_step_can_be_skipped_and_the_next_is_not_held() {
        guard(async {
            let sink = RecordingSink::new();
            let (events, mut received) = mpsc::unbounded_channel();
            let plan = WorkoutPlan::new(&[steady(30, 1.0), steady(30, 0.5)], 200);
            let handle = WorkoutHandle::start_observed(plan, sink.clone(), events);

            sleep(Duration::from_millis(29_900)).await;
            hold(&handle, 0, true);
            // More than was left, between two progresses.
            sleep(Duration::from_millis(60_700)).await;
            skip(&handle, 0);
            settle().await;

            let status = handle.status().borrow().clone();
            assert!(!status.held);
            assert_eq!(status.target, Some(Target::Power(100)));
            // The time ridden and the 100 ms that were left.
            let events = drain(&mut received);
            assert!(events.contains(&WorkoutEvent::Skipped { to_ms: 90_700 }));
            assert_eq!(
                actions(&events),
                [
                    (0, StepAction::Held),
                    (0, StepAction::LetGo),
                    (0, StepAction::Skipped { left_ms: 100 }),
                ]
            );
            assert_eq!(
                wait_for_end(&handle).await,
                (Phase::Finished, Duration::from_millis(120_700))
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_hold_ends_with_an_event_when_the_workout_cannot_get_longer() {
        // Noticed at a progress, or by a command between two.
        for command_at in [None, Some(Duration::from_millis(10_050))] {
            guard(async {
                let (events, mut received) = mpsc::unbounded_channel();
                let plan = WorkoutPlan::new(&[steady(30, 1.0), steady(30, 0.5)], 200);
                let handle = WorkoutHandle::start_observed(plan, RecordingSink::new(), events);

                // Leaves 10 s to hold.
                extend(&handle, 0, (MAX_TOTAL - secs(70)).as_secs());
                hold(&handle, 0, true);
                sleep(secs(9)).await;
                assert!(handle.status().borrow().held);
                if let Some(at) = command_at {
                    sleep(at - secs(9)).await;
                    set_intensity(&handle, Intensity::Percent(90));
                    settle().await;
                } else {
                    sleep(secs(5)).await;
                }

                assert!(!handle.status().borrow().held);
                let by_ms = millis(MAX_TOTAL - secs(70));
                assert_eq!(
                    actions(&drain(&mut received)),
                    [
                        (0, StepAction::Extended { by_ms }),
                        (0, StepAction::Held),
                        (0, StepAction::LetGo),
                    ]
                );
            })
            .await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_hold_stands_still_with_a_pause_and_goes_on_after_it() {
        guard(async {
            let plan = WorkoutPlan::new(&[steady(30, 1.0), steady(30, 0.5)], 200);
            let handle = WorkoutHandle::start(plan, RecordingSink::new());

            sleep(secs(10)).await;
            hold(&handle, 0, true);
            sleep(secs(10)).await;
            send(&handle, Command::Pause);
            sleep(secs(100)).await;
            assert!(handle.status().borrow().held);
            assert_eq!(handle.status().borrow().total, secs(70));
            send(&handle, Command::Resume);
            sleep(secs(5)).await;
            hold(&handle, 0, false);

            assert_eq!(wait_for_end(&handle).await, (Phase::Finished, secs(75)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_held_ramp_stays_at_its_power_and_then_goes_on() {
        guard(async {
            let sink = RecordingSink::new();
            let ramp = Block::Ramp {
                duration_ms: 30_000,
                power_low: 0.5,
                power_high: 0.55,
                cadence: None,
            };
            let handle = WorkoutHandle::start(WorkoutPlan::new(&[ramp], 200), sink.clone());

            sleep(secs(12)).await;
            hold(&handle, 0, true);
            sleep(secs(60)).await;
            hold(&handle, 0, false);
            wait_for_end(&handle).await;

            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(100)),
                    (secs(10), Target::Power(105)),
                    (secs(80), Target::Power(110)),
                    (secs(90), Target::Free),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_hold_wakes_for_the_end_of_the_cue_shown_but_not_for_the_next() {
        guard(async {
            let cue = |offset_ms, message: &str| Cue {
                block: 0,
                offset_ms,
                message: message.to_owned(),
                duration_ms: Some(5_000),
            };
            let workout = Workout {
                name: "Cues".to_owned(),
                blocks: vec![steady(60, 1.0)],
                cues: vec![cue(0, "Go"), cue(10_000, "Harder")],
            };
            let plan = WorkoutPlan::of_workout(&workout, 200);
            let handle = WorkoutHandle::start(plan, RecordingSink::new());

            sleep(Duration::from_millis(4_100)).await;
            hold(&handle, 0, true);
            settle().await;
            assert_eq!(handle.status().borrow().cue.as_deref(), Some("Go"));
            sleep(secs(1)).await;
            assert_eq!(handle.status().borrow().cue, None);

            // Just before the next cue would have come, which stays as far ahead.
            sleep(secs(30)).await;
            assert_eq!(handle.status().borrow().cue, None);
            hold(&handle, 0, false);
            sleep(secs(6)).await;
            assert_eq!(handle.status().borrow().cue.as_deref(), Some("Harder"));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_repeated_interval_comes_once_more_after_its_recovery() {
        guard(async {
            let sink = RecordingSink::new();
            let handle = WorkoutHandle::start(intervals(1, 20, 10), sink.clone());

            sleep(secs(5)).await;
            assert_eq!(handle.status().borrow().repeat_length, secs(30));
            repeat(&handle, 0);
            settle().await;
            assert_eq!(handle.status().borrow().total, secs(60));
            sleep(secs(20)).await;
            // Meant for the on part, but it has ended.
            repeat(&handle, 0);
            wait_for_end(&handle).await;

            assert_eq!(
                sink.targets(),
                vec![
                    (secs(0), Target::Power(250)),
                    (secs(20), Target::Power(125)),
                    (secs(30), Target::Power(250)),
                    (secs(50), Target::Power(125)),
                    (secs(60), Target::Free),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_tap_just_after_a_step_ran_out_does_not_make_the_next_one_longer() {
        guard(async {
            let (events, mut received) = mpsc::unbounded_channel();
            let plan = WorkoutPlan::new(&[steady(30, 1.0), steady(30, 0.5)], 200);
            let handle = WorkoutHandle::start_observed(plan, RecordingSink::new(), events);
            let tap_each = || {
                extend(&handle, 30, 30);
                repeat(&handle, 30);
                hold(&handle, 30, true);
            };

            sleep(Duration::from_millis(30_200)).await;
            tap_each();
            settle().await;
            assert_eq!(actions(&drain(&mut received)), []);
            assert_eq!(handle.status().borrow().total, secs(60));
            assert!(!handle.status().borrow().held);

            sleep(STEP_GUARD).await;
            tap_each();
            settle().await;
            assert_eq!(actions(&drain(&mut received)).len(), 3);
            assert!(handle.status().borrow().held);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn each_change_of_a_step_is_an_event_once_with_the_step_it_was_for() {
        guard(async {
            let (events, mut received) = mpsc::unbounded_channel();
            let handle =
                WorkoutHandle::start_observed(intervals(1, 30, 30), RecordingSink::new(), events);

            sleep(secs(5)).await;
            offset_step(&handle, 0, 10);
            offset_step(&handle, 0, 10);
            erg_off(&handle, 0, None);
            erg_off(&handle, 0, Some(40));
            settle().await;
            offset_resistance(&handle, 0, 5);
            erg_off(&handle, 0, None);
            hold(&handle, 0, false);
            repeat(&handle, 0);
            // For a step that isn't being ridden
            extend(&handle, 30, 30);
            // The repeated on part: the same step of the plan, elsewhere in the ride.
            sleep(secs(60)).await;
            extend(&handle, 60, 30);
            settle().await;

            let events = drain(&mut received);
            assert_eq!(
                actions(&events),
                [
                    (0, StepAction::OffsetChanged(StepOffset::Power(10))),
                    (0, StepAction::ErgOff { resistance: 40 }),
                    (0, StepAction::OffsetChanged(StepOffset::Resistance(5))),
                    // ERG on takes the offset with it.
                    (0, StepAction::OffsetChanged(StepOffset::Resistance(0))),
                    (0, StepAction::ErgOn),
                    (0, StepAction::Repeated { by_ms: 60_000 }),
                    (60_000, StepAction::Extended { by_ms: 30_000 }),
                ]
            );
            assert!(events.iter().all(|event| !matches!(
                event,
                WorkoutEvent::StepChanged { step, .. } if step.planned != 0
            )));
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

    fn extend(handle: &WorkoutHandle, step_secs: u64, by_secs: u64) {
        send(
            handle,
            Command::ExtendStep {
                step: secs(step_secs),
                by: secs(by_secs),
            },
        );
    }

    fn hold(handle: &WorkoutHandle, step_secs: u64, held: bool) {
        send(
            handle,
            Command::SetHold {
                step: secs(step_secs),
                held,
            },
        );
    }

    fn repeat(handle: &WorkoutHandle, step_secs: u64) {
        send(
            handle,
            Command::RepeatStep {
                step: secs(step_secs),
            },
        );
    }

    /** What the rider did, each with the start of the step it was for, ms */
    fn actions(events: &[WorkoutEvent]) -> Vec<(u64, StepAction)> {
        events
            .iter()
            .filter_map(|event| match event {
                WorkoutEvent::StepChanged { step, action } => Some((step.start_ms, *action)),
                _ => None,
            })
            .collect()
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
