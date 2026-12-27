//! Test doubles for the workout code. Compiled for tests and the `testing` feature only.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;

use crate::intensity::Intensity;
use crate::record::{
    Measurement, RecordBuilder, RecordEnd, RecordingEvent, RecordingStart, StampedEvent,
    TrainerMeasurement, WorkoutRecord,
};
use crate::recorder::{
    JournalError, JournalHeader, RecordFallback, RecordingId, RecordingJournal, UnsavedRecord,
};
use crate::runner::{Phase, StepAction, StepRef, WorkoutEvent};
use crate::target::{Target, TargetSink};
use crate::workout_parser::{Block, Workout};

/**
 * Records each change of the target with its offset from the start.
 */
#[derive(Debug)]
pub struct RecordingSink {
    start: Instant,
    targets: Mutex<Vec<(Duration, Target)>>,
}

impl RecordingSink {
    pub fn new() -> Arc<RecordingSink> {
        Arc::new(RecordingSink {
            start: Instant::now(),
            targets: Mutex::new(vec![]),
        })
    }

    pub fn targets(&self) -> Vec<(Duration, Target)> {
        self.lock().clone()
    }

    pub fn last(&self) -> Option<Target> {
        self.lock().last().map(|(_, target)| *target)
    }

    // Not `unwrap`: the `testing` feature compiles this outside `cfg(test)`, where clippy denies it.
    fn lock(&self) -> MutexGuard<'_, Vec<(Duration, Target)>> {
        self.targets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl TargetSink for RecordingSink {
    fn set(&self, target: Target) {
        let mut targets = self.lock();
        if targets.last().map(|(_, last)| *last) != Some(target) {
            targets.push((self.start.elapsed(), target));
        }
    }
}

/**
 * A `RecordingJournal` in memory that keeps what it got the way the database does: events by
 * `seq` (a repeated one is skipped), replaced by the record on `finish`. It can be told to
 * fail every call (with an error calling again may fix, or one it can't), or to stall them
 * until told otherwise, and it logs each call it gets. As a `RecordFallback` it keeps what it
 * is given, also while failing: it is another place.
 */
#[derive(Debug)]
pub struct MemoryJournal {
    state: Mutex<JournalState>,
    stalled: watch::Sender<bool>,
}

/** A call a `MemoryJournal` got, failed or not */
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JournalCall {
    Begin,
    /** The `seq`s of the events */
    Append(Vec<u64>),
    Finish,
}

/** What a failing `MemoryJournal` returns */
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum JournalFailure {
    /** `fail`: calling again may help */
    #[error("The journal failed, as the test told it to.")]
    Transient,
    /** `fail_for_good`: calling again can't help */
    #[error("The journal failed for good.")]
    Permanent,
    /** A recording it never began, or lost (`lose_recordings`): `begin` files it again */
    #[error("The journal has no such recording.")]
    NoRecording,
}

#[derive(Debug, Default)]
struct JournalState {
    recordings: BTreeMap<RecordingId, StoredRecording>,
    calls: Vec<JournalCall>,
    failing: Option<JournalFailure>,
    kept: Vec<UnsavedRecord>,
}

#[derive(Debug)]
struct StoredRecording {
    header: JournalHeader,
    events: BTreeMap<u64, StampedEvent>,
    record: Option<WorkoutRecord>,
}

impl MemoryJournal {
    pub fn new() -> Arc<MemoryJournal> {
        Arc::new(MemoryJournal {
            state: Mutex::default(),
            stalled: watch::channel(false).0,
        })
    }

    /** Every call fails while `failing`, as on a busy disk: calling again may help. */
    pub fn fail(&self, failing: bool) {
        self.lock().failing = failing.then_some(JournalFailure::Transient);
    }

    /**
     * Every call fails while `failing`, as on a database from a newer Fiets: calling again
     * can't help until someone steps in.
     */
    pub fn fail_for_good(&self, failing: bool) {
        self.lock().failing = failing.then_some(JournalFailure::Permanent);
    }

    /**
     * Forgets every recording, as when the database file is set aside as damaged and a new
     * one takes its place.
     */
    pub fn lose_recordings(&self) {
        self.lock().recordings.clear();
    }

    /** Every call waits while `stalled`, as on a slow database. */
    pub fn stall(&self, stalled: bool) {
        self.stalled.send_replace(stalled);
    }

    pub fn calls(&self) -> Vec<JournalCall> {
        self.lock().calls.clone()
    }

