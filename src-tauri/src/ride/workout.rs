use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use thiserror::Error;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::mpsc::{self, error::TrySendError};
use tokio::sync::{watch, Mutex};
use tokio::time::{timeout_at, Instant};
use velo_ftms::gatt::GattPeripheral;
use velo_workout::{
    intensity::Intensity,
    plan::WorkoutPlan,
    record::{Measurement, RecordingStart},
    recorder::{
        JournalErrors, LiveUpdate, RecorderInputs, RecordingJournal, RecordingSnapshot,
        UnsavedRecord, WorkoutRecorder,
    },
    runner::{Command, Phase, WorkoutEvent, WorkoutHandle, WorkoutStatus},
    target::{Target, TargetSink},
    workout_parser::Workout,
};

use super::measurement::unix_time_ms;
use super::trainer::{Trainer, TrainerEvent};

const LOGGER_TARGET: &str = "Workout";

/**
 * The selected workout and, once one is started, its runner and its progress. The lock is only
 * held for short state access, never while waiting for the runner or the trainer.
 */
pub struct WorkoutState {
    inner: Mutex<WorkoutStateInner>,
    progress: ProgressPublisher,
}

#[derive(Debug, Clone, Serialize, Error)]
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
    pub workout: Workout,
}

/**
 * How each workout is recorded: where the recording goes (the database's `WorkoutHistory` in
 * the app), the measurements to record, and where the journal's failures are reported.
 */
pub struct RecorderSetup<J: RecordingJournal> {
    pub journal: Arc<J>,
    pub measurements: broadcast::Sender<Measurement>,
    pub errors: JournalErrors<J::Error>,
    /** Where each recorder sends its live updates (`RecordingChannel` in the app) */
    pub live_updates: mpsc::Sender<LiveUpdate>,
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
 * A workout's progress, for the frontend (`get_workout_status`, WORKOUT_STATUS).
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutProgress {
    pub phase: Phase,
    /** Workout time, frozen while paused */
    pub elapsed_ms: u64,
    pub total_ms: u64,
    /** W. None while the trainer rides freely: a free ride, a pause, or the workout ended */
    pub target_power: Option<u16>,
    /** W, the FTP the workout was started with */
    pub ftp: u16,
    /** Applied to each power target, `target_power` included */
    pub intensity: Intensity,
}

#[derive(Default)]
struct WorkoutStateInner {
    selected: Option<Selection>,
    running: Option<WorkoutHandle>,
    /** Every workout's recorder until its record is in the journal, for `recordings_finished` */
    recorders: Vec<WorkoutRecorder>,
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
     * Starts the runner on the trainer (None if there is none), its recorder, and the
     * per-workout task that publishes its progress and follows the trainer's pauses. The
     * recorder listens before the runner starts, so it misses nothing; it never holds the
     * workout up.
     */
    pub async fn start<J: RecordingJournal>(
        &self,
        ftp: u16,
        trainer: Option<WorkoutTrainer>,
        recorder: &RecorderSetup<J>,
    ) -> Result<(), WorkoutError> {
        if ftp == 0 {
            return Err(WorkoutError::InvalidFtp);
        }

        let mut state = self.inner.lock().await;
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
        let plan = WorkoutPlan::new(&selection.workout.blocks, ftp);
        let (events, workout_events) = mpsc::unbounded_channel();
        let recording = recorder.start(selection, ftp, workout_events);
        state.recorders.retain(|recorder| !recorder.is_finished());
        state.recorders.push(recording);
        let handle = WorkoutHandle::start_observed(plan, trainer.sink, events);
        tokio::spawn(follow_workout(
            handle.status(),
            Some(trainer.events),
            handle.commands(),
            self.progress.clone(),
            self.progress.next_workout(),
        ));
        state.running = Some(handle);
        Ok(())
    }

