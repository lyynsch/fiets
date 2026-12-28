use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use fiets_ftms::gatt::GattPeripheral;
use fiets_workout::{
    intensity::Intensity,
    live_plan::LiveStep,
    plan::WorkoutPlan,
    record::Measurement,
    recorder::RecordingJournal,
    runner::{Command, ErgOff, Phase, WorkoutHandle, WorkoutStatus},
    target::{Target, TargetSink},
    workout_parser::Workout,
};
use thiserror::Error;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::mpsc::{self, error::TrySendError};
use tokio::sync::{watch, Mutex};
use tokio::time::Instant;

use super::auto_pause::{is_rest, AutoPause};
use super::recordings::Recordings;
use super::trainer::{Trainer, TrainerEvent};

const LOGGER_TARGET: &str = "Workout";
/** The rider's pauses and resumes not yet passed on; more are dropped, like the runner's. */
const RIDER_COMMAND_BUFFER: usize = 8;

/**
 * The selected workout and, once one is started, its runner and its progress. The lock is only
 * held for short state access, never while waiting for the runner or the trainer.
 */
pub struct WorkoutState {
    inner: Mutex<WorkoutStateInner>,
    progress: ProgressPublisher,
}

#[derive(Debug, Clone, Error)]
pub enum WorkoutError {
    #[error("A workout is already running.")]
    AlreadyRunning,
    #[error("No workout is running.")]
    NotRunning,
    #[error("No workout selected.")]
    NoWorkoutSelected,
    #[error("The FTP must be greater than 0 W.")]
    InvalidFtp,
    #[error("The intensity is too low: a block at FTP would get 0 W.")]
    InvalidIntensity,
    #[error("No trainer is set up. Connect to a trainer first.")]
    NoTrainer,
}

/**
 * The workout the next start runs: what the library holds of it.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct Selection {
    /** The library workout's id, linked from its completed workouts */
    pub library_id: Option<i64>,
    /** The plan it is ridden for, linked from its completed workouts */
    pub planned_id: Option<i64>,
    pub workout: Workout,
}

/**
 * What a workout needs from the trainer: where to set targets, and the rider's pauses.
 */
pub struct WorkoutTrainer {
    pub sink: Arc<dyn TargetSink>,
    pub events: broadcast::Receiver<TrainerEvent>,
}

impl<P: GattPeripheral> From<&Trainer<P>> for WorkoutTrainer {
    fn from(trainer: &Trainer<P>) -> WorkoutTrainer {
        WorkoutTrainer {
            sink: trainer.targets.clone(),
            events: trainer.events(),
        }
    }
}

/**
 * A workout's progress, as the frontend shows it (`WorkoutProgressDto`).
 */
#[derive(Debug, Clone, PartialEq)]
pub struct WorkoutProgress {
    pub phase: Phase,
    /** Where in the workout: the time ridden plus what was skipped. Frozen while paused */
    pub elapsed_ms: u64,
    /** With what the rider added */
    pub total_ms: u64,
    /** W. None without a power target: a resistance, a free ride, a pause, or the workout ended */
    pub target_power: Option<u16>,
    /** % of the trainer's range, where it holds a resistance; None otherwise */
    pub target_resistance: Option<u8>,
    /** rpm, the rider's cadence target. None for none, while paused, or once ended */
    pub target_cadence: Option<u16>,
    /** The cue shown now. None for none, while paused, or once ended */
    pub cue: Option<String>,
    /** W, the FTP the workout was started with */
    pub ftp: u16,
    /** Applied to each power target, `target_power` included */
    pub intensity: Intensity,
    /**
     * Added to the current step's target, which includes it: W, or percentage points of
     * `target_resistance`; 0 from the next step on
     */
    pub step_offset: i16,
    /** Some while the rider has ERG off in a step with a power target */
    pub erg_off: Option<ErgOff>,
    /** The current step is held: it goes on until the rider lets it */
    pub held: bool,
    /** How much longer repeating the current step now makes the workout; 0 once it has ended */
    pub repeat_ms: u64,
    /** The steps as they are now; None while the rider added nothing */
    pub steps: Option<Arc<[LiveStep]>>,
    /** Paused until the rider pedals (`AutoPause`), not by them */
    pub waits_for_pedalling: bool,
    /** Paused until the rider pedals for the first time: the workout hasn't really started */
    pub waits_to_start: bool,
}

#[derive(Default)]
struct WorkoutStateInner {
    selected: Option<Selection>,
    running: Option<WorkoutHandle>,
    // The rider's pauses and resumes for the running workout's task, which tells `AutoPause`
    // and passes them on.
    rider_commands: Option<mpsc::Sender<Command>>,
    // Set by `stop` while its runner stops; closes when it has (see `stopping`).
    stopping: Option<watch::Receiver<()>>,
}

/**
 * Publishes the progress of the latest workout. A workout's task publishes only while its
 * workout is the latest, so one that ends late can't overwrite a newer one's progress.
 */
