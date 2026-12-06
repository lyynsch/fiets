//! Merging a peer's changes: first into `sync_clock`, field by field (the higher version wins,
//! a tie goes to the greater site id), then each row whose fields changed is written into its
//! table from the clock. While that happens `sync_state.applying` is 1, so the triggers don't
//! record the peer's changes as this device's.

use std::collections::BTreeSet;

use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::Value;

use crate::error::StoreError;

use super::tables::{DELETED_EVENT, EXISTS, PLAN, PROFILE, WORKOUT, WORKOUT_TAG};
use super::Change;

const LOGGER_TARGET: &str = "SyncMerge";

/**
 * What a merge did.
 */
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MergeReport {
    /** Fields that won over what this device had */
    pub fields: usize,
    /** Rows written into their tables (inserted, changed or deleted) */
    pub rows: usize,
    /** Rows that couldn't be written, such as one with a value from a newer Fiets */
    pub skipped: usize,
}

/** A row's fields from the clock: its existence version and each group's values */
struct Fields {
    exists: Option<i64>,
    groups: Vec<(String, Vec<Value>)>,
}

impl Fields {
    fn alive(&self) -> Option<bool> {
        self.exists.map(|version| version % 2 == 1)
    }

    fn group(&self, name: &str) -> Option<&[Value]> {
        self.groups
            .iter()
            .find(|(group, _)| group == name)
            .map(|(_, values)| values.as_slice())
    }
}

/** What writing one row did */
enum Written {
    Changed,
    Unchanged,
    /** A workout that this device didn't have: its tags and plans may now be written */
    NewWorkout(String),
}

pub(crate) fn merge(tx: &Transaction<'_>, changes: &[Change]) -> Result<MergeReport, StoreError> {
    let mut report = MergeReport::default();
    let mut touched: BTreeSet<(String, String)> = BTreeSet::new();
    for change in changes {
        if wins(tx, change)? {
            tx.execute(
                "INSERT OR REPLACE INTO sync_clock
                   (entity, row_key, field, value, version, site_id, db_version)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)",
                params![
                    change.entity,
                    change.key,
                    change.field,
                    change.value,
                    change.version,
                    change.site
                ],
            )?;
            report.fields += 1;
            touched.insert((change.entity.clone(), change.key.clone()));
        }
    }
    if touched.is_empty() {
        return Ok(report);
    }

    tx.execute("UPDATE sync_state SET applying = 1", [])?;
    let mut queue: Vec<(String, String)> = Vec::new();
    // A workout before its tags and plans
    for entity in [PROFILE, WORKOUT, WORKOUT_TAG, PLAN, DELETED_EVENT] {
        queue.extend(touched.iter().filter(|(e, _)| e == entity).cloned());
    }
    let mut done: BTreeSet<(String, String)> = BTreeSet::new();
    let mut index = 0;
    while let Some((entity, key)) = queue.get(index).cloned() {
        index += 1;
        if !done.insert((entity.clone(), key.clone())) {
            continue;
        }
        match write_row(tx, &entity, &key)? {
            Some(Written::Unchanged) => {}
            Some(Written::Changed) => report.rows += 1,
            Some(Written::NewWorkout(sync_id)) => {
                report.rows += 1;
                queue.extend(dependents(tx, &sync_id)?);
            }
            None => report.skipped += 1,
        }
    }
    tx.execute("UPDATE sync_state SET applying = 0", [])?;
    Ok(report)
}

