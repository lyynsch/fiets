//! The `completed_workouts` rows and their journal, which the journal, recovery and the
//! history share.

use fiets_workout::record::{RecordEnd, StampedEvent, WorkoutRecord};
use fiets_workout::recorder::JournalHeader;
use rusqlite::{params, OptionalExtension, Transaction};

use crate::codec::completed_workout::CompletedWorkoutCodec;
use crate::codec::journal::JournalCodec;
use crate::codec::Codec;
use crate::error::StoreError;

/**
 * Adds the recording's row unless it has one. A library workout or plan deleted meanwhile is
 * linked as none.
 */
pub(crate) fn insert_recording(
    tx: &Transaction<'_>,
    header: &JournalHeader,
    run_id: &str,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO completed_workouts
           (recording_id, run_id, workout_id, planned_workout_id, started_at, status)
         VALUES (?1, ?2, (SELECT id FROM workouts WHERE id = ?3),
                 (SELECT id FROM planned_workouts WHERE id = ?4), ?5, 'recording')
         ON CONFLICT (recording_id) DO NOTHING",
        params![
            header.recording_id.as_str(),
            run_id,
            header.library_id,
            header.planned_id,
            header.started_at
        ],
    )?;
    Ok(())
}

/** The row's id and status */
pub(crate) fn recording_row(
    tx: &Transaction<'_>,
    recording_id: &str,
) -> Result<Option<(i64, String)>, StoreError> {
    Ok(tx
        .query_row(
            "SELECT id, status FROM completed_workouts WHERE recording_id = ?1",
            [recording_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

pub(crate) fn read_journal(tx: &Transaction<'_>, id: i64) -> Result<Vec<StampedEvent>, StoreError> {
    let mut statement = tx.prepare(
        "SELECT seq, format_version, event FROM recording_journal
         WHERE completed_workout_id = ?1 ORDER BY seq",
    )?;
    let rows = statement
        .query_map([id], |row| {
            Ok((row.get::<_, i64>(0)?, row.get(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(seq, format_version, json)| {
            let (t_ms, event) = JournalCodec::decode(format_version, &json)?;
            Ok(StampedEvent {
                seq: u64::try_from(seq).unwrap_or_default(),
                t_ms,
                event,
            })
        })
        .collect()
}

/**
 * The record in place of the journal, with the summary columns the list reads.
 */
pub(crate) fn write_record(
    tx: &Transaction<'_>,
    id: i64,
    record: &WorkoutRecord,
    data: &str,
) -> Result<(), StoreError> {
    let status = match record.end {
        RecordEnd::Finished => "finished",
        RecordEnd::Stopped => "stopped",
        RecordEnd::Recovered => "recovered",
    };
    tx.execute(
        "UPDATE completed_workouts SET status = ?1, ended_at = ?2, elapsed_ms = ?3,
           paused_ms = ?4, format_version = ?5, data = ?6
         WHERE id = ?7",
        params![
            status,
            record.ended_at,
            i64::try_from(record.elapsed_ms).unwrap_or(i64::MAX),
            i64::try_from(record.paused_ms).unwrap_or(i64::MAX),
            CompletedWorkoutCodec::CURRENT,
            data,
            id
        ],
    )?;
    tx.execute(
        "DELETE FROM recording_journal WHERE completed_workout_id = ?1",
        [id],
    )?;
    Ok(())
}

/** Whether the completed workout `id` was recorded on this device; None if there is none */
pub(crate) fn recorded_here(tx: &Transaction<'_>, id: i64) -> Result<Option<bool>, StoreError> {
    Ok(tx
        .query_row(
            "SELECT recorded_here FROM completed_workouts WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}
