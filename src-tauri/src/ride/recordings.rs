use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{broadcast, mpsc, Mutex};
use tokio::time::{timeout_at, Instant};
use fiets_workout::{
    record::{Measurement, RecordingStart},
    recorder::{
        JournalErrors, LiveUpdate, RecorderInputs, RecordingJournal, RecordingLinks,
        RecordingSnapshot, UnsavedRecord, WorkoutRecorder,
    },
    runner::WorkoutEvent,
};

use super::measurement::unix_time_ms;
use super::workout::Selection;

/**
 * The workouts' recordings: starts one for each workout (`WorkoutState::start`), keeps each
 * recorder until its record is in the journal, and hands out the latest one's recording so
 * far. At exit, `finished` waits for the records and returns the ones that didn't make it.
 */
pub struct Recordings<J: RecordingJournal> {
    setup: RecorderSetup<J>,
    /** Every workout's recorder until its record is in the journal, for `finished` */
    recorders: Mutex<Vec<WorkoutRecorder>>,
}

/**
 * How each workout is recorded: where the recording goes (the database's `WorkoutJournal` in
 * the app), the measurements to record, and where the journal's failures are reported.
 */
pub struct RecorderSetup<J: RecordingJournal> {
    pub journal: Arc<J>,
    pub measurements: broadcast::Sender<Measurement>,
    pub errors: JournalErrors<J::Error>,
    /** Where each recorder sends its live updates (`RecordingChannel` in the app) */
    pub live_updates: mpsc::Sender<LiveUpdate>,
}

impl<J: RecordingJournal> Recordings<J> {
    pub fn new(setup: RecorderSetup<J>) -> Recordings<J> {
        Recordings {
            setup,
            recorders: Mutex::default(),
        }
    }

    /**
     * The measurements from now on, the ones each recording records.
     */
    pub fn measurements(&self) -> broadcast::Receiver<Measurement> {
        self.setup.measurements.subscribe()
    }

    /**
     * Starts recording `selection` at `ftp` from now on, with the runner's events.
     */
    pub async fn start(
        &self,
        selection: Selection,
        ftp: u16,
        workout_events: mpsc::UnboundedReceiver<WorkoutEvent>,
    ) {
        let start = RecordingStart {
            workout: selection.workout,
            ftp_w: ftp,
            started_at: i64::try_from(unix_time_ms()).unwrap_or(i64::MAX),
        };
        let inputs = RecorderInputs {
            workout_events,
            measurements: self.setup.measurements.subscribe(),
            live_updates: Some(self.setup.live_updates.clone()),
        };
        let recorder = WorkoutRecorder::start(
            Arc::clone(&self.setup.journal),
            start,
            RecordingLinks {
                library_id: selection.library_id,
                planned_id: selection.planned_id,
            },
            inputs,
            Arc::clone(&self.setup.errors),
        );

        let mut recorders = self.recorders.lock().await;
        recorders.retain(|recorder| !recorder.is_finished());
        recorders.push(recorder);
    }

    /**
     * The latest workout's recording so far, None once it has ended or before the first one.
     */
    pub async fn live_recording(&self) -> Option<RecordingSnapshot> {
        let snapshots = self.recorders.lock().await.last()?.snapshots();
        snapshots.get().await
    }

    /**
     * Waits up to `limit` until every workout's record is in the journal. A workout that is
     * still running is recorded until it ends, so stop it first. Returns the records that
     * didn't make it in time (the recorder tries for as long as the journal fails), for a
     * `RecordFallback`. A recording that hasn't even ended has no record yet; the next start
     * recovers it from the journal.
     */
    pub async fn finished(&self, limit: Duration) -> Vec<UnsavedRecord> {
        let recorders = std::mem::take(&mut *self.recorders.lock().await);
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
}
