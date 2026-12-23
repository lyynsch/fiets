//! Records a workout while it runs: collects the trainer's and the heart rate monitor's
//! measurements and the runner's events, and hands them to a `RecordingJournal` (the database
//! in the app) about once a second. A workout never waits for the journal: while it fails,
//! the recorder keeps everything in memory and tries again, less often the longer it fails.
//! It keeps every event until the end, so a journal that lost the recording (its database
//! was set aside) gets it again from the start.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{interval, sleep_until, Instant, MissedTickBehavior};
use uuid::Uuid;

use crate::record::{
    Measurement, RecordBuilder, RecordEnd, Recording, RecordingEvent, RecordingStart, StampedEvent,
    WorkoutRecord,
};
use crate::runner::WorkoutEvent;

const LOGGER_TARGET: &str = "Recorder";

/** How often the recorder hands what it collected to the journal */
pub const FLUSH_INTERVAL: Duration = Duration::from_secs(1);
/** Snapshot requests waiting for the recorder; more wait for room */
const SNAPSHOT_REQUESTS: usize = 4;
/** The wait after a failed journal call. It doubles with each failure in a row. */
const RETRY_DELAY: Duration = Duration::from_secs(1);
/**
 * The longest wait between journal calls that keep failing, and the wait after a failure that
 * calling again soon can't fix (`JournalError::is_transient`)
 */
const MAX_RETRY_DELAY: Duration = Duration::from_secs(60);

/**
 * Where a recording is kept while it grows, and its record once it is finished. Every call may
 * be repeated with the same arguments (the recorder does when one fails) without duplicating
 * anything: a call that failed may still have gone through.
 */
pub trait RecordingJournal: Send + Sync + 'static {
    type Error: JournalError;

    /** Files a new recording, before its first events. */
    fn begin(&self, header: &JournalHeader)
        -> impl Future<Output = Result<(), Self::Error>> + Send;

    /** Adds events, in `seq` order. An event with a `seq` the journal has is skipped. */
    fn append(
        &self,
        recording_id: &RecordingId,
        events: &[StampedEvent],
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /** Keeps the finished record in place of the recording's events. */
    fn finish(
        &self,
        recording_id: &RecordingId,
        record: &WorkoutRecord,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/**
 * Why a `RecordingJournal` call failed, and whether calling again soon may help.
 */
pub trait JournalError: std::error::Error + Send + 'static {
    /**
     * Whether the same call may succeed soon without anyone stepping in, as on a busy or
     * failing disk. The recorder waits the longest before it repeats a call that failed for
     * another reason (a database from a newer Fiets, say), in case someone fixes the cause.
     */
    fn is_transient(&self) -> bool;

    /**
     * Whether the journal has no recording by this id (any more): its database was set aside
     * as damaged, and a new one took its place. `begin` files it again, after which the
     * recorder sends every event from the start once more.
     */
    fn is_recording_missing(&self) -> bool {
        false
    }
}

/**
 * Where a record goes when the journal still can't take it as the app exits, so the next start
 * can recover it. Synchronous: it runs on the way out, with no time to retry.
 */
pub trait RecordFallback {
    type Error: std::error::Error;

    fn keep(&self, unsaved: &UnsavedRecord) -> Result<(), Self::Error>;
}

/** Where the recorder reports a journal that fails, the first time of each streak */
pub type JournalErrors<E> = Arc<dyn Fn(E) + Send + Sync>;

/**
 * Identifies a recording across retries and app runs: a random UUID.
 */
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RecordingId(String);

/**
 * What the journal files a recording under, before any of its events.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct JournalHeader {
    pub recording_id: RecordingId,
    /** The library workout it was started from, if any, as the app identifies it */
    pub library_id: Option<i64>,
    /** The plan it was ridden for, if any, as the app identifies it */
    pub planned_id: Option<i64>,
    /** The name as ridden, for the log. The journal names it after its library workout. */
    pub workout_name: String,
    /** Unix ms */
    pub started_at: i64,
}

/**
 * What a recording was started from, as the app identifies it: the library workout and the
 * plan, if any.
 */
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecordingLinks {
    pub library_id: Option<i64>,
    pub planned_id: Option<i64>,
}

/**
 * A finished record the journal hasn't taken yet, with what it is filed under.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct UnsavedRecord {
    pub header: JournalHeader,
    pub record: WorkoutRecord,
}

/**
 * What the recorder listens to. It subscribes before the runner starts, so it misses nothing.
 */
pub struct RecorderInputs {
    /** The runner's (`WorkoutHandle::start_observed`). Its end, or its closing, ends the recording. */
    pub workout_events: mpsc::UnboundedReceiver<WorkoutEvent>,
    pub measurements: broadcast::Receiver<Measurement>,
    /**
     * Where each collected event goes right away, for the live chart. Never waited for: when
     * it is full the update is dropped, and the reader notices the gap in `seq`.
     */
    pub live_updates: Option<mpsc::Sender<LiveUpdate>>,
}

/**
 * One collected event as it happened, sent before (and regardless of) any flush to the
 * journal. `seq` and `t_ms` are the event's; `workout_ms` is its workout time
 * (`Recording::workout_ms`).
 */
#[derive(Debug, Clone, PartialEq)]
pub struct LiveUpdate {
    pub recording_id: RecordingId,
    pub seq: u64,
    pub t_ms: u64,
    pub workout_ms: u64,
    pub event: RecordingEvent,
}