/** Whether a peer's field wins over this device's */
fn wins(tx: &Transaction<'_>, change: &Change) -> Result<bool, StoreError> {
    let local: Option<(i64, String)> = tx
        .query_row(
            "SELECT version, site_id FROM sync_clock
             WHERE entity = ?1 AND row_key = ?2 AND field = ?3",
            params![change.entity, change.key, change.field],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(match local {
        None => true,
        Some((version, site)) => (change.version, &change.site) > (version, &site),
    })
}

/**
 * Writes one row from the clock into its table, in a savepoint: a row that fails (a value the
 * schema refuses) is rolled back alone and counted as skipped (None).
 */
fn write_row(tx: &Transaction<'_>, entity: &str, key: &str) -> Result<Option<Written>, StoreError> {
    tx.execute_batch("SAVEPOINT sync_row")?;
    let fields = read_fields(tx, entity, key)?;
    let result = match entity {
        PROFILE => write_profile(tx, &fields),
        WORKOUT => write_workout(tx, key, &fields),
        WORKOUT_TAG => write_tag(tx, key, &fields),
        PLAN => write_plan(tx, key, &fields),
        DELETED_EVENT => write_deleted_event(tx, key, &fields),
        // From a newer Fiets: kept in the clock, for when this device knows it.
        _ => Ok(None),
    };
    match result {
        Ok(written) => {
            tx.execute_batch("RELEASE sync_row")?;
            if written.is_none() {
                log::warn!(target: LOGGER_TARGET, "Could not merge {entity} {key}: incomplete or unknown");
            }
            Ok(written)
        }
        Err(StoreError::Sqlite(e))
            if e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) =>
        {
            log::warn!(target: LOGGER_TARGET, "Could not merge {entity} {key}: {e}");
            tx.execute_batch("ROLLBACK TO sync_row; RELEASE sync_row")?;
            Ok(None)
        }
        Err(e) => {
            tx.execute_batch("ROLLBACK TO sync_row; RELEASE sync_row")?;
            Err(e)
        }
    }
}

fn read_fields(tx: &Transaction<'_>, entity: &str, key: &str) -> Result<Fields, StoreError> {
    let mut statement = tx.prepare(
        "SELECT field, value, version FROM sync_clock WHERE entity = ?1 AND row_key = ?2",
    )?;
    let rows = statement.query_map(params![entity, key], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, i64>(2)?,
        ))
    })?;
    let mut fields = Fields {
        exists: None,
        groups: Vec::new(),
    };
    for row in rows {
        let (field, value, version) = row?;
        if field == EXISTS {
            fields.exists = Some(version);
        } else if let Some(Value::Array(values)) =
            value.and_then(|v| serde_json::from_str::<Value>(&v).ok())
        {
            fields.groups.push((field, values));
        }
    }
    Ok(fields)
}