    /**
     * Sends a command to the running workout without waiting. A full channel means the runner
     * has unprocessed commands already, so this one is dropped.
     */
    pub async fn send_command(&self, command: Command) -> Result<(), WorkoutError> {
        let commands = self
            .inner
            .lock()
            .await
            .active()
            .ok_or(WorkoutError::NotRunning)?
            .commands();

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
     * Stops the active workout and waits for its runner to end.
     */
    pub async fn stop(&self) -> Result<(), WorkoutError> {
        let handle = {
            let mut state = self.inner.lock().await;
            state.active().ok_or(WorkoutError::NotRunning)?;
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
     * The latest workout's recording so far, None once it has ended or before the first one.
     */
    pub async fn live_recording(&self) -> Option<RecordingSnapshot> {
        let snapshots = self.inner.lock().await.recorders.last()?.snapshots();
        snapshots.get().await
    }

    /**
     * Waits up to `limit` until every workout's record is in the journal. A workout that is
     * still running is recorded until it ends, so stop it first. Returns the records that
     * didn't make it in time (the recorder tries for as long as the journal fails), for a
     * `RecordFallback`. A recording that hasn't even ended has no record yet; the next start
     * recovers it from the journal.
     */
    pub async fn recordings_finished(&self, limit: Duration) -> Vec<UnsavedRecord> {
        let recorders = std::mem::take(&mut self.inner.lock().await.recorders);
        let deadline = Instant::now() + limit;
        let mut unsaved = vec![];
        for recorder in recorders {
            let record = recorder.unsaved();
            if timeout_at(deadline, recorder.finished()).await.is_err() {
                unsaved.extend(record.borrow().clone());
            }
        }
        unsaved
    }

    /**
     * Takes the workout out, whether it is still active or not.
     */
    pub async fn take_running(&self) -> Option<WorkoutHandle> {
        self.inner.lock().await.running.take()
    }

    /**
     * Makes `handle` the running workout, for tests of code that stops it.
     */
    #[cfg(test)]
    pub async fn set_running(&self, handle: WorkoutHandle) {
        self.inner.lock().await.running = Some(handle);
    }
}

impl<J: RecordingJournal> RecorderSetup<J> {
    /**
     * Starts recording `selection` at `ftp` from now on, with the runner's events.
     */
    fn start(
        &self,
        selection: Selection,
        ftp: u16,
        workout_events: mpsc::UnboundedReceiver<WorkoutEvent>,
    ) -> WorkoutRecorder {
        let start = RecordingStart {
            workout: selection.workout,
            ftp_w: ftp,
            started_at: i64::try_from(unix_time_ms()).unwrap_or(i64::MAX),
        };
        let inputs = RecorderInputs {
            workout_events,
            measurements: self.measurements.subscribe(),
            live_updates: Some(self.live_updates.clone()),
        };
        WorkoutRecorder::start(
            Arc::clone(&self.journal),
            start,
            selection.library_id,
            inputs,
            Arc::clone(&self.errors),
        )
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
        }
        self.running.as_mut()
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
                Some(Target::Free) | None => None,
            },
            ftp: status.ftp,
            intensity: status.intensity,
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
 * - Pauses and resumes the workout when the rider does that on the trainer.
 *
 * Ends on a terminal phase, or when the runner is gone, which is published as stopped.
 */
async fn follow_workout(
    mut status: watch::Receiver<WorkoutStatus>,
    mut events: Option<broadcast::Receiver<TrainerEvent>>,
    commands: mpsc::Sender<Command>,
    progress: ProgressPublisher,
    workout: u64,
) {
    loop {
        let current = WorkoutProgress::from(&*status.borrow_and_update());
        let phase = current.phase;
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
                progress.publish(workout, stopped);
                return;
            },
            event = next_event(&mut events) => match event {
                Ok(TrainerEvent::PausedByUser) => forward(&commands, Command::Pause),
                Ok(TrainerEvent::ResumedByUser) => forward(&commands, Command::Resume),
                Err(RecvError::Lagged(missed)) => {
                    log::warn!(target: &LOGGER_TARGET, "Missed {missed} trainer events");
                }
                // The trainer is gone. Keep watching the status.
                Err(RecvError::Closed) => events = None,
            },
        }
    }
}

/**
 * The next trainer event. Never ready without a receiver.
 */
async fn next_event(
    events: &mut Option<broadcast::Receiver<TrainerEvent>>,
) -> Result<TrainerEvent, RecvError> {
    match events {
        Some(events) => events.recv().await,
        None => std::future::pending().await,
    }
}

fn forward(commands: &mpsc::Sender<Command>, command: Command) {
    log::info!(target: &LOGGER_TARGET, "{command:?} from the trainer");
    if let Err(TrySendError::Full(command)) = commands.try_send(command) {
        log::warn!(target: &LOGGER_TARGET, "Dropping {command:?}, the runner is busy");
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::{sleep, timeout};
    use velo_workout::{
        record::{RecordEnd, TrainerMeasurement},
        runner::PAUSE_TARGET,
        target::Target,
        testing::{MemoryJournal, RecordingSink},
        workout_parser::Block,
    };

    use super::*;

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

    #[test]
    fn progress_serializes_camel_case() {
        let json = serde_json::to_value(progress(Phase::Paused)).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "phase": "paused",
                "elapsedMs": 0,
                "totalMs": 1_000,
                "targetPower": null,
                "ftp": 200,
                "intensity": { "kind": "offset", "value": 10 },
            })
        );
    }

