//! Helpers the store's tests share: a store in a temp dir, a recording's events, and what the
//! file holds.

use std::sync::Arc;

use fiets_workout::record::{
    Measurement, RecordBuilder, RecordEnd, RecordingEvent, RecordingStart, StampedEvent,
    TrainerMeasurement, WorkoutRecord,
};
use fiets_workout::recorder::{JournalHeader, RecordingId, RecordingJournal as _, UnsavedRecord};
use fiets_workout::runner::{Phase, WorkoutEvent};
use fiets_workout::workout_parser::{Block, Workout};

use crate::completed_workouts::recording_row;
use crate::retry::RetryPolicy;
use crate::workout_history::CompletedWorkoutId;
use crate::workout_library::WorkoutId;
use crate::Store;

pub(crate) fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
    (dir, store)
}

pub(crate) fn header(library_id: Option<i64>) -> JournalHeader {
    JournalHeader {
        recording_id: RecordingId::random(),
        library_id,
        planned_id: None,
        workout_name: "Sweet spot".into(),
        started_at: 1_761_475_200_000,
    }
}

pub(crate) fn header_at(started_at: i64) -> JournalHeader {
    JournalHeader {
        started_at,
        ..header(None)
    }
}

/** Begins and finishes with `events()`, 3 s long */
pub(crate) async fn completed(
    store: &Store,
    header: JournalHeader,
    end: RecordEnd,
) -> CompletedWorkoutId {
    store.journal.begin(&header).await.unwrap();
    store
        .journal
        .finish(&header.recording_id, &finished(&events(), end, 3_000))
        .await
        .unwrap();
    store
        .history
        .find(&header.recording_id)
        .await
        .unwrap()
        .unwrap()
        .id
}

/** The row of a recording that `find` doesn't see yet */
pub(crate) async fn row_id(store: &Store, header: &JournalHeader) -> i64 {
    let recording_id = header.recording_id.as_str().to_owned();
    store
        .database
        .read(RetryPolicy::Interactive, move |tx| {
            Ok(recording_row(tx, &recording_id)?.map(|(id, _)| id))
        })
        .await
        .unwrap()
        .unwrap()
}

pub(crate) fn events() -> Vec<StampedEvent> {
    let start = RecordingStart {
        workout: Workout {
            name: "Sweet spot".into(),
            blocks: vec![Block::FreeRide {
                duration_ms: 60_000,
                cadence: None,
            }],
            cues: vec![],
        },
        ftp_w: 250,
        started_at: 1_761_475_200_000,
    };
    let power = |watts| {
        RecordingEvent::Measurement(Measurement::Trainer(TrainerMeasurement {
            power_w: Some(watts),
            ..TrainerMeasurement::default()
        }))
    };
    [
        (0, RecordingEvent::Started(start)),
        (500, power(150)),
        (1_000, RecordingEvent::Workout(WorkoutEvent::Paused)),
        (2_000, RecordingEvent::Workout(WorkoutEvent::Resumed)),
        (2_500, power(160)),
        (
            3_000,
            RecordingEvent::Workout(WorkoutEvent::Ended(Phase::Finished)),
        ),
    ]
    .into_iter()
    .zip(0..)
    .map(|((t_ms, event), seq)| StampedEvent { seq, t_ms, event })
    .collect()
}

pub(crate) fn finished(events: &[StampedEvent], end: RecordEnd, elapsed_ms: u64) -> WorkoutRecord {
    RecordBuilder::from_events(events)
        .unwrap()
        .finish(end, elapsed_ms)
}

pub(crate) fn unsaved(header: JournalHeader, end: RecordEnd) -> UnsavedRecord {
    UnsavedRecord {
        header,
        record: finished(&events(), end, 3_000),
    }
}

pub(crate) fn fallback_files(dir: &tempfile::TempDir) -> Vec<std::path::PathBuf> {
    match std::fs::read_dir(dir.path().join("fiets.db.unsaved")) {
        Ok(entries) => entries.map(|entry| entry.unwrap().path()).collect(),
        Err(_) => vec![],
    }
}

pub(crate) fn connection(dir: &tempfile::TempDir) -> rusqlite::Connection {
    rusqlite::Connection::open(dir.path().join("fiets.db")).unwrap()
}

/// status, elapsed_ms, paused_ms and how many journal rows the completed workout has.
pub(crate) fn summary(dir: &tempfile::TempDir, id: CompletedWorkoutId) -> (String, i64, i64, i64) {
    connection(dir)
        .query_row(
            "SELECT status, elapsed_ms, paused_ms,
               (SELECT count(*) FROM recording_journal WHERE completed_workout_id = id)
             FROM completed_workouts WHERE id = ?1",
            [id.0],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap()
}

pub(crate) fn workout_id(dir: &tempfile::TempDir, recording_id: &RecordingId) -> Option<i64> {
    connection(dir)
        .query_row(
            "SELECT workout_id FROM completed_workouts WHERE recording_id = ?1",
            [recording_id.as_str()],
            |row| row.get(0),
        )
        .unwrap()
}

pub(crate) fn planned_workout_id(
    dir: &tempfile::TempDir,
    recording_id: &RecordingId,
) -> Option<i64> {
    connection(dir)
        .query_row(
            "SELECT planned_workout_id FROM completed_workouts WHERE recording_id = ?1",
            [recording_id.as_str()],
            |row| row.get(0),
        )
        .unwrap()
}

pub(crate) fn row_count(dir: &tempfile::TempDir) -> i64 {
    connection(dir)
        .query_row("SELECT count(*) FROM completed_workouts", [], |row| {
            row.get(0)
        })
        .unwrap()
}

/** A library workout without blocks, imported under `name` */
pub(crate) async fn library_workout(store: &Store, name: &str) -> WorkoutId {
    let workout = Workout {
        name: name.into(),
        blocks: vec![],
        cues: vec![],
    };
    store
        .library
        .import(name.as_bytes(), &workout)
        .await
        .unwrap()
        .id
}