/** The workouts, tags and plans that refer to a workout this device just got */
fn dependents(tx: &Transaction<'_>, sync_id: &str) -> Result<Vec<(String, String)>, StoreError> {
    let mut statement = tx.prepare(
        "SELECT entity, row_key FROM sync_clock
         WHERE (entity = ?1 AND field = '' AND json_extract(row_key, '$[0]') = ?3)
            OR (entity = ?2 AND field = 'workout' AND json_extract(value, '$[0]') = ?3)",
    )?;
    let rows = statement.query_map(params![WORKOUT_TAG, PLAN, sync_id], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn write_profile(tx: &Transaction<'_>, fields: &Fields) -> Result<Option<Written>, StoreError> {
    if fields.alive() == Some(false) {
        tx.execute("DELETE FROM user_profile WHERE id = 1", [])?;
        return Ok(Some(Written::Changed));
    }
    let exists = tx
        .query_row("SELECT 1 FROM user_profile WHERE id = 1", [], |_| Ok(()))
        .optional()?
        .is_some();
    if !exists {
        let (Some(name), Some(date_format), Some(weight_unit), Some(updated_at)) = (
            text(fields, "name"),
            text(fields, "date_format"),
            text(fields, "weight_unit"),
            integer(fields, "updated_at"),
        ) else {
            return Ok(None);
        };
        tx.execute(
            "INSERT INTO user_profile (id, name, date_format, weight_unit, updated_at)
             VALUES (1, ?1, ?2, ?3, ?4)",
            params![name, date_format, weight_unit, updated_at],
        )?;
    }
    let mut changed = !exists;
    for column in ["name", "date_format", "weight_unit"] {
        if let Some(value) = text(fields, column) {
            changed |= set(tx, "user_profile", column, &value, "id", &1)?;
        }
    }
    for column in ["weight_g", "ftp_w", "updated_at"] {
        if fields.group(column).is_some() {
            changed |= set(
                tx,
                "user_profile",
                column,
                &integer(fields, column),
                "id",
                &1,
            )?;
        }
    }
    Ok(Some(changed_or_not(changed)))
}

fn write_workout(
    tx: &Transaction<'_>,
    sync_id: &str,
    fields: &Fields,
) -> Result<Option<Written>, StoreError> {
    let Some(alive) = fields.alive() else {
        return Ok(None);
    };
    if !alive {
        let deleted = tx.execute("DELETE FROM workouts WHERE sync_id = ?1", [sync_id])?;
        return Ok(Some(changed_or_not(deleted > 0)));
    }
    let exists = tx
        .query_row(
            "SELECT 1 FROM workouts WHERE sync_id = ?1",
            [sync_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    let blocks = fields.group("blocks").and_then(|values| match values {
        [Value::Number(format), Value::String(blocks), Value::Number(duration)] => {
            Some((format.as_i64()?, blocks.clone(), duration.as_i64()?))
        }
        _ => None,
    });
    if !exists {
        let (Some(name), Some((format, blocks, duration)), Some(imported_at)) = (
            text(fields, "name"),
            blocks.clone(),
            integer(fields, "imported_at"),
        ) else {
            return Ok(None);
        };
        // An imported file's hash comes along, so importing it here finds this workout.
        let source_hash = match sync_id.strip_prefix("file:") {
            Some(hash) => tx
                .query_row(
                    "SELECT 1 FROM workouts WHERE source_hash = ?1",
                    [hash],
                    |_| Ok(()),
                )
                .optional()?
                .is_none()
                .then_some(hash),
            None => None,
        };
        let created_key = source_hash.is_none().then_some(sync_id);
        tx.execute(
            "INSERT INTO workouts (sync_id, name, source_hash, created_key, format_version,
               blocks, duration_ms, imported_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                sync_id,
                name,
                source_hash,
                created_key,
                format,
                blocks,
                duration,
                imported_at
            ],
        )?;
    }
    let mut changed = !exists;
    if let Some(name) = text(fields, "name") {
        changed |= set(tx, "workouts", "name", &name, "sync_id", &sync_id)?;
    }
    if let Some((format, blocks, duration)) = blocks {
        changed |= tx.execute(
            "UPDATE workouts SET format_version = ?1, blocks = ?2, duration_ms = ?3
             WHERE sync_id = ?4
               AND NOT (format_version IS ?1 AND blocks IS ?2 AND duration_ms IS ?3)",
            params![format, blocks, duration, sync_id],
        )? > 0;
    }
    if fields.group("imported_at").is_some() {
        changed |= set(
            tx,
            "workouts",
            "imported_at",
            &integer(fields, "imported_at"),
            "sync_id",
            &sync_id,
        )?;
    }
    if fields.group("category").is_some() {
        changed |= set(
            tx,
            "workouts",
            "category",
            &text(fields, "category"),
            "sync_id",
            &sync_id,
        )?;
    }
    if let Some(plan_only) = integer(fields, "plan_only") {
        changed |= set(tx, "workouts", "plan_only", &plan_only, "sync_id", &sync_id)?;
    }
    Ok(Some(if exists {
        changed_or_not(changed)
    } else {
        Written::NewWorkout(sync_id.to_owned())
    }))
}

fn write_tag(
    tx: &Transaction<'_>,
    key: &str,
    fields: &Fields,
) -> Result<Option<Written>, StoreError> {
    let Ok(Value::Array(parts)) = serde_json::from_str::<Value>(key) else {
        return Ok(None);
    };
    let [Value::String(workout), Value::String(lower_tag)] = parts.as_slice() else {
        return Ok(None);
    };
    let Some(alive) = fields.alive() else {
        return Ok(None);
    };
    let Some(workout_id) = local_workout(tx, workout)? else {
        // Its workout is gone here, or comes later: written with it then.
        return Ok(Some(Written::Unchanged));
    };
    if !alive {
        let deleted = tx.execute(
            "DELETE FROM workout_tags WHERE workout_id = ?1 AND tag = ?2",
            params![workout_id, lower_tag],
        )?;
        return Ok(Some(changed_or_not(deleted > 0)));
    }
    let tag = text(fields, "tag").unwrap_or_else(|| lower_tag.clone());
    let changed = tx.execute(
        "INSERT INTO workout_tags (workout_id, tag) VALUES (?1, ?2)
         ON CONFLICT DO UPDATE SET tag = excluded.tag
           WHERE tag IS NOT excluded.tag COLLATE BINARY",
        params![workout_id, tag],
    )?;
    Ok(Some(changed_or_not(changed > 0)))
}

fn write_plan(
    tx: &Transaction<'_>,
    plan_key: &str,
    fields: &Fields,
) -> Result<Option<Written>, StoreError> {
    let Some(alive) = fields.alive() else {
        return Ok(None);
    };
    if !alive {
        let deleted = tx.execute(
            "DELETE FROM planned_workouts WHERE plan_key = ?1",
            [plan_key],
        )?;
        return Ok(Some(changed_or_not(deleted > 0)));
    }
    let intervals = fields.group("intervals").and_then(|values| match values {
        [event, planned_for, content, updated] => Some((
            event.as_i64(),
            planned_for.as_i64(),
            updated_text(content),
            updated_text(updated),
        )),
        _ => None,
    });
    // Two plans of the same intervals.icu event, pulled on two devices: the one with the
    // smaller key stays, on every device.
    if let Some((Some(event), ..)) = intervals {
        let other: Option<String> = tx
            .query_row(
                "SELECT plan_key FROM planned_workouts
                 WHERE intervals_event_id = ?1 AND plan_key != ?2",
                params![event, plan_key],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(other) = other {
            let loser = if plan_key < other.as_str() {
                other
            } else {
                plan_key.to_owned()
            };
            delete_as_local_change(tx, PLAN, &loser)?;
            tx.execute("DELETE FROM planned_workouts WHERE plan_key = ?1", [&loser])?;
            if loser == plan_key {
                return Ok(Some(Written::Changed));
            }
        }
    }
    let workout_id = match fields.group("workout") {
        Some([Value::String(sync_id)]) => local_workout(tx, sync_id)?,
        _ => None,
    };
    let exists = tx
        .query_row(
            "SELECT 1 FROM planned_workouts WHERE plan_key = ?1",
            [plan_key],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if !exists {
        let (Some(planned_for), Some(created_at)) = (
            integer(fields, "planned_for"),
            integer(fields, "created_at"),
        ) else {
            return Ok(None);
        };
        tx.execute(
            "INSERT INTO planned_workouts (plan_key, planned_for, created_at) VALUES (?1, ?2, ?3)",
            params![plan_key, planned_for, created_at],
        )?;
    }
    let mut changed = !exists;
    if let Some(planned_for) = integer(fields, "planned_for") {
        changed |= set(
            tx,
            "planned_workouts",
            "planned_for",
            &planned_for,
            "plan_key",
            &plan_key,
        )?;
    }
    if fields.group("workout").is_some() {
        changed |= set(
            tx,
            "planned_workouts",
            "workout_id",
            &workout_id,
            "plan_key",
            &plan_key,
        )?;
    }
    if fields.group("note").is_some() {
        changed |= set(
            tx,
            "planned_workouts",
            "note",
            &text(fields, "note"),
            "plan_key",
            &plan_key,
        )?;
    }
    if let Some(created_at) = integer(fields, "created_at") {
        changed |= set(
            tx,
            "planned_workouts",
            "created_at",
            &created_at,
            "plan_key",
            &plan_key,
        )?;
    }
    if let Some((event, planned_for, content, updated)) = intervals {
        changed |= tx.execute(
            "UPDATE planned_workouts SET intervals_event_id = ?1, synced_planned_for = ?2,
               synced_content = ?3, synced_updated = ?4
             WHERE plan_key = ?5 AND NOT (intervals_event_id IS ?1 AND synced_planned_for IS ?2
               AND synced_content IS ?3 AND synced_updated IS ?4)",
            params![event, planned_for, content, updated, plan_key],
        )? > 0;
    }
    Ok(Some(changed_or_not(changed)))
}

fn write_deleted_event(
    tx: &Transaction<'_>,
    key: &str,
    fields: &Fields,
) -> Result<Option<Written>, StoreError> {
    let (Ok(event), Some(alive)) = (key.parse::<i64>(), fields.alive()) else {
        return Ok(None);
    };
    let changed = if alive {
        tx.execute(
            "INSERT INTO intervals_deleted_events (event_id) VALUES (?1) ON CONFLICT DO NOTHING",
            [event],
        )?
    } else {
        tx.execute(
            "DELETE FROM intervals_deleted_events WHERE event_id = ?1",
            [event],
        )?
    };
    Ok(Some(changed_or_not(changed > 0)))
}

/**
 * Records the delete of a row as this device's own change, for the other devices to merge:
 * what a merge decides beyond the fields (one of two plans of an event) must reach them too.
 */
fn delete_as_local_change(tx: &Transaction<'_>, entity: &str, key: &str) -> Result<(), StoreError> {
    tx.execute("UPDATE sync_state SET db_version = db_version + 1", [])?;
    tx.execute(
        "INSERT INTO sync_clock (entity, row_key, field, value, version, site_id, db_version)
         VALUES (?1, ?2, '', NULL, 2, (SELECT site_id FROM sync_state),
                 (SELECT db_version FROM sync_state))
         ON CONFLICT DO UPDATE SET
           version = CASE WHEN version % 2 = 1 THEN version + 1 ELSE version END,
           site_id = excluded.site_id, db_version = excluded.db_version",
        params![entity, key],
    )?;
    Ok(())
}

fn local_workout(tx: &Transaction<'_>, sync_id: &str) -> Result<Option<i64>, StoreError> {
    Ok(tx
        .query_row(
            "SELECT id FROM workouts WHERE sync_id = ?1",
            [sync_id],
            |row| row.get(0),
        )
        .optional()?)
}

/** Sets one column of the row where `key_column` is `key`, if it differs. Whether it did. */
fn set(
    tx: &Transaction<'_>,
    table: &str,
    column: &str,
    value: &dyn rusqlite::ToSql,
    key_column: &str,
    key: &dyn rusqlite::ToSql,
) -> Result<bool, StoreError> {
    let changed = tx.execute(
        &format!("UPDATE {table} SET {column} = ?1 WHERE {key_column} = ?2 AND {column} IS NOT ?1"),
        params![value, key],
    )?;
    Ok(changed > 0)
}

/** A one-value group's text, None for null or a group this device doesn't have */
fn text(fields: &Fields, group: &str) -> Option<String> {
    match fields.group(group) {
        Some([Value::String(text)]) => Some(text.clone()),
        _ => None,
    }
}

/** A one-value group's integer, None for null or a group this device doesn't have */
fn integer(fields: &Fields, group: &str) -> Option<i64> {
    match fields.group(group) {
        Some([value]) => value.as_i64(),
        _ => None,
    }
}

fn updated_text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn changed_or_not(changed: bool) -> Written {
    if changed {
        Written::Changed
    } else {
        Written::Unchanged
    }
}