    #[test]
    fn an_intensity_reads_the_frontend_s_shape() {
        let read = |json| serde_json::from_value::<Intensity>(json).unwrap();

        assert_eq!(
            read(serde_json::json!({ "kind": "percent", "value": 104 })),
            Intensity::Percent(104)
        );
        assert_eq!(
            read(serde_json::json!({ "kind": "offset", "value": -5 })),
            Intensity::Offset(-5)
        );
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
            assert_eq!(state.recordings_finished(Duration::from_secs(60)).await, []);

            let id = state_recording_id(&journal);
            let header = journal.header(&id).unwrap();
            assert_eq!(header.library_id, Some(3));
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
            assert_eq!(
                state.live_recording().await,
                None,
                "before the first workout"
            );

            state.start(200, trainer(), &recorder()).await.unwrap();
            sleep(Duration::from_millis(500)).await;
            let live = state.live_recording().await.unwrap();
            assert_eq!(live.recording.workout.name, "Steady");
            assert_eq!(live.recording.series.target_power_w.values(), [Some(100)]);

            wait_for_phase(&mut progress, Phase::Finished).await;
            sleep(Duration::from_millis(1)).await;
            assert_eq!(state.live_recording().await, None, "after the end");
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
            assert_eq!(state.recordings_finished(Duration::from_secs(60)).await, []);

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

            let unsaved = state.recordings_finished(Duration::from_secs(2)).await;

            assert_eq!(unsaved.len(), 1);
            assert_eq!(unsaved[0].header.workout_name, "Steady");
            assert_eq!(unsaved[0].record.end, RecordEnd::Stopped);
            assert_eq!(journal.recording_ids(), [], "never got through");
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
    fn state_recording_id(journal: &MemoryJournal) -> velo_workout::recorder::RecordingId {
        let ids = journal.recording_ids();
        assert_eq!(ids.len(), 1, "{ids:?}");
        ids[0].clone()
    }

    fn trainer() -> Option<WorkoutTrainer> {
        Some(WorkoutTrainer {
            sink: RecordingSink::new(),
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
            Some(events_rx),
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
            ftp: 200,
            intensity: Intensity::Offset(10),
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
            workout: Workout {
                name: "Steady".into(),
                blocks,
            },
        }
    }

    /// Records into a `MemoryJournal`, without measurements.
    fn recorder() -> RecorderSetup<MemoryJournal> {
        recorder_on(MemoryJournal::new(), broadcast::channel(16).0)
    }

    fn recorder_on(
        journal: Arc<MemoryJournal>,
        measurements: broadcast::Sender<Measurement>,
    ) -> RecorderSetup<MemoryJournal> {
        RecorderSetup {
            journal,
            measurements,
            errors: Arc::new(|_| {}),
            live_updates: mpsc::channel(64).0,
        }
    }

    fn steady(duration_secs: u64) -> Block {
        Block::SteadyState {
            duration_ms: duration_secs * 1_000,
            power: 0.5,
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