/**
 * The recording so far, and the `seq` of the last event in it: the updates after it follow
 * on without a gap or a double.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct RecordingSnapshot {
    pub recording_id: RecordingId,
    pub last_seq: u64,
    pub recording: Recording,
}

/**
 * Asks a recorder for its `RecordingSnapshot`. Cheap to clone, so it can be taken out under a
 * lock and asked after releasing it.
 */
#[derive(Debug, Clone)]
pub struct Snapshots {
    requests: mpsc::Sender<oneshot::Sender<RecordingSnapshot>>,
}

/**
 * A running recorder. Dropping it doesn't stop it: the recording ends with the workout, and
 * `finished` waits for that.
 */
#[derive(Debug)]
pub struct WorkoutRecorder {
    recording_id: RecordingId,
    task: JoinHandle<()>,
    snapshots: Snapshots,
    unsaved: watch::Receiver<Option<UnsavedRecord>>,
}

impl RecordingId {
    pub fn random() -> RecordingId {
        RecordingId(Uuid::new_v4().to_string())
    }

    /** A recording id as the journal stored it, or as the frontend got it from there. */
    pub fn from_stored(id: String) -> RecordingId {
        RecordingId(id)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl WorkoutRecorder {
    /**
     * Starts recording `start` under a new id, from now on.
     */
    pub fn start<J: RecordingJournal>(
        journal: Arc<J>,
        start: RecordingStart,
        links: RecordingLinks,
        inputs: RecorderInputs,
        errors: JournalErrors<J::Error>,
    ) -> WorkoutRecorder {
        let header = JournalHeader {
            recording_id: RecordingId::random(),
            library_id: links.library_id,
            planned_id: links.planned_id,
            workout_name: start.workout.name.clone(),
            started_at: start.started_at,
        };
        let recording_id = header.recording_id.clone();
        let (snapshot_requests, snapshot_requests_rx) = mpsc::channel(SNAPSHOT_REQUESTS);
        let (unsaved_tx, unsaved) = watch::channel(None);
        let recorder = Recorder {
            journal,
            header,
            errors,
            clock: Instant::now(),
            builder: RecordBuilder::new(start.clone()),
            events: vec![],
            flushed: 0,
            next_seq: 0,
            begun: false,
            failures: 0,
            next_call_at: Instant::now(),
            live_updates: inputs.live_updates.clone(),
            unsaved: unsaved_tx,
        };
        let task = tokio::spawn(recorder.run(start, inputs, snapshot_requests_rx));
        WorkoutRecorder {
            recording_id,
            task,
            snapshots: Snapshots {
                requests: snapshot_requests,
            },
            unsaved,
        }
    }

    pub fn recording_id(&self) -> &RecordingId {
        &self.recording_id
    }

    pub fn snapshots(&self) -> Snapshots {
        self.snapshots.clone()
    }

    /**
     * The record from the workout's end until the journal has it, for a `RecordFallback` when
     * the app exits before that. None while it records and once it is saved.
     */
    pub fn unsaved(&self) -> watch::Receiver<Option<UnsavedRecord>> {
        self.unsaved.clone()
    }

    pub fn is_finished(&self) -> bool {
        self.task.is_finished()
    }

    /**
     * Waits until the record is in the journal, which takes as long as the journal fails.
     */
    pub async fn finished(self) {
        if let Err(e) = self.task.await {
            log::error!(target: LOGGER_TARGET, "The recorder ended unexpectedly: {e}");
        }
    }
}

impl Snapshots {
    /**
     * The recording so far, None once the workout has ended (the recorder may still be
     * saving the record then).
     */
    pub async fn get(&self) -> Option<RecordingSnapshot> {
        let (reply, snapshot) = oneshot::channel();
        self.requests.send(reply).await.ok()?;
        snapshot.await.ok()
    }
}

type InFlight<E> = Pin<Box<dyn Future<Output = Synced<E>> + Send>>;

/** What a journal call that ran in the background did */
enum Synced<E> {
    Begun(Result<(), E>),
    /** How many of the pending events were sent */
    Appended(usize, Result<(), E>),
}

struct Recorder<J: RecordingJournal> {
    journal: Arc<J>,
    header: JournalHeader,
    errors: JournalErrors<J::Error>,
    clock: Instant,
    builder: RecordBuilder,
    /** Every event collected, in `seq` order */
    events: Vec<StampedEvent>,
    /** How many of `events` the journal has; the rest are pending */
    flushed: usize,
    next_seq: u64,
    begun: bool,
    /** Journal calls that failed in a row. Only the first of them is reported. */
    failures: u32,
    /** When the journal may be called next: after a failure, once the wait is over */
    next_call_at: Instant,
    live_updates: Option<mpsc::Sender<LiveUpdate>>,
    /** The record while `finish` hands it to the journal */
    unsaved: watch::Sender<Option<UnsavedRecord>>,
}

impl<J: RecordingJournal> Recorder<J> {
    /**
     * Collects until the workout ends. Meanwhile a single journal call runs beside the
     * collecting, so a slow journal never holds the measurements up. Then finishes the record.
     */
    async fn run(
        mut self,
        start: RecordingStart,
        inputs: RecorderInputs,
        mut snapshot_requests: mpsc::Receiver<oneshot::Sender<RecordingSnapshot>>,
    ) {
        let RecorderInputs {
            mut workout_events,
            mut measurements,
            live_updates: _,
        } = inputs;
        self.collect(0, RecordingEvent::Started(start));
        let mut ticks = interval(FLUSH_INTERVAL);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut in_flight: Option<InFlight<J::Error>> = None;
        let mut flush_now = true;
        let mut measurements_open = true;

        let (end, elapsed_ms) = loop {
            // After a failure, a later tick sends what waits once `next_call_at` has passed.
            if in_flight.is_none() && flush_now && Instant::now() >= self.next_call_at {
                in_flight = self.next_sync();
                flush_now = false;
            }
            tokio::select! {
                event = workout_events.recv() => {
                    let t_ms = self.now_ms();
                    let Some(event) = event else {
                        log::warn!(target: LOGGER_TARGET, "The runner went away without an end");
                        break (RecordEnd::Stopped, t_ms);
                    };
                    self.collect(t_ms, RecordingEvent::Workout(event));
                    match event {
                        WorkoutEvent::Ended(phase) => break (RecordEnd::from(phase), t_ms),
                        WorkoutEvent::Paused
                        | WorkoutEvent::Resumed
                        | WorkoutEvent::IntensityChanged(_)
                        | WorkoutEvent::Skipped { .. }
                        | WorkoutEvent::StepChanged { .. } => flush_now = true,
                        WorkoutEvent::TargetChanged(_) => {}
                    }
                }
                measurement = measurements.recv(), if measurements_open => match measurement {
                    Ok(measurement) => {
                        let t_ms = self.now_ms();
                        self.collect(t_ms, RecordingEvent::Measurement(measurement));
                    }
                    Err(broadcast::error::RecvError::Lagged(missed)) => {
                        log::warn!(target: LOGGER_TARGET, "Missed {missed} measurements");
                    }
                    Err(broadcast::error::RecvError::Closed) => measurements_open = false,
                },
                Some(reply) = snapshot_requests.recv() => {
                    // The asker may have stopped waiting.
                    let _ = reply.send(self.snapshot());
                }
                _ = ticks.tick() => flush_now = true,
                synced = poll(&mut in_flight) => {
                    in_flight = None;
                    flush_now |= self.synced(synced);
                }
            }
        };

        // Asking now, and asking while the record is saved, gets None: the workout is over.
        drop(snapshot_requests);
        // Unsaved before anything waits for the journal: a call still running may take as long
        // as the database keeps failing, and the app may exit meanwhile.
        let record = self.builder.clone().finish(end, elapsed_ms);
        self.unsaved.send_replace(Some(UnsavedRecord {
            header: self.header.clone(),
            record: record.clone(),
        }));
        if let Some(sync) = in_flight {
            self.synced(sync.await);
        }
        self.finish(&record).await;
        self.unsaved.send_replace(None);
    }

    /**
     * Stamps the event with the next `seq` and keeps it for the journal and in the recording.
     */
    fn collect(&mut self, t_ms: u64, event: RecordingEvent) {
        self.builder.apply(t_ms, &event);
        let seq = self.next_seq;
        self.next_seq += 1;
        self.send_live(seq, t_ms, &event);
        self.events.push(StampedEvent { seq, t_ms, event });
    }

    /**
     * Sends the event as a live update without waiting. A full channel drops it.
     */
    fn send_live(&self, seq: u64, t_ms: u64, event: &RecordingEvent) {
        let Some(live_updates) = &self.live_updates else {
            return;
        };
        let update = LiveUpdate {
            recording_id: self.header.recording_id.clone(),
            seq,
            t_ms,
            workout_ms: self.builder.recording().workout_ms(t_ms),
            event: event.clone(),
        };
        if let Err(mpsc::error::TrySendError::Full(_)) = live_updates.try_send(update) {
            log::debug!(target: LOGGER_TARGET, "Dropped live update {seq}, the channel is full");
        }
    }

    fn snapshot(&self) -> RecordingSnapshot {
        RecordingSnapshot {
            recording_id: self.header.recording_id.clone(),
            last_seq: self.next_seq.saturating_sub(1),
            recording: self.builder.recording().clone(),
        }
    }

    /**
     * The journal call to run next: `begin` until it succeeded, then `append` of everything
     * the journal doesn't have yet. None when there is nothing to send.
     */
    fn next_sync(&self) -> Option<InFlight<J::Error>> {
        let journal = Arc::clone(&self.journal);
        if !self.begun {
            let header = self.header.clone();
            return Some(Box::pin(async move {
                Synced::Begun(journal.begin(&header).await)
            }));
        }
        let pending = self.events.get(self.flushed..).unwrap_or_default();
        if pending.is_empty() {
            return None;
        }
        let recording_id = self.header.recording_id.clone();
        let events = pending.to_vec();
        Some(Box::pin(async move {
            let result = journal.append(&recording_id, &events).await;
            Synced::Appended(events.len(), result)
        }))
    }

    /**
     * Takes a journal call's result in. Returns whether to send more right away: after a
     * `begin`, the events collected meanwhile.
     */
    fn synced(&mut self, synced: Synced<J::Error>) -> bool {
        match synced {
            Synced::Begun(result) => {
                let begun = self.succeeded(result);
                self.begun |= begun;
                begun
            }
            Synced::Appended(sent, result) => {
                if self.succeeded(result) {
                    self.flushed = (self.flushed + sent).min(self.events.len());
                }
                false
            }
        }
    }

    /**
     * Hands the record to the journal, filing the recording first if `begin` never got
     * through. Tries right away, then until it succeeds, waiting longer after each failure in
     * a row: the record exists only here until then.
     */
    async fn finish(&mut self, record: &WorkoutRecord) {
        loop {
            if !self.begun {
                let result = self.journal.begin(&self.header).await;
                self.begun = self.succeeded(result);
            }
            if self.begun {
                let result = self.journal.finish(&self.header.recording_id, record).await;
                if self.succeeded(result) {
                    log::info!(target: LOGGER_TARGET, "Recorded {:?}", self.header.workout_name);
                    return;
                }
            }
            sleep_until(self.next_call_at).await;
        }
    }

    /**
     * Whether the journal call succeeded. After a failure the next call waits (`retry_delay`).
     * Only the first failure of a streak is reported, and logged above debug level; the data
     * stays here either way. A journal that lost the recording gets it filed again, with every
     * event, after a short wait; that isn't reported, the database said why it was set aside.
     */
    fn succeeded(&mut self, result: Result<(), J::Error>) -> bool {
        if let Err(e) = &result {
            if e.is_recording_missing() {
                let delay = retry_delay(self.failures, true);
                log::warn!(target: LOGGER_TARGET, "The journal lost the recording, filing it again in {delay:?}: {e}");
                self.begun = false;
                self.flushed = 0;
                self.next_call_at = Instant::now() + delay;
                self.failures = self.failures.saturating_add(1);
                return false;
            }
        }
        match result {
            Ok(()) => {
                if self.failures > 0 {
                    log::info!(target: LOGGER_TARGET, "The journal works again");
                }
                self.failures = 0;
                self.next_call_at = Instant::now();
                true
            }
            Err(e) => {
                let transient = e.is_transient();
                let delay = retry_delay(self.failures, transient);
                self.next_call_at = Instant::now() + delay;
                self.failures = self.failures.saturating_add(1);
                if self.failures > 1 {
                    log::debug!(target: LOGGER_TARGET, "The journal failed again, next try in {delay:?}: {e}");
                    return false;
                }
                if transient {
                    log::warn!(target: LOGGER_TARGET, "The journal failed, next try in {delay:?}: {e}");
                } else {
                    log::error!(target: LOGGER_TARGET, "The journal failed, and trying again soon can't fix it. Keeping the recording, next try in {delay:?}: {e}");
                }
                (self.errors)(e);
                false
            }
        }
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.clock.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/** The running journal call's result, never while none runs. */
async fn poll<E>(in_flight: &mut Option<InFlight<E>>) -> Synced<E> {
    match in_flight {
        Some(sync) => sync.await,
        None => std::future::pending().await,
    }
}

/**
 * The wait after a failed journal call that had `earlier` failures in a row before it:
 * `RETRY_DELAY`, doubled for each earlier one, at most `MAX_RETRY_DELAY`. A failure that
 * calling again soon can't fix waits the longest right away; someone may still fix its cause.
 */
fn retry_delay(earlier: u32, transient: bool) -> Duration {
    if !transient {
        return MAX_RETRY_DELAY;
    }
    RETRY_DELAY
        .saturating_mul(2_u32.saturating_pow(earlier))
        .min(MAX_RETRY_DELAY)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tokio::time::{sleep, timeout};

    use super::*;
    use crate::intensity::Intensity;
    use crate::plan::WorkoutPlan;
    use crate::record::{Pause, TrainerMeasurement};
    use crate::runner::{Phase, WorkoutHandle};
    use crate::target::Target;
    use crate::testing::{JournalCall, JournalFailure, MemoryJournal, RecordingSink};
    use crate::workout_parser::{Block, Workout};

    #[tokio::test(start_paused = true)]
    async fn records_the_measurements_and_the_workout_events() {
        guard(async {
            let mut test = TestRecorder::start(MemoryJournal::new());

            test.measure(power(200)).await;
            test.event(WorkoutEvent::TargetChanged(Target::Power(200)))
                .await;
            test.wait(500).await;
            test.measure(Measurement::HeartRate(Some(140))).await;
            test.wait(500).await;
            test.event(WorkoutEvent::Paused).await;
            test.wait(2_000).await;
            test.event(WorkoutEvent::Resumed).await;
            test.event(WorkoutEvent::IntensityChanged(Intensity::Offset(10)))
                .await;
            test.wait(1_000).await;
            test.event(WorkoutEvent::Ended(Phase::Finished)).await;
            let (journal, id) = test.finished().await;

            let record = journal.record(&id).unwrap();
            let recording = &record.recording;
            assert_eq!(record.end, RecordEnd::Finished);
            assert_eq!(record.elapsed_ms, 4_000);
            assert_eq!(record.paused_ms, 2_000);
            assert_eq!(recording.workout.name, "Short");
            assert_eq!(recording.ftp_w, 200);
            assert_eq!(recording.started_at, STARTED_AT);
            assert_eq!(recording.series.power_w.t_ms(), [0]);
            assert_eq!(recording.series.heart_rate_bpm.values(), [Some(140)]);
            assert_eq!(recording.series.heart_rate_bpm.t_ms(), [500]);
            assert_eq!(recording.series.target_power_w.values(), [Some(200)]);
            assert_eq!(
                recording.pauses,
                [Pause {
                    start_ms: 1_000,
                    end_ms: Some(3_000)
                }]
            );
            assert_eq!(recording.intensities[1].at_ms, 3_000);
            assert!(journal.events(&id).is_empty(), "replaced by the record");
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn files_the_recording_and_flushes_about_every_second() {
        guard(async {
            let mut test = TestRecorder::start(MemoryJournal::new());
            settle().await;
            assert_eq!(test.journal.calls().first(), Some(&JournalCall::Begin));

            // Between the flushes, so none is at the same instant as a flush.
            test.wait(250).await;
            for _ in 0..5 {
                test.measure(power(200)).await;
                test.wait(500).await;
            }

            // The start right after `begin`, then each second what came in since: at 250 and
            // 750 ms, at 1250 and 1750 ms. The one at 2250 ms waits for the flush at 3 s.
            assert_eq!(
                test.journal.appends(),
                vec![vec![0], vec![1, 2], vec![3, 4]]
            );
            assert_eq!(test.journal.events(&test.id).len(), 5);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_is_flushed_right_away() {
        guard(async {
            let mut test = TestRecorder::start(MemoryJournal::new());
            test.wait(1_200).await;
            let before = test.journal.appends().len();

            test.event(WorkoutEvent::Paused).await;

            let appends = test.journal.appends();
            assert_eq!(appends.len(), before + 1);
            assert_eq!(appends.last(), Some(&vec![1]));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_failing_journal_gets_the_same_events_again_and_is_reported_once() {
        guard(async {
            let journal = MemoryJournal::new();
            journal.fail(true);
            let reported = Arc::new(Mutex::new(0));
            let mut test = TestRecorder::start_reporting(journal.clone(), reported.clone());

            test.measure(power(100)).await;
            test.wait(2_500).await;
            journal.fail(false);
            test.wait(1_000).await;
            test.measure(power(110)).await;
            test.event(WorkoutEvent::Ended(Phase::Stopped)).await;
            let (journal, id) = test.finished().await;

            assert_eq!(*reported.lock().unwrap(), 1, "one failure streak");
            let begins = journal
                .calls()
                .iter()
                .filter(|call| **call == JournalCall::Begin)
                .count();
            assert!(begins >= 3, "begin was tried again: {:?}", journal.calls());
            assert_eq!(journal.appends().first(), Some(&vec![0, 1]), "nothing lost");
            let record = journal.record(&id).unwrap();
            assert_eq!(record.recording.series.power_w.values(), [100, 110]);
            assert_eq!(record.end, RecordEnd::Stopped);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_append_is_sent_again_with_the_same_sequence_numbers() {
        guard(async {
            let journal = MemoryJournal::new();
            let mut test = TestRecorder::start(journal.clone());
            test.wait(100).await;
            journal.fail(true);

            test.measure(power(100)).await;
            test.wait(1_000).await;
            test.measure(power(110)).await;
            test.wait(1_000).await;
            journal.fail(false);
            // The failures at 1 and 2 s put the next try at 4 s.
            test.wait(2_000).await;

            let appends = journal.appends();
            assert_eq!(
                appends[1..],
                [vec![1], vec![1, 2], vec![1, 2]],
                "{appends:?}"
            );
            assert_eq!(seqs(&journal.events(&test.id)), [0, 1, 2]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_journal_that_keeps_failing_is_called_less_and_less_often() {
        guard(async {
            let journal = MemoryJournal::new();
            journal.fail(true);
            let mut test = TestRecorder::start(journal.clone());

            // Tried at 0, 1, 3, 7, 15, 31 and 63 s, then once a minute.
            test.wait(120_000).await;
            assert_eq!(journal.calls().len(), 7, "{:?}", journal.calls());
            test.wait(60_000).await;
            assert_eq!(journal.calls().len(), 8);

            // At the end once more, then a minute later again.
            test.event(WorkoutEvent::Ended(Phase::Stopped)).await;
            assert_eq!(journal.calls().len(), 9);
            test.wait(59_000).await;
            assert_eq!(journal.calls().len(), 9);
            test.wait(2_000).await;
            assert_eq!(journal.calls().len(), 10);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_journal_that_fails_for_good_is_tried_once_a_minute_and_reported_once() {
        guard(async {
            let journal = MemoryJournal::new();
            journal.fail_for_good(true);
            let reported = Arc::new(Mutex::new(0));
            let mut test = TestRecorder::start_reporting(journal.clone(), reported.clone());
            test.measure(power(100)).await;

            test.wait(59_500).await;
            assert_eq!(journal.calls(), [JournalCall::Begin]);
            test.wait(61_000).await;
            assert_eq!(journal.calls().len(), 3, "at 0, 60 and 120 s");
            assert_eq!(*reported.lock().unwrap(), 1);

            // Someone fixed the cause (moved a foreign file away, say).
            journal.fail_for_good(false);
            test.event(WorkoutEvent::Ended(Phase::Stopped)).await;
            let (journal, id) = test.finished().await;
            let record = journal.record(&id).unwrap();
            assert_eq!(record.recording.series.power_w.values(), [100]);
        })
        .await;
    }

    #[test]
    fn the_wait_after_a_failure_doubles_up_to_a_minute() {
        let waits: Vec<u64> = (0..8)
            .map(|earlier| retry_delay(earlier, true).as_secs())
            .collect();

        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(
            retry_delay(0, false),
            MAX_RETRY_DELAY,
            "for good: the longest"
        );
        assert_eq!(retry_delay(u32::MAX, true), MAX_RETRY_DELAY);
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_journal_doesnt_hold_the_measurements_up() {
        guard(async {
            let journal = MemoryJournal::new();
            journal.stall(true);
            // Smaller than the measurements sent while the journal stalls.
            let mut test = TestRecorder::start_with_capacity(journal.clone(), 4);

            for watts in 0..50 {
                test.measure(power(watts)).await;
                test.wait(100).await;
            }
            journal.stall(false);
            test.event(WorkoutEvent::Ended(Phase::Finished)).await;
            let (journal, id) = test.finished().await;

            let record = journal.record(&id).unwrap();
            let expected: Vec<i16> = (0..50).collect();
            assert_eq!(record.recording.series.power_w.values(), expected);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_recording_ends_as_stopped_when_the_runner_goes_away() {
        guard(async {
            let mut test = TestRecorder::start(MemoryJournal::new());
            test.measure(power(150)).await;
            test.wait(2_000).await;

            test.workout_events.take();
            let (journal, id) = test.finished().await;

            let record = journal.record(&id).unwrap();
            assert_eq!(record.end, RecordEnd::Stopped);
            assert_eq!(record.elapsed_ms, 2_000);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_workout_stopped_right_away_is_kept_without_measurements() {
        guard(async {
            let mut test = TestRecorder::start(MemoryJournal::new());

            test.event(WorkoutEvent::Ended(Phase::Stopped)).await;
            let (journal, id) = test.finished().await;

            let record = journal.record(&id).unwrap();
            assert_eq!(record.end, RecordEnd::Stopped);
            assert_eq!(record.elapsed_ms, 0);
            assert!(record.recording.series.power_w.is_empty());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_missing_value_adds_no_point() {
        guard(async {
            let mut test = TestRecorder::start(MemoryJournal::new());

            test.measure(Measurement::Trainer(TrainerMeasurement {
                power_w: None,
                cadence_rpm: Some(85.5),
                speed_kmh: None,
                distance_m: None,
            }))
            .await;
            test.event(WorkoutEvent::Ended(Phase::Stopped)).await;
            let (journal, id) = test.finished().await;

            let series = journal.record(&id).unwrap().recording.series;
            assert!(series.power_w.is_empty());
            assert!(series.speed_kmh.is_empty());
            assert!(series.distance_m.is_empty());
            assert_eq!(series.cadence_rpm.values(), [85.5]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_record_waits_for_a_journal_that_failed_all_along() {
        guard(async {
            let journal = MemoryJournal::new();
            journal.fail(true);
            let mut test = TestRecorder::start(journal.clone());
            test.measure(power(120)).await;
            test.event(WorkoutEvent::Ended(Phase::Finished)).await;
            test.wait(12_000).await;
            assert!(!test.recorder.is_finished(), "still trying");

            journal.fail(false);
            let (journal, id) = test.finished().await;

            let record = journal.record(&id).unwrap();
            assert_eq!(record.recording.series.power_w.values(), [120]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_journal_that_lost_the_recording_gets_it_again_from_the_start_unreported() {
        guard(async {
            let journal = MemoryJournal::new();
            let reported = Arc::new(Mutex::new(0));
            let mut test = TestRecorder::start_reporting(journal.clone(), reported.clone());
            test.measure(power(100)).await;
            test.wait(1_500).await;
            assert_eq!(seqs(&journal.events(&test.id)), [0, 1]);

            journal.lose_recordings();
            test.measure(power(110)).await;
            test.wait(3_000).await;

            assert_eq!(
                seqs(&journal.events(&test.id)),
                [0, 1, 2],
                "filed again, with every event"
            );
            test.event(WorkoutEvent::Ended(Phase::Finished)).await;
            let (journal, id) = test.finished().await;
            let record = journal.record(&id).unwrap();
            assert_eq!(record.recording.series.power_w.values(), [100, 110]);
            assert_eq!(*reported.lock().unwrap(), 0);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_record_whose_recording_was_lost_at_the_end_is_filed_again() {
        guard(async {
            let journal = MemoryJournal::new();
            let mut test = TestRecorder::start(journal.clone());
            test.measure(power(120)).await;
            test.wait(1_500).await;

            journal.lose_recordings();
            test.event(WorkoutEvent::Ended(Phase::Stopped)).await;
            let (journal, id) = test.finished().await;

            let record = journal.record(&id).unwrap();
            assert_eq!(record.recording.series.power_w.values(), [120]);
            assert_eq!(record.end, RecordEnd::Stopped);
            let calls = journal.calls();
            assert_eq!(
                calls[calls.len() - 3..],
                [JournalCall::Finish, JournalCall::Begin, JournalCall::Finish]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_record_is_unsaved_from_the_end_until_the_journal_has_it() {
        guard(async {
            let journal = MemoryJournal::new();
            journal.fail(true);
            let mut test = TestRecorder::start(journal.clone());
            let unsaved = test.recorder.unsaved();
            test.measure(power(120)).await;
            test.wait(1_500).await;
            assert_eq!(*unsaved.borrow(), None, "still recording");

            test.event(WorkoutEvent::Ended(Phase::Stopped)).await;
            settle().await;
            let kept = unsaved.borrow().clone().unwrap();
            assert_eq!(kept.header.recording_id, *test.recorder.recording_id());
            assert_eq!(kept.header.workout_name, "Short");
            assert_eq!(kept.record.end, RecordEnd::Stopped);
            assert_eq!(kept.record.recording.series.power_w.values(), [120]);

            journal.fail(false);
            let (journal, id) = test.finished().await;
            assert_eq!(*unsaved.borrow(), None, "saved");
            assert_eq!(journal.record(&id), Some(kept.record));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_record_is_unsaved_also_while_a_slow_journal_call_still_runs() {
        guard(async {
            let journal = MemoryJournal::new();
            let mut test = TestRecorder::start(journal.clone());
            let unsaved = test.recorder.unsaved();
            test.wait(1_100).await;
            test.measure(power(120)).await;
            // A database that keeps failing: one call retries for about a minute.
            journal.stall(true);
            test.wait(1_000).await;
            assert_eq!(journal.appends().last(), Some(&vec![1]), "in flight");

            test.event(WorkoutEvent::Ended(Phase::Stopped)).await;

            let kept = unsaved.borrow().clone().expect("ready for the fallback");
            assert_eq!(kept.record.end, RecordEnd::Stopped);
            assert_eq!(kept.record.recording.series.power_w.values(), [120]);
            journal.stall(false);
            let (journal, id) = test.finished().await;
            assert_eq!(*unsaved.borrow(), None, "saved");
            assert_eq!(journal.record(&id), Some(kept.record));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn records_the_targets_of_a_real_runner() {
        guard(async {
            let journal = MemoryJournal::new();
            let (events, workout_events) = mpsc::unbounded_channel();
            let (_measurements, measurements_rx) = broadcast::channel(16);
            let recorder = WorkoutRecorder::start(
                journal.clone(),
                short_start(),
                RecordingLinks {
                    library_id: Some(7),
                    planned_id: Some(9),
                },
                RecorderInputs {
                    workout_events,
                    measurements: measurements_rx,
                    live_updates: None,
                },
                Arc::new(|_: JournalFailure| {}),
            );
            let plan = WorkoutPlan::new(&short_start().workout.blocks, 200);
            let handle = WorkoutHandle::start_observed(plan, RecordingSink::new(), events);

            let mut status = handle.status();
            status.wait_for(|s| !s.phase.is_active()).await.unwrap();
            let id = recorder.recording_id().clone();
            recorder.finished().await;

            let record = journal.record(&id).unwrap();
            let header = journal.header(&id).unwrap();
            assert_eq!((header.library_id, header.planned_id), (Some(7), Some(9)));
            assert_eq!(record.end, RecordEnd::Finished);
            assert_eq!(record.elapsed_ms, 60_000);
            let targets: Vec<_> = record.recording.series.target_power_w.points().collect();
            assert_eq!(
                targets,
                [(0, &Some(200)), (30_000, &Some(100)), (60_000, &None)]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn each_event_goes_out_live_before_any_flush_even_while_the_journal_fails() {
        guard(async {
            let journal = MemoryJournal::new();
            journal.fail(true);
            let mut test = TestRecorder::start(journal);
            test.wait(1_500).await;

            test.event(WorkoutEvent::Paused).await;
            test.wait(1_000).await;
            test.measure(power(0)).await;

            let updates = test.live_updates();
            let seqs: Vec<u64> = updates.iter().map(|update| update.seq).collect();
            assert_eq!(seqs, [0, 1, 2]);
            assert!(matches!(updates[0].event, RecordingEvent::Started(_)));
            assert_eq!(
                updates[1].event,
                RecordingEvent::Workout(WorkoutEvent::Paused)
            );
            assert_eq!((updates[2].t_ms, updates[2].workout_ms), (2_500, 1_500));
            assert!(updates.iter().all(|update| update.recording_id == test.id));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_live_channel_drops_updates_without_holding_the_recorder_up() {
        guard(async {
            let mut test =
                TestRecorder::start_with_live(MemoryJournal::new(), 64, 1, Arc::new(|_| {}));

            for watts in 0..10 {
                test.measure(power(watts)).await;
            }
            test.event(WorkoutEvent::Ended(Phase::Finished)).await;
            let mut live = std::mem::replace(&mut test.live, mpsc::channel(1).1);
            let (journal, id) = test.finished().await;

            assert_eq!(live.recv().await.map(|update| update.seq), Some(0));
            let record = journal.record(&id).unwrap();
            assert_eq!(record.recording.series.power_w.len(), 10);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_snapshot_and_the_updates_after_it_leave_nothing_out() {
        guard(async {
            let mut test = TestRecorder::start(MemoryJournal::new());
            test.measure(power(100)).await;
            test.wait(500).await;
            test.event(WorkoutEvent::Paused).await;

            let snapshot = test.recorder.snapshots().get().await.unwrap();
            test.event(WorkoutEvent::Resumed).await;
            test.measure(power(110)).await;
            test.event(WorkoutEvent::Ended(Phase::Finished)).await;
            let updates = test.live_updates();

            assert_eq!(snapshot.recording_id, test.id);
            assert_eq!(snapshot.last_seq, 2);
            let stamped: Vec<StampedEvent> = updates
                .iter()
                .map(|update| StampedEvent {
                    seq: update.seq,
                    t_ms: update.t_ms,
                    event: update.event.clone(),
                })
                .collect();
            let until_snapshot = RecordBuilder::from_events(&stamped[..=2]).unwrap();
            assert_eq!(&snapshot.recording, until_snapshot.recording());
            let after: Vec<u64> = updates
                .iter()
                .map(|update| update.seq)
                .filter(|seq| *seq > snapshot.last_seq)
                .collect();
            assert_eq!(after, [3, 4, 5], "no gap, no double");
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn there_is_no_snapshot_once_the_workout_has_ended() {
        guard(async {
            let journal = MemoryJournal::new();
            journal.fail(true);
            let mut test = TestRecorder::start(journal);
            let snapshots = test.recorder.snapshots();

            test.event(WorkoutEvent::Ended(Phase::Stopped)).await;

            assert!(!test.recorder.is_finished(), "still saving the record");
            assert_eq!(snapshots.get().await, None);
        })
        .await;
    }

    #[test]
    fn recording_ids_are_random_uuids() {
        let (a, b) = (RecordingId::random(), RecordingId::random());

        assert_ne!(a, b);
        assert!(Uuid::parse_str(a.as_str()).is_ok());
    }

    const STARTED_AT: i64 = 1_761_475_200_000;

    /// A recorder on a test's channels.
    struct TestRecorder {
        journal: Arc<MemoryJournal>,
        recorder: WorkoutRecorder,
        id: RecordingId,
        workout_events: Option<mpsc::UnboundedSender<WorkoutEvent>>,
        measurements: broadcast::Sender<Measurement>,
        live: mpsc::Receiver<LiveUpdate>,
    }

    impl TestRecorder {
        fn start(journal: Arc<MemoryJournal>) -> TestRecorder {
            TestRecorder::start_with(journal, 64, Arc::new(|_| {}))
        }

        fn start_with_capacity(journal: Arc<MemoryJournal>, capacity: usize) -> TestRecorder {
            TestRecorder::start_with(journal, capacity, Arc::new(|_| {}))
        }

        fn start_reporting(journal: Arc<MemoryJournal>, reported: Arc<Mutex<u32>>) -> TestRecorder {
            TestRecorder::start_with(
                journal,
                64,
                Arc::new(move |_| *reported.lock().unwrap() += 1),
            )
        }

        fn start_with(
            journal: Arc<MemoryJournal>,
            capacity: usize,
            errors: JournalErrors<JournalFailure>,
        ) -> TestRecorder {
            TestRecorder::start_with_live(journal, capacity, 256, errors)
        }

        fn start_with_live(
            journal: Arc<MemoryJournal>,
            capacity: usize,
            live_capacity: usize,
            errors: JournalErrors<JournalFailure>,
        ) -> TestRecorder {
            let (workout_events, workout_events_rx) = mpsc::unbounded_channel();
            let (measurements, measurements_rx) = broadcast::channel(capacity);
            let (live_updates, live) = mpsc::channel(live_capacity);
            let recorder = WorkoutRecorder::start(
                journal.clone(),
                short_start(),
                RecordingLinks::default(),
                RecorderInputs {
                    workout_events: workout_events_rx,
                    measurements: measurements_rx,
                    live_updates: Some(live_updates),
                },
                errors,
            );
            TestRecorder {
                journal,
                id: recorder.recording_id().clone(),
                recorder,
                workout_events: Some(workout_events),
                measurements,
                live,
            }
        }

        async fn measure(&mut self, measurement: Measurement) {
            self.measurements.send(measurement).unwrap();
            settle().await;
        }

        async fn event(&mut self, event: WorkoutEvent) {
            self.workout_events.as_ref().unwrap().send(event).unwrap();
            settle().await;
        }

        async fn wait(&self, ms: u64) {
            sleep(Duration::from_millis(ms)).await;
        }

        /// The live updates sent so far.
        fn live_updates(&mut self) -> Vec<LiveUpdate> {
            let mut updates = vec![];
            while let Ok(update) = self.live.try_recv() {
                updates.push(update);
            }
            updates
        }

        async fn finished(self) -> (Arc<MemoryJournal>, RecordingId) {
            self.recorder.finished().await;
            (self.journal, self.id)
        }
    }

    fn short_start() -> RecordingStart {
        RecordingStart {
            workout: Workout {
                name: "Short".into(),
                blocks: vec![
                    Block::SteadyState {
                        duration_ms: 30_000,
                        power: 1.0,
                        cadence: None,
                    },
                    Block::SteadyState {
                        duration_ms: 30_000,
                        power: 0.5,
                        cadence: None,
                    },
                ],
                cues: vec![],
            },
            ftp_w: 200,
            started_at: STARTED_AT,
        }
    }

    fn power(watts: i16) -> Measurement {
        Measurement::Trainer(TrainerMeasurement {
            power_w: Some(watts),
            ..TrainerMeasurement::default()
        })
    }

    fn seqs(events: &[StampedEvent]) -> Vec<u64> {
        events.iter().map(|event| event.seq).collect()
    }

    /// Lets the recorder take in what was just sent, without moving the paused clock on.
    async fn settle() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    /// Fails a test that hangs instead of hanging the suite (paused time jumps to it).
    async fn guard(test: impl Future<Output = ()>) {
        timeout(Duration::from_secs(3_600), test)
            .await
            .expect("deadlock or hang");
    }
}