#[derive(Debug, Clone)]
struct ProgressPublisher {
    progress: Arc<watch::Sender<Option<WorkoutProgress>>>,
    latest: Arc<AtomicU64>,
}

impl Default for WorkoutState {
    fn default() -> WorkoutState {
        WorkoutState {
            inner: Mutex::default(),
            progress: ProgressPublisher {
                progress: Arc::new(watch::channel(None).0),
                latest: Arc::new(AtomicU64::new(0)),
            },
        }
    }
}

impl WorkoutState {
    /**
     * Makes `selection` the workout the next `start` runs. Rejected while a workout is active.
     */
    pub async fn select(&self, selection: Selection) -> Result<(), WorkoutError> {
        let mut state = self.inner.lock().await;
        if state.active().is_some() {
            return Err(WorkoutError::AlreadyRunning);
        }
        state.selected = Some(selection);
        Ok(())
    }

    /**
     * The workout the next `start` runs, None before the first `select`. It can't change while
     * a workout is active, so it is also the one being ridden then.
     */
    pub async fn selected(&self) -> Option<Selection> {
        self.inner.lock().await.selected.clone()
    }

    /**
     * Starts the runner on the trainer (None if there is none), its recording in
     * `recordings`, and the per-workout task that publishes its progress and follows the
     * trainer's pauses. The recorder listens before the runner starts, so it misses nothing;
     * it never holds the workout up. Waits for a `stop` in progress first: the old runner
     * sets the free target when it ends, which would override the new workout's target.
     */
    pub async fn start<J: RecordingJournal>(
        &self,
        ftp: u16,
        trainer: Option<WorkoutTrainer>,
        recordings: &Recordings<J>,
    ) -> Result<(), WorkoutError> {
        if ftp == 0 {
            return Err(WorkoutError::InvalidFtp);
        }

        let mut state = loop {
            let mut state = self.inner.lock().await;
            let Some(mut stopping) = state.stopping() else {
                break state;
            };
            drop(state);
            log::debug!(target: &LOGGER_TARGET, "Waiting for the previous workout to stop.");
            // Fails once the stop has ended, which is what this waits for.
            let _ = stopping.changed().await;
        };
        if state.active().is_some() {
            return Err(WorkoutError::AlreadyRunning);
        }
        let Some(selection) = state
            .selected
            .clone()
            .filter(|selection| !selection.workout.blocks.is_empty())
        else {
            return Err(WorkoutError::NoWorkoutSelected);
        };
        let trainer = trainer.ok_or(WorkoutError::NoTrainer)?;

        log::debug!(target: &LOGGER_TARGET, "Starting workout with an FTP of {ftp} W.");
        let plan = WorkoutPlan::of_workout(&selection.workout, ftp);
        let (events, workout_events) = mpsc::unbounded_channel();
        recordings.start(selection, ftp, workout_events).await;
        let handle = WorkoutHandle::start_observed(plan, trainer.sink, events);
        let (rider_commands, rider) = mpsc::channel(RIDER_COMMAND_BUFFER);
        tokio::spawn(follow_workout(
            handle.status(),
            Followed {
                rider: Some(rider),
                events: Some(trainer.events),
                measurements: Some(recordings.measurements()),
            },
            handle.commands(),
            self.progress.clone(),
            self.progress.next_workout(),
        ));
        state.running = Some(handle);
        state.rider_commands = Some(rider_commands);
        Ok(())
    }

    /**
     * Sends a command to the running workout without waiting. A full channel means the runner
     * has unprocessed commands already, so this one is dropped.
     */
    pub async fn send_command(&self, command: Command) -> Result<(), WorkoutError> {
        let commands = {
            let mut state = self.inner.lock().await;
            let runner = state.active().ok_or(WorkoutError::NotRunning)?.commands();
            match (&command, &state.rider_commands) {
                // Through the workout's task, so `AutoPause` knows whose they are.
                (Command::Pause | Command::Resume, Some(rider)) => rider.clone(),
                _ => runner,
            }
        };

        try_send_command(&commands, command)
    }

    /**
     * Makes the active workout harder or easier, like `send_command`. Rejects an intensity
     * that would take a target at FTP down to 0 W. Lower targets may still reach 0 W, which
     * `RideController` clamps to the trainer's Supported Power Range if it has one.
     */
    pub async fn set_intensity(&self, intensity: Intensity) -> Result<(), WorkoutError> {
        let (commands, ftp) = {
            let mut state = self.inner.lock().await;
            let workout = state.active().ok_or(WorkoutError::NotRunning)?;
            (workout.commands(), workout.ftp())
        };
        if intensity.apply(ftp) == 0 {
            return Err(WorkoutError::InvalidIntensity);
        }

        try_send_command(&commands, Command::SetIntensity(intensity))
    }

