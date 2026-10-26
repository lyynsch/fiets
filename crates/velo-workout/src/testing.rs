//! Test doubles for the workout code. Compiled for tests and the `testing` feature only.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;

use crate::record::{StampedEvent, WorkoutRecord};
use crate::recorder::{JournalHeader, RecordingId, RecordingJournal};
use crate::target::{Target, TargetSink};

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
 * fail every call, or to stall them until told otherwise, and it logs each call it gets.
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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("The journal failed, as the test told it to.")]
pub struct JournalFailure;

#[derive(Debug, Default)]
struct JournalState {
    recordings: BTreeMap<RecordingId, StoredRecording>,
    calls: Vec<JournalCall>,
    failing: bool,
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

    /** Every call fails while `failing`. */
    pub fn fail(&self, failing: bool) {
        self.lock().failing = failing;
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

    /**
     * Logs the call and waits while stalled, then fails if told to.
     */
    async fn call(&self, call: JournalCall) -> Result<(), JournalFailure> {
        self.lock().calls.push(call);
        let mut stalled = self.stalled.subscribe();
        // The sender lives in `self`, so this only ends once it isn't stalled.
        let _ = stalled.wait_for(|stalled| !stalled).await;
        if self.lock().failing {
            return Err(JournalFailure);
        }
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, JournalState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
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
            return Err(JournalFailure);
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
            return Err(JournalFailure);
        };
        stored.events.clear();
        stored.record = Some(record.clone());
        Ok(())
    }
}