    /** The `seq`s of each `append`, failed or not */
    pub fn appends(&self) -> Vec<Vec<u64>> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                JournalCall::Append(seqs) => Some(seqs),
                JournalCall::Begin | JournalCall::Finish => None,
            })
            .collect()
    }

    /** Every recording it was asked to begin, in id order */
    pub fn recording_ids(&self) -> Vec<RecordingId> {
        self.lock().recordings.keys().cloned().collect()
    }

    pub fn header(&self, id: &RecordingId) -> Option<JournalHeader> {
        self.lock()
            .recordings
            .get(id)
            .map(|stored| stored.header.clone())
    }

    /** The events kept for the recording, in `seq` order; none once it is finished */
    pub fn events(&self, id: &RecordingId) -> Vec<StampedEvent> {
        self.lock()
            .recordings
            .get(id)
            .map(|stored| stored.events.values().cloned().collect())
            .unwrap_or_default()
    }

    pub fn record(&self, id: &RecordingId) -> Option<WorkoutRecord> {
        self.lock().recordings.get(id)?.record.clone()
    }

    /** What it was given as the `RecordFallback`, in order */
    pub fn kept(&self) -> Vec<UnsavedRecord> {
        self.lock().kept.clone()
    }

    /**
     * Logs the call and waits while stalled, then fails if told to.
     */
    async fn call(&self, call: JournalCall) -> Result<(), JournalFailure> {
        self.lock().calls.push(call);
        let mut stalled = self.stalled.subscribe();
        // The sender lives in `self`, so this only ends once it isn't stalled.
        let _ = stalled.wait_for(|stalled| !stalled).await;
        match self.lock().failing {
            Some(failure) => Err(failure),
            None => Ok(()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, JournalState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl RecordFallback for MemoryJournal {
    type Error = JournalFailure;

    fn keep(&self, unsaved: &UnsavedRecord) -> Result<(), JournalFailure> {
        self.lock().kept.push(unsaved.clone());
        Ok(())
    }
}

impl RecordingJournal for MemoryJournal {
    type Error = JournalFailure;

    async fn begin(&self, header: &JournalHeader) -> Result<(), JournalFailure> {
        self.call(JournalCall::Begin).await?;
        self.lock()
            .recordings
            .entry(header.recording_id.clone())
            .or_insert_with(|| StoredRecording {
                header: header.clone(),
                events: BTreeMap::new(),
                record: None,
            });
        Ok(())
    }

    async fn append(
        &self,
        recording_id: &RecordingId,
        events: &[StampedEvent],
    ) -> Result<(), JournalFailure> {
        let seqs = events.iter().map(|event| event.seq).collect();
        self.call(JournalCall::Append(seqs)).await?;
        let mut state = self.lock();
        let Some(stored) = state.recordings.get_mut(recording_id) else {
            // As the database's foreign key would.
            return Err(JournalFailure::NoRecording);
        };
        for event in events {
            stored
                .events
                .entry(event.seq)
                .or_insert_with(|| event.clone());
        }
        Ok(())
    }

    async fn finish(
        &self,
        recording_id: &RecordingId,
        record: &WorkoutRecord,
    ) -> Result<(), JournalFailure> {
        self.call(JournalCall::Finish).await?;
        let mut state = self.lock();
        let Some(stored) = state.recordings.get_mut(recording_id) else {
            return Err(JournalFailure::NoRecording);
        };
        stored.events.clear();
        stored.record = Some(record.clone());
        Ok(())
    }
}

impl JournalError for JournalFailure {
    fn is_transient(&self) -> bool {
        *self == JournalFailure::Transient
    }

    fn is_recording_missing(&self) -> bool {
        *self == JournalFailure::NoRecording
    }
}

/**
 * Reads back what a `RecordingJournal` kept, for `check_recording_journal`.
 */
pub trait InspectJournal: RecordingJournal {
    /** The events of a recording that is still recording, in `seq` order */
    fn kept_events(&self, id: &RecordingId) -> impl Future<Output = Vec<StampedEvent>> + Send;

    /** The finished record, None while recording */
    fn kept_record(&self, id: &RecordingId) -> impl Future<Output = Option<WorkoutRecord>> + Send;
}

impl InspectJournal for MemoryJournal {
    async fn kept_events(&self, id: &RecordingId) -> Vec<StampedEvent> {
        self.events(id)
    }

    async fn kept_record(&self, id: &RecordingId) -> Option<WorkoutRecord> {
        self.record(id)
    }
}

/**
 * What every `RecordingJournal` must do, so `MemoryJournal` can stand in for the database: every
 * call can be repeated, appends keep each `seq` once, `finish` replaces the events by the
 * record, and an append or a finish of a recording it never began fails, saying that the
 * recording is missing. Asserts; for tests only.
 */
pub async fn check_recording_journal<J: InspectJournal>(journal: &J) {
    let header = suite_header("Sweet spot");
    let id = &header.recording_id;
    let events = suite_events();

    let begun = journal.begin(&header).await;
    assert!(begun.is_ok(), "begin: {begun:?}");
    let again = journal.begin(&header).await;
    assert!(again.is_ok(), "begin again: {again:?}");
    for part in [&events[..3], &events[1..], &events[..]] {
        let appended = journal.append(id, part).await;
        assert!(appended.is_ok(), "append: {appended:?}");
    }
    assert_eq!(
        journal.kept_events(id).await,
        events,
        "each event once, in order"
    );
    assert_eq!(
        journal.kept_record(id).await,
        None,
        "no record while recording"
    );

    let other = suite_header("Tempo");
    let begun = journal.begin(&other).await;
    assert!(begun.is_ok(), "begin another: {begun:?}");
    assert!(
        journal.kept_events(&other.recording_id).await.is_empty(),
        "kept apart"
    );

    let record = RecordBuilder::from_events(&events)
        .map(|builder| builder.finish(RecordEnd::Finished, 4_000));
    if let Some(record) = &record {
        for _ in 0..2 {
            let finished = journal.finish(id, record).await;
            assert!(finished.is_ok(), "finish: {finished:?}");
        }
    }
    assert_eq!(journal.kept_record(id).await, record, "the record");
    assert!(
        journal.kept_events(id).await.is_empty(),
        "the events are replaced"
    );

    let never_begun = journal.append(&RecordingId::random(), &events).await;
    assert!(
        never_begun.is_err_and(|e| !e.is_transient() && e.is_recording_missing()),
        "an append to a recording never begun fails, saying it is missing"
    );
    if let Some(record) = &record {
        let never_begun = journal.finish(&RecordingId::random(), record).await;
        assert!(
            never_begun.is_err_and(|e| !e.is_transient() && e.is_recording_missing()),
            "finishing a recording never begun fails, saying it is missing"
        );
    }
}

fn suite_header(name: &str) -> JournalHeader {
    JournalHeader {
        recording_id: RecordingId::random(),
        library_id: None,
        planned_id: None,
        workout_name: name.into(),
        started_at: 1_761_475_200_000,
    }
}

fn suite_events() -> Vec<StampedEvent> {
    let start = RecordingStart {
        workout: Workout {
            name: "Sweet spot".into(),
            blocks: vec![Block::Ramp {
                duration_ms: 60_000,
                power_low: 0.5,
                power_high: 0.75,
                cadence: None,
            }],
            cues: vec![],
        },
        ftp_w: 250,
        started_at: 1_761_475_200_000,
    };
    let trainer = TrainerMeasurement {
        power_w: Some(180),
        cadence_rpm: Some(87.5),
        speed_kmh: Some(29.75),
        distance_m: None,
    };
    [
        (0, RecordingEvent::Started(start)),
        (
            0,
            RecordingEvent::Workout(WorkoutEvent::TargetChanged(Target::Power(125))),
        ),
        (
            450,
            RecordingEvent::Measurement(Measurement::Trainer(trainer)),
        ),
        (
            900,
            RecordingEvent::Measurement(Measurement::HeartRate(Some(131))),
        ),
        (1_000, RecordingEvent::Workout(WorkoutEvent::Paused)),
        (3_000, RecordingEvent::Workout(WorkoutEvent::Resumed)),
        (
            3_500,
            RecordingEvent::Workout(WorkoutEvent::IntensityChanged(Intensity::Percent(95))),
        ),
        (
            3_700,
            RecordingEvent::Workout(WorkoutEvent::StepChanged {
                step: StepRef {
                    planned: 0,
                    start_ms: 0,
                },
                action: StepAction::Extended { by_ms: 30_000 },
            }),
        ),
        (
            3_800,
            RecordingEvent::Workout(WorkoutEvent::Skipped { to_ms: 60_000 }),
        ),
        (
            4_000,
            RecordingEvent::Workout(WorkoutEvent::Ended(Phase::Finished)),
        ),
    ]
    .into_iter()
    .zip(0..)
    .map(|((t_ms, event), seq)| StampedEvent { seq, t_ms, event })
    .collect()
}