    /**
     * Stops the active workout and waits for its runner to end. A `start` meanwhile waits for
     * it.
     */
    pub async fn stop(&self) -> Result<(), WorkoutError> {
        // Dropped when this ends, also if it is cancelled, which ends the stopping.
        let (_stopped, stopping) = watch::channel(());
        let handle = {
            let mut state = self.inner.lock().await;
            state.active().ok_or(WorkoutError::NotRunning)?;
            state.stopping = Some(stopping);
            state.rider_commands = None;
            state.running.take()
        };
        if let Some(handle) = handle {
            handle.stop().await;
        }
        Ok(())
    }

    /**
     * The latest workout's progress, None before the first one.
     */
    pub fn progress(&self) -> Option<WorkoutProgress> {
        self.progress.progress.borrow().clone()
    }

    /**
     * Changes with `progress`: about once a second while a workout runs, and when it pauses,
     * resumes or ends.
     */
    pub fn progress_changes(&self) -> watch::Receiver<Option<WorkoutProgress>> {
        self.progress.progress.subscribe()
    }

    /**
     * Takes the workout out, whether it is still active or not.
     */
    pub async fn take_running(&self) -> Option<WorkoutHandle> {
        let mut state = self.inner.lock().await;
        state.rider_commands = None;
        state.running.take()
    }

    /**
     * Makes `handle` the running workout, for tests of code that stops it.
     */
    #[cfg(test)]
    pub async fn set_running(&self, handle: WorkoutHandle) {
        self.inner.lock().await.running = Some(handle);
    }
}

impl WorkoutStateInner {
    /**
     * The running (or paused) workout. A workout that has ended is cleared here, so it doesn't
     * block the next one.
     */
    fn active(&mut self) -> Option<&mut WorkoutHandle> {
        if self.running.as_ref().is_some_and(|w| !w.is_active()) {
            log::debug!(target: &LOGGER_TARGET, "The previous workout has ended.");
            self.running = None;
            self.rider_commands = None;
        }
        self.running.as_mut()
    }

    /**
     * The stop in progress, if any. One that has ended is cleared here.
     */
    fn stopping(&mut self) -> Option<watch::Receiver<()>> {
        if self
            .stopping
            .as_ref()
            .is_some_and(|s| s.has_changed().is_err())
        {
            self.stopping = None;
        }
        self.stopping.clone()
    }
}

/**
 * A full channel means the runner has unprocessed commands already, so this one is dropped.
 */
fn try_send_command(
    commands: &mpsc::Sender<Command>,
    command: Command,
) -> Result<(), WorkoutError> {
    match commands.try_send(command) {
        Ok(()) => Ok(()),
        Err(TrySendError::Full(command)) => {
            log::warn!(target: &LOGGER_TARGET, "Dropping {command:?}, the runner is busy");
            Ok(())
        }
        Err(TrySendError::Closed(_)) => Err(WorkoutError::NotRunning),
    }
}

impl From<&WorkoutStatus> for WorkoutProgress {
    fn from(status: &WorkoutStatus) -> WorkoutProgress {
        WorkoutProgress {
            phase: status.phase,
            elapsed_ms: millis(status.elapsed),
            total_ms: millis(status.total),
            target_power: match status.target {
                Some(Target::Power(watts)) => Some(watts),
                Some(Target::Resistance(_) | Target::Free) | None => None,
            },
            target_resistance: match status.target {
                Some(Target::Resistance(percent)) => Some(percent),
                Some(Target::Power(_) | Target::Free) | None => None,
            },
            target_cadence: status.cadence,
            cue: status.cue.clone(),
            ftp: status.ftp,
            intensity: status.intensity,
            step_offset: status.step_offset,
            erg_off: status.erg_off,
            held: status.held,
            repeat_ms: millis(status.repeat_length),
            steps: status.steps.clone(),
            waits_for_pedalling: false,
            waits_to_start: false,
        }
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

impl ProgressPublisher {
    /**
     * A number for a new workout, which makes it the latest.
     */
    fn next_workout(&self) -> u64 {
        self.latest.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
    }

    fn publish(&self, workout: u64, progress: WorkoutProgress) {
        // Checked under the watch's lock, so a newer workout's publish can't come in between.
        self.progress.send_if_modified(|current| {
            if self.latest.load(Ordering::SeqCst) != workout {
                return false;
            }
            let changed = current.as_ref() != Some(&progress);
            *current = Some(progress);
            changed
        });
    }
}

/**
 * The per-workout task.
 * - Publishes the workout's progress whenever its status changes. The status is terminal
 *   before the end is published, so the workout no longer counts as active when the frontend
 *   hears it.
 * - Pauses and resumes the workout when the rider does that on the trainer, and passes on
 *   those they make in the app: `AutoPause` hears of both first.
 * - Starts it once the rider pedals, and pauses it while they don't, except in a rest
 *   (`AutoPause`).
 *
 * Ends on a terminal phase, or when the runner is gone, which is published as stopped.
 */
async fn follow_workout(
    mut status: watch::Receiver<WorkoutStatus>,
    followed: Followed,
    commands: mpsc::Sender<Command>,
    progress: ProgressPublisher,
    workout: u64,
) {
    let Followed {
        mut rider,
        mut events,
        mut measurements,
    } = followed;
    let mut auto_pause = AutoPause::default();
    loop {
        let (mut current, resting) = {
            let status = status.borrow_and_update();
            (WorkoutProgress::from(&*status), is_rest(&status))
        };
        let phase = current.phase;
        auto_pause.on_phase(phase);
        auto_pause.on_rest(resting, Instant::now());
        current.waits_for_pedalling = auto_pause.waits_for_pedalling();
        current.waits_to_start = auto_pause.waits_to_start();
        progress.publish(workout, current);
        if !phase.is_active() {
            return;
        }

        tokio::select! {
            changed = status.changed() => if changed.is_err() {
                // Aborted before it published an end.
                let mut stopped = WorkoutProgress::from(&*status.borrow());
                stopped.phase = Phase::Stopped;
                stopped.target_power = None;
                stopped.target_resistance = None;
                stopped.target_cadence = None;
                stopped.cue = None;
                progress.publish(workout, stopped);
                return;
            },
            command = next_command(&mut rider) => match command {
                Some(command) => {
                    auto_pause.on_rider_command(&command, Instant::now());
                    send(&commands, command);
                }
                // The workout was stopped or taken out. Keep watching the status.
                None => rider = None,
            },
            event = next_event(&mut events) => match event {
                Ok(TrainerEvent::PausedByUser) => {
                    forward(&mut auto_pause, &commands, Command::Pause);
                }
                Ok(TrainerEvent::ResumedByUser) => {
                    forward(&mut auto_pause, &commands, Command::Resume);
                }
                Err(RecvError::Lagged(missed)) => {
                    log::warn!(target: &LOGGER_TARGET, "Missed {missed} trainer events");
                }
                // The trainer is gone. Keep watching the status.
                Err(RecvError::Closed) => events = None,
            },
            measurement = next_event(&mut measurements) => match measurement {
                Ok(measurement) => {
                    if let Some(command) = auto_pause.on_measurement(&measurement, Instant::now()) {
                        log::info!(target: &LOGGER_TARGET, "{command:?}: pedalling started or stopped");
                        send(&commands, command);
                    }
                }
                // Missed ones don't matter: the next one tells.
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => measurements = None,
            },
        }
    }
}

/**
 * What the per-workout task follows besides the workout's status. Each is None once it ended
 * (and in tests that leave it out).
 */
struct Followed {
    /** The rider's pauses and resumes in the app */
    rider: Option<mpsc::Receiver<Command>>,
    /** The trainer's, pauses and resumes pressed on it */
    events: Option<broadcast::Receiver<TrainerEvent>>,
    measurements: Option<broadcast::Receiver<Measurement>>,
}

/**
 * The rider's next command, None once the sender is gone. Never ready without a receiver.
 */
async fn next_command(rider: &mut Option<mpsc::Receiver<Command>>) -> Option<Command> {
    match rider {
        Some(rider) => rider.recv().await,
        None => std::future::pending().await,
    }
}

/**
 * The next trainer event or measurement. Never ready without a receiver.
 */
async fn next_event<T: Clone>(events: &mut Option<broadcast::Receiver<T>>) -> Result<T, RecvError> {
    match events {
        Some(events) => events.recv().await,
        None => std::future::pending().await,
    }
}

fn forward(auto_pause: &mut AutoPause, commands: &mpsc::Sender<Command>, command: Command) {
    log::info!(target: &LOGGER_TARGET, "{command:?} from the trainer");
    auto_pause.on_rider_command(&command, Instant::now());
    send(commands, command);
}

fn send(commands: &mpsc::Sender<Command>, command: Command) {
    if let Err(TrySendError::Full(command)) = commands.try_send(command) {
        log::warn!(target: &LOGGER_TARGET, "Dropping {command:?}, the runner is busy");
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fiets_workout::{
        record::{Measurement, RecordEnd, TrainerMeasurement},
        runner::PAUSE_TARGET,
        target::Target,
        testing::{MemoryJournal, RecordingSink},
        workout_parser::Block,
    };
    use tokio::time::{sleep, timeout};

    use super::*;
    use crate::ride::auto_pause::START_GRACE;
    use crate::ride::recordings::RecorderSetup;

    #[tokio::test(start_paused = true)]
    async fn progress_is_published_while_running_and_the_end_after_the_workout_ended() {
        guard(async {
            let state = selected(vec![steady(2)]).await;
            let mut progress = state.progress_changes();

            state.start(200, trainer(), &recorder()).await.unwrap();

            let running = wait_for_phase(&mut progress, Phase::Running).await;
            assert_eq!((running.total_ms, running.target_power), (2_000, Some(100)));
            let finished = wait_for_phase(&mut progress, Phase::Finished).await;
            assert_eq!((finished.elapsed_ms, finished.target_power), (2_000, None));
            assert!(state.inner.lock().await.active().is_none());
            assert_eq!(state.progress(), Some(finished));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_selected_workouts_cues_are_in_its_progress() {
        guard(async {
            let state = WorkoutState::default();
            let mut with_cue = selection(vec![steady(2)]);
            with_cue.workout.cues = vec![fiets_workout::workout_parser::Cue {
                block: 0,
                offset_ms: 1_000,
                message: "Last second".into(),
                duration_ms: None,
            }];
            state.select(with_cue).await.unwrap();
            let mut progress = state.progress_changes();

            state.start(200, trainer(), &recorder()).await.unwrap();

            let shown = progress
                .wait_for(|p| p.as_ref().is_some_and(|p| p.cue.is_some()))
                .await
                .unwrap()
                .clone()
                .unwrap();
            assert_eq!(
                (shown.elapsed_ms, shown.cue.as_deref()),
                (1_000, Some("Last second"))
            );
            let finished = wait_for_phase(&mut progress, Phase::Finished).await;
            assert_eq!(finished.cue, None);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_selection_stays_while_its_workout_runs_and_after() {
        guard(async {
            assert_eq!(WorkoutState::default().selected().await, None);
            let state = selected(vec![steady(60)]).await;
            state.start(200, trainer(), &recorder()).await.unwrap();

            assert_eq!(
                state.selected().await,
                Some(selection(vec![steady(60)])),
                "the workout being ridden"
            );
            state.stop().await.unwrap();
            assert_eq!(state.selected().await, Some(selection(vec![steady(60)])));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn stop_takes_the_workout_out_and_publishes_stopped() {
        guard(async {
            let state = selected(vec![steady(60)]).await;
            let mut progress = state.progress_changes();
            state.start(200, trainer(), &recorder()).await.unwrap();

            state.stop().await.unwrap();

            wait_for_phase(&mut progress, Phase::Stopped).await;
            assert!(state.inner.lock().await.running.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_intensity_is_published_with_the_adjusted_target() {
        guard(async {
            let state = selected(vec![steady(60)]).await;
            let mut progress = state.progress_changes();
            state.start(200, trainer(), &recorder()).await.unwrap();

            state.set_intensity(Intensity::Offset(15)).await.unwrap();

            let published = progress
                .wait_for(|p| p.as_ref().is_some_and(|p| p.target_power == Some(115)))
                .await
                .unwrap()
                .clone()
                .unwrap();
            assert_eq!(published.ftp, 200);
            assert_eq!(published.intensity, Intensity::Offset(15));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_intensity_that_leaves_no_power_at_ftp_is_rejected() {
        guard(async {
            let state = selected(vec![steady(60)]).await;
            state.start(200, trainer(), &recorder()).await.unwrap();

            for intensity in [Intensity::Offset(-200), Intensity::Percent(0)] {
                let result = state.set_intensity(intensity).await;

                assert!(matches!(result, Err(WorkoutError::InvalidIntensity)));
            }
            sleep(Duration::from_millis(1)).await;
            assert_eq!(state.progress().unwrap().intensity, Intensity::default());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_older_workout_cannot_overwrite_a_newer_one_s_progress() {
        guard(async {
            let state = WorkoutState::default();
            let older = state.progress.next_workout();
            let newer = state.progress.next_workout();

            state.progress.publish(newer, progress(Phase::Running));
            state.progress.publish(older, progress(Phase::Finished));

            assert_eq!(state.progress(), Some(progress(Phase::Running)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_on_the_trainer_is_published() {
        guard(async {
            let (handle, _sink, events, _task, publisher) = followed(600);
            let mut progress = publisher.progress.subscribe();
            wait_for_phase(&mut progress, Phase::Running).await;

            events.send(TrainerEvent::PausedByUser).unwrap();

            let paused = wait_for_phase(&mut progress, Phase::Paused).await;
            assert_eq!(paused.target_power, None);
            drop(handle);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_runner_that_is_gone_is_published_as_stopped() {
        guard(async {
            let (handle, _sink, _events, task, publisher) = followed(600);
            let mut progress = publisher.progress.subscribe();
            wait_for_phase(&mut progress, Phase::Running).await;

            // Aborts the runner.
            drop(handle);

            wait_for_phase(&mut progress, Phase::Stopped).await;
            task.await.unwrap();
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_started_workout_is_recorded_until_it_ends() {
        guard(async {
            let journal = MemoryJournal::new();
            let (measurements, _) = broadcast::channel(16);
            let recorder = recorder_on(journal.clone(), measurements.clone());
            let state = selected(vec![steady(60)]).await;
            state.start(200, trainer(), &recorder).await.unwrap();
            sleep(Duration::from_secs(5)).await;
            let power = Measurement::Trainer(TrainerMeasurement {
                power_w: Some(98),
                ..TrainerMeasurement::default()
            });
            measurements.send(power).unwrap();
            sleep(Duration::from_secs(5)).await;

            state.stop().await.unwrap();
            assert_eq!(recorder.finished(Duration::from_secs(60)).await, []);

            let id = state_recording_id(&journal);
            let header = journal.header(&id).unwrap();
            assert_eq!((header.library_id, header.planned_id), (Some(3), Some(4)));
            assert_eq!(header.workout_name, "Steady");
            let record = journal.record(&id).unwrap();
            assert_eq!(record.end, RecordEnd::Stopped);
            assert_eq!(record.recording.ftp_w, 200);
            assert_eq!(record.recording.series.power_w.values(), [98]);
            assert_eq!(
                record.recording.series.target_power_w.values(),
                [Some(100), None]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_live_recording_is_there_while_the_workout_records() {
        guard(async {
            let state = selected(vec![steady(2)]).await;
            let mut progress = state.progress_changes();
            let recorder = recorder();
            assert_eq!(
                recorder.live_recording().await,
                None,
                "before the first workout"
            );

            state.start(200, trainer(), &recorder).await.unwrap();
            sleep(Duration::from_millis(500)).await;
            let live = recorder.live_recording().await.unwrap();
            assert_eq!(live.recording.workout.name, "Steady");
            assert_eq!(live.recording.series.target_power_w.values(), [Some(100)]);

            wait_for_phase(&mut progress, Phase::Finished).await;
            sleep(Duration::from_millis(1)).await;
            assert_eq!(recorder.live_recording().await, None, "after the end");
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_workout_that_ends_by_itself_is_recorded_as_finished() {
        guard(async {
            let journal = MemoryJournal::new();
            let recorder = recorder_on(journal.clone(), broadcast::channel(16).0);
            let state = selected(vec![steady(2)]).await;
            let mut progress = state.progress_changes();
            state.start(200, trainer(), &recorder).await.unwrap();

            wait_for_phase(&mut progress, Phase::Finished).await;
            assert_eq!(recorder.finished(Duration::from_secs(60)).await, []);

            let record = journal.record(&state_recording_id(&journal)).unwrap();
            assert_eq!(record.end, RecordEnd::Finished);
            assert_eq!(record.elapsed_ms, 2_000);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_record_the_journal_does_not_take_in_time_comes_back() {
        guard(async {
            let journal = MemoryJournal::new();
            journal.fail(true);
            let recorder = recorder_on(journal.clone(), broadcast::channel(16).0);
            let state = selected(vec![steady(60)]).await;
            state.start(200, trainer(), &recorder).await.unwrap();
            sleep(Duration::from_secs(5)).await;
            state.stop().await.unwrap();

            let unsaved = recorder.finished(Duration::from_secs(2)).await;

            assert_eq!(unsaved.len(), 1);
            assert_eq!(unsaved[0].header.workout_name, "Steady");
            assert_eq!(unsaved[0].record.end, RecordEnd::Stopped);
            assert_eq!(journal.recording_ids(), [], "never got through");
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_start_during_a_stop_waits_for_it_and_keeps_the_new_target() {
        guard(async {
            let state = selected(vec![steady(60)]).await;
            let sink = RecordingSink::new();
            state
                .start(200, trainer_on(&sink), &recorder())
                .await
                .unwrap();
            sleep(Duration::from_secs(5)).await;

            let recordings = recorder();
            // The stop takes the workout out first, then the start comes while it waits.
            let (stopped, started) = tokio::join!(
                state.stop(),
                state.start(200, trainer_on(&sink), &recordings)
            );
            stopped.unwrap();
            started.unwrap();
            sleep(Duration::from_secs(1)).await;

            assert_eq!(sink.last(), Some(Target::Power(100)));
            assert!(state.inner.lock().await.active().is_some());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_cancelled_stop_does_not_hold_up_the_next_start() {
        guard(async {
            let state = selected(vec![steady(60)]).await;
            state.start(200, trainer(), &recorder()).await.unwrap();
            let mut stop = Box::pin(state.stop());
            assert!(futures::poll!(stop.as_mut()).is_pending());
            drop(stop);

            let started = timeout(
                Duration::from_secs(1),
                state.start(200, trainer(), &recorder()),
            )
            .await;

            assert!(matches!(started, Ok(Ok(()))), "{started:?}");
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn starting_while_active_is_rejected() {
        guard(async {
            let state = selected(vec![steady(60)]).await;
            state.start(200, trainer(), &recorder()).await.unwrap();

            let result = state.start(200, trainer(), &recorder()).await;

            assert!(matches!(result, Err(WorkoutError::AlreadyRunning)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn starting_without_a_trainer_is_rejected() {
        guard(async {
            let state = selected(vec![steady(60)]).await;

            let result = state.start(200, None, &recorder()).await;

            assert!(matches!(result, Err(WorkoutError::NoTrainer)));
            assert!(state.inner.lock().await.running.is_none());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_missing_workout_is_reported_before_a_missing_trainer() {
        guard(async {
            let state = WorkoutState::default();

            let result = state.start(200, None, &recorder()).await;

            assert!(matches!(result, Err(WorkoutError::NoWorkoutSelected)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn commands_without_a_workout_are_rejected() {
        guard(async {
            let state = WorkoutState::default();

            assert!(matches!(
                state.send_command(Command::Pause).await,
                Err(WorkoutError::NotRunning)
            ));
            assert!(matches!(state.stop().await, Err(WorkoutError::NotRunning)));
            assert!(matches!(
                state.set_intensity(Intensity::Offset(5)).await,
                Err(WorkoutError::NotRunning)
            ));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_on_the_trainer_pauses_the_workout() {
        guard(async {
            let (handle, sink, events, _task, _publisher) = followed(600);
            sleep(Duration::from_secs(5)).await;

            events.send(TrainerEvent::PausedByUser).unwrap();
            sleep(Duration::from_millis(1)).await;

            assert_eq!(handle.status().borrow().phase, Phase::Paused);
            assert_eq!(sink.last(), Some(PAUSE_TARGET));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_resume_on_the_trainer_resumes_the_workout() {
        guard(async {
            let (handle, sink, events, _task, _publisher) = followed(600);
            events.send(TrainerEvent::PausedByUser).unwrap();
            sleep(Duration::from_secs(5)).await;

            events.send(TrainerEvent::ResumedByUser).unwrap();
            sleep(Duration::from_millis(1)).await;

            assert_eq!(handle.status().borrow().phase, Phase::Running);
            assert_eq!(sink.last(), Some(Target::Power(100)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_workout_waits_for_pedalling_and_pauses_when_it_stops() {
        guard(async {
            let state = selected(vec![steady(600)]).await;
            let measurements = broadcast::channel(16).0;
            let sink = RecordingSink::new();
            let recordings = recorder_on(MemoryJournal::new(), measurements.clone());
            state
                .start(200, trainer_on(&sink), &recordings)
                .await
                .unwrap();
            let mut progress = state.progress_changes();
            wait_for_phase(&mut progress, Phase::Running).await;

            measurements.send(pedalling(0.0)).unwrap();
            sleep(START_GRACE).await;
            measurements.send(pedalling(0.0)).unwrap();
            let waiting = wait_for_phase(&mut progress, Phase::Paused).await;
            assert!(waiting.waits_for_pedalling);
            assert!(waiting.waits_to_start);
            let waited = state.progress().unwrap().elapsed_ms;
            assert_eq!(waited, START_GRACE.as_millis() as u64, "the grace only");
            sleep(Duration::from_secs(10)).await;
            assert_eq!(state.progress().unwrap().elapsed_ms, waited);

            measurements.send(pedalling(90.0)).unwrap();
            let running = wait_for_phase(&mut progress, Phase::Running).await;
            assert!(!running.waits_for_pedalling);
            assert_eq!(sink.last(), Some(Target::Power(100)));

            for _ in 0..4 {
                sleep(Duration::from_secs(1)).await;
                measurements.send(pedalling(0.0)).unwrap();
            }
            let stopped = wait_for_phase(&mut progress, Phase::Paused).await;
            assert!(stopped.waits_for_pedalling);
            assert!(!stopped.waits_to_start);
            assert_eq!(sink.last(), Some(PAUSE_TARGET));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_rest_runs_on_without_pedalling_and_the_next_block_pauses() {
        guard(async {
            let rest = Block::SteadyState {
                duration_ms: 30_000,
                power: 0.0,
                cadence: None,
            };
            let state = selected(vec![steady(10), rest, steady(60)]).await;
            let measurements = broadcast::channel(16).0;
            let recordings = recorder_on(MemoryJournal::new(), measurements.clone());
            state.start(200, trainer(), &recordings).await.unwrap();
            let mut progress = state.progress_changes();
            wait_for_phase(&mut progress, Phase::Running).await;

            // Off the seconds, so no measurement falls on a block's start.
            sleep(Duration::from_millis(500)).await;
            for second in 0..42 {
                let rpm = if second < 9 { 90.0 } else { 0.0 };
                measurements.send(pedalling(rpm)).unwrap();
                sleep(Duration::from_secs(1)).await;
                assert_eq!(
                    state.progress().unwrap().phase,
                    Phase::Running,
                    "{second} s"
                );
            }

            for _ in 0..2 {
                measurements.send(pedalling(0.0)).unwrap();
                sleep(Duration::from_secs(1)).await;
            }
            let paused = state.progress().unwrap();
            assert_eq!(paused.phase, Phase::Paused);
            assert!(paused.waits_for_pedalling);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_per_workout_task_ends_after_a_stop() {
        guard(async {
            let (handle, _sink, _events, task, _publisher) = followed(600);

            handle.stop().await;

            timeout(Duration::from_secs(1), task)
                .await
                .expect("the task didn't end")
                .unwrap();
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn many_presses_never_block() {
        guard(async {
            let state = selected(vec![steady(600)]).await;
            state.start(200, trainer(), &recorder()).await.unwrap();
            let status = state.inner.lock().await.running.as_ref().unwrap().status();

            timeout(Duration::from_secs(1), async {
                for i in 0..100 {
                    let command = if i % 2 == 0 {
                        Command::Pause
                    } else {
                        Command::Resume
                    };
                    state.send_command(command).await.unwrap();
                }
            })
            .await
            .expect("a press blocked");
            sleep(Duration::from_millis(1)).await;
            assert_eq!(status.borrow().phase, Phase::Running);

            state.send_command(Command::Pause).await.unwrap();
            sleep(Duration::from_millis(1)).await;
            assert_eq!(status.borrow().phase, Phase::Paused);
        })
        .await;
    }

    /// The one recording the journal has.
    fn state_recording_id(journal: &MemoryJournal) -> fiets_workout::recorder::RecordingId {
        let ids = journal.recording_ids();
        assert_eq!(ids.len(), 1, "{ids:?}");
        ids[0].clone()
    }

    fn trainer() -> Option<WorkoutTrainer> {
        trainer_on(&RecordingSink::new())
    }

    fn trainer_on(sink: &Arc<RecordingSink>) -> Option<WorkoutTrainer> {
        Some(WorkoutTrainer {
            sink: sink.clone(),
            events: broadcast::channel(4).1,
        })
    }

    /**
     * A runner on a recording sink, followed by `follow_workout` with test-controlled events,
     * publishing to the returned publisher.
     */
    fn followed(
        duration_secs: u64,
    ) -> (
        WorkoutHandle,
        Arc<RecordingSink>,
        broadcast::Sender<TrainerEvent>,
        tokio::task::JoinHandle<()>,
        ProgressPublisher,
    ) {
        let sink = RecordingSink::new();
        let plan = WorkoutPlan::new(&[steady(duration_secs)], 200);
        let handle = WorkoutHandle::start(plan, sink.clone());
        let (events, events_rx) = broadcast::channel(4);
        let publisher = WorkoutState::default().progress;
        let task = tokio::spawn(follow_workout(
            handle.status(),
            Followed {
                rider: None,
                events: Some(events_rx),
                measurements: None,
            },
            handle.commands(),
            publisher.clone(),
            publisher.next_workout(),
        ));
        (handle, sink, events, task, publisher)
    }

    /**
     * Waits until the published progress is in `phase`, and returns it.
     */
    async fn wait_for_phase(
        progress: &mut watch::Receiver<Option<WorkoutProgress>>,
        phase: Phase,
    ) -> WorkoutProgress {
        let published = progress
            .wait_for(|progress| progress.as_ref().is_some_and(|p| p.phase == phase))
            .await
            .unwrap();
        published.clone().unwrap()
    }

    fn progress(phase: Phase) -> WorkoutProgress {
        WorkoutProgress {
            phase,
            elapsed_ms: 0,
            total_ms: 1_000,
            target_power: None,
            target_resistance: None,
            target_cadence: None,
            cue: None,
            ftp: 200,
            intensity: Intensity::Offset(10),
            step_offset: 0,
            erg_off: None,
            held: false,
            repeat_ms: 0,
            steps: None,
            waits_for_pedalling: false,
            waits_to_start: false,
        }
    }

    async fn selected(blocks: Vec<Block>) -> WorkoutState {
        let state = WorkoutState::default();
        state.select(selection(blocks)).await.unwrap();
        state
    }

    fn selection(blocks: Vec<Block>) -> Selection {
        Selection {
            library_id: Some(3),
            planned_id: Some(4),
            workout: Workout {
                name: "Steady".into(),
                blocks,
                cues: vec![],
            },
        }
    }

    /// Records into a `MemoryJournal`, without measurements.
    fn recorder() -> Recordings<MemoryJournal> {
        recorder_on(MemoryJournal::new(), broadcast::channel(16).0)
    }

    fn recorder_on(
        journal: Arc<MemoryJournal>,
        measurements: broadcast::Sender<Measurement>,
    ) -> Recordings<MemoryJournal> {
        Recordings::new(RecorderSetup {
            journal,
            measurements,
            errors: Arc::new(|_| {}),
            live_updates: mpsc::channel(64).0,
        })
    }

    fn pedalling(rpm: f32) -> Measurement {
        Measurement::Trainer(TrainerMeasurement {
            cadence_rpm: Some(rpm),
            ..TrainerMeasurement::default()
        })
    }

    fn steady(duration_secs: u64) -> Block {
        Block::SteadyState {
            duration_ms: duration_secs * 1_000,
            power: 0.5,
            cadence: None,
        }
    }

    /**
     * Fails a test that deadlocks instead of hanging the suite. Longer than any test workout,
     * since the workouts run on the same paused clock.
     */
    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(3_600), test)
            .await
            .expect("deadlock or hang");
    }
}
