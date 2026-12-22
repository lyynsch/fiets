//! Which tables sync between devices, and the triggers that record every local change to them
//! in `sync_clock`. What a released schema version syncs is never edited: a group added later
//! says the version it came with (`since`), and that version's migration drops the triggers
//! and creates them anew, so an older migration still makes what it made when released.
//!
//! Each synced row is an entity (`ENTITIES`) with a key every device agrees on (a UUID, never
//! the local integer id) and its columns in groups. A group changes as a whole: a workout's
//! blocks, their format and their duration can't be mixed from two devices' edits.
//!
//! A group's version is a hybrid logical clock (`sync_state.hlc`): wall-clock ms times 65536
//! plus a counter, never less than any version this device has seen. So the latest edit wins,
//! and a device whose clock is behind still writes after what it merged. A row's existence
//! (`EXISTS`) is versioned by its causal length instead: odd while the row exists, one more on
//! each delete or insert, so a delete wins over an edit made before it was seen.

/** How a column group is written into `sync_clock.value`: a JSON array, `{r}` the row */
pub(crate) struct Group {
    pub name: &'static str,
    /** What an UPDATE of the row must change for the group to count as changed */
    pub columns: &'static [&'static str],
    /** SQL giving the JSON array; `{r}` is NEW or OLD */
    pub value: &'static str,
    /** The schema version that syncs it first */
    pub since: u32,
}

/** A synced table */
pub(crate) struct Entity {
    /** Its name in `sync_clock.entity` and in the files */
    pub name: &'static str,
    pub table: &'static str,
    /** SQL giving the row's key; `{r}` is NEW or OLD */
    pub key: &'static str,
    /** SQL that is true when the row can be keyed: a tag whose workout is gone can't */
    pub keyed: &'static str,
    pub groups: &'static [Group],
    /** SQL giving the unix ms an existing row was last changed, for the first versions */
    pub changed_at: &'static str,
}

pub(crate) const PROFILE: &str = "profile";
pub(crate) const WORKOUT: &str = "workout";
pub(crate) const WORKOUT_TAG: &str = "workout_tag";
pub(crate) const PLAN: &str = "plan";
pub(crate) const RIDE: &str = "ride";
pub(crate) const INTERVALS_ATHLETE: &str = "intervals_athlete";
pub(crate) const DEVICE: &str = "device";
pub(crate) const DELETED_EVENT: &str = "deleted_event";

/** The field that says whether the row exists: odd while it does, even once deleted */
pub(crate) const EXISTS: &str = "";

/** A group of one column, its value `[column]` */
macro_rules! single {
    ($column:literal) => {
        Group {
            name: $column,
            columns: &[$column],
            value: "",
            since: 2,
        }
    };
}

/**
 * Every synced table, in the order a merge writes them: a workout before its tags and plans,
 * a plan before its rides. What stays on one device: a ride's record (its series: only its
 * summary syncs), the recording journal, the intervals.icu connection and uploads (each
 * device's own token; only whose account it is syncs) and the last devices.
 */
pub(crate) const ENTITIES: &[Entity] = &[
    Entity {
        name: PROFILE,
        table: "user_profile",
        key: "CAST({r}.id AS TEXT)",
        keyed: "1",
        groups: &[
            single!("name"),
            single!("weight_g"),
            single!("ftp_w"),
            single!("date_format"),
            single!("weight_unit"),
            single!("updated_at"),
        ],
        changed_at: "{r}.updated_at",
    },
    Entity {
        name: WORKOUT,
        table: "workouts",
        // NEW.sync_id is still NULL in the insert trigger that sets it
        key: "coalesce({r}.sync_id, (SELECT sync_id FROM workouts WHERE id = {r}.id))",
        keyed: "1",
        groups: &[
            single!("name"),
            Group {
                name: "blocks",
                columns: &["format_version", "blocks", "duration_ms"],
                value: "json_array({r}.format_version, {r}.blocks, {r}.duration_ms)",
                since: 2,
            },
            single!("imported_at"),
            single!("category"),
            single!("plan_only"),
            Group {
                name: "recipe",
                columns: &["recipe_id", "recipe_minutes"],
                value: "",
                since: 3,
            },
            Group {
                name: "cues",
                columns: &["cues_format_version", "cues"],
                value: "",
                since: 4,
            },
        ],
        changed_at: "{r}.imported_at",
    },
    Entity {
        name: WORKOUT_TAG,
        table: "workout_tags",
        key: "json_array((SELECT sync_id FROM workouts WHERE id = {r}.workout_id), lower({r}.tag))",
        keyed: "(SELECT sync_id FROM workouts WHERE id = {r}.workout_id) IS NOT NULL",
        groups: &[single!("tag")],
        changed_at: "(SELECT imported_at FROM workouts WHERE id = {r}.workout_id)",
    },
    Entity {
        name: PLAN,
        table: "planned_workouts",
        key: "{r}.plan_key",
        keyed: "1",
        groups: &[
            single!("planned_for"),
            Group {
                name: "workout",
                columns: &["workout_id"],
                value: "json_array((SELECT sync_id FROM workouts WHERE id = {r}.workout_id))",
                since: 2,
            },
            single!("note"),
            single!("created_at"),
            Group {
                name: "intervals",
                columns: &[
                    "intervals_event_id",
                    "synced_planned_for",
                    "synced_content",
                    "synced_updated",
                    "intervals_athlete_id",
                ],
                value: "json_array({r}.intervals_event_id, {r}.synced_planned_for, \
                        {r}.synced_content, {r}.synced_updated, {r}.intervals_athlete_id)",
                since: 2,
            },
        ],
        changed_at: "{r}.created_at",
    },
    Entity {
        name: RIDE,
        table: "completed_workouts",
        key: "{r}.recording_id",
        // A ride still recording isn't one yet: it appears once its record is filed.
        keyed: "{r}.status != 'recording'",
        groups: &[
            Group {
                name: "ride",
                columns: &[
                    "started_at",
                    "ended_at",
                    "status",
                    "elapsed_ms",
                    "paused_ms",
                ],
                value: "json_array({r}.started_at, {r}.ended_at, {r}.status, {r}.elapsed_ms, \
                        {r}.paused_ms)",
                since: 2,
            },
            Group {
                name: "workout",
                columns: &["workout_id"],
                value: "json_array((SELECT sync_id FROM workouts WHERE id = {r}.workout_id))",
                since: 2,
            },
            Group {
                name: "plan",
                columns: &["planned_workout_id"],
                value: "json_array((SELECT plan_key FROM planned_workouts \
                        WHERE id = {r}.planned_workout_id))",
                since: 2,
            },
            single!("perceived_effort"),
        ],
        changed_at: "coalesce({r}.ended_at, {r}.started_at)",
    },
    Entity {
        name: INTERVALS_ATHLETE,
        table: "intervals_account",
        key: "CAST({r}.id AS TEXT)",
        keyed: "1",
        groups: &[Group {
            name: "athlete",
            columns: &["athlete_id", "athlete_name"],
            value: "",
            since: 2,
        }],
        // A device that is no longer connected loses a first sync to one that is.
        changed_at: "CASE WHEN {r}.connected = 1 THEN {r}.connected_at ELSE 0 END",
    },
    Entity {
        name: DEVICE,
        table: "sync_devices",
        key: "{r}.site_id",
        keyed: "1",
        groups: &[single!("name")],
        changed_at: "0",
    },
    Entity {
        name: DELETED_EVENT,
        table: "intervals_deleted_events",
        key: "CAST({r}.event_id AS TEXT)",
        keyed: "1",
        groups: &[single!("athlete_id")],
        changed_at: "0",
    },
];

impl Group {
    /** The SQL for the group's JSON value of row `r` */
    pub(crate) fn value_sql(&self, r: &str) -> String {
        if self.value.is_empty() {
            let columns: Vec<String> = self.columns.iter().map(|c| format!("{r}.{c}")).collect();
            format!("json_array({})", columns.join(", "))
        } else {
            self.value.replace("{r}", r)
        }
    }
}

impl Entity {
    /** The groups schema `version` syncs */
    pub(crate) fn groups_of(&self, version: u32) -> impl Iterator<Item = &Group> {
        self.groups
            .iter()
            .filter(move |group| group.since <= version)
    }

    pub(crate) fn key_sql(&self, r: &str) -> String {
        self.key.replace("{r}", r)
    }

    fn keyed_sql(&self, r: &str) -> String {
        self.keyed.replace("{r}", r)
    }

    fn changed_at_sql(&self, r: &str) -> String {
        self.changed_at.replace("{r}", r)
    }

    /** Whether a row can become keyed by an update (a ride once its record is filed) */
    fn appears_by_update(&self) -> bool {
        self.name == RIDE
    }
}

/** True unless a merge is writing a peer's changes */
const LOCAL_WRITE: &str = "(SELECT applying FROM sync_state) = 0";
/** Unix ms, in SQL */
pub(crate) const NOW_MS: &str = "CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)";
/** A hybrid logical clock's value counts in steps of this per ms */
pub(crate) const HLC_PER_MS: i64 = 65536;
/** The next local change: its db_version, and a clock value later than any seen */
const NEXT_VERSION: &str = "UPDATE sync_state SET db_version = db_version + 1,
  hlc = max(hlc + 1, CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER) * 65536);";
const SITE: &str = "(SELECT site_id FROM sync_state)";
const DB_VERSION: &str = "(SELECT db_version FROM sync_state)";
const HLC: &str = "(SELECT hlc FROM sync_state)";

/**
 * The triggers of every synced table, which record each local insert, update and delete in
 * `sync_clock`: a field's version becomes the clock's next value on each change, the row's
 * existence (field `EXISTS`) becomes odd on an insert and even on a delete. While a merge
 * writes a peer's changes (`sync_state.applying`), they record nothing.
 */
pub(crate) fn triggers_sql(version: u32) -> String {
    let mut sql = String::new();
    for entity in ENTITIES {
        sql.push_str(&insert_trigger(entity, version));
        if entity.appears_by_update() {
            sql.push_str(&appear_trigger(entity, version));
        }
        for group in entity.groups_of(version) {
            sql.push_str(&update_trigger(entity, group));
        }
        sql.push_str(&delete_trigger(entity));
    }
    sql
}

/** Drops every trigger `triggers_sql` made, whichever version's they are */
pub(crate) fn drop_triggers_sql(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<String> {
    let mut statement = tx.prepare(
        "SELECT name FROM sqlite_schema WHERE type = 'trigger' AND name LIKE 'sync\\_%' ESCAPE '\\'",
    )?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(names
        .iter()
        .map(|name| format!("DROP TRIGGER \"{name}\";\n"))
        .collect())
}

/**
 * Records what is already there, for a database from before: each row as inserted by this
 * device, at db_version 1, each group versioned by when the row was last changed, so on a
 * first sync the device that changed it last wins. The clock starts after all of them.
 */
pub(crate) fn backfill_sql(version: u32) -> String {
    let mut sql = String::new();
    for entity in ENTITIES {
        let key = entity.key_sql(entity.table);
        let keyed = entity.keyed_sql(entity.table);
        sql.push_str(&format!(
            "INSERT INTO sync_clock (entity, row_key, field, value, version, site_id, db_version)
             SELECT '{name}', {key}, '', NULL, 1, {SITE}, 1 FROM {table} WHERE {keyed};\n",
            name = entity.name,
            table = entity.table,
        ));
        for group in entity.groups_of(version) {
            sql.push_str(&format!(
                "INSERT INTO sync_clock (entity, row_key, field, value, version, site_id, db_version)
                 SELECT '{name}', {key}, '{field}', {value},
                   max(coalesce({changed_at}, 0), 0) * {HLC_PER_MS}, {SITE}, 1
                 FROM {table} WHERE {keyed};\n",
                name = entity.name,
                table = entity.table,
                field = group.name,
                value = group.value_sql(entity.table),
                changed_at = entity.changed_at_sql(entity.table),
            ));
        }
    }
    sql.push_str(&format!(
        "UPDATE sync_state SET db_version = 1, hlc = max(hlc, {NOW_MS} * {HLC_PER_MS},
           coalesce((SELECT max(version) FROM sync_clock WHERE field != ''), 0));\n"
    ));
    sql
}

fn insert_trigger(entity: &Entity, version: u32) -> String {
    format!(
        "CREATE TRIGGER sync_{table}_insert AFTER INSERT ON {table}
         WHEN {LOCAL_WRITE} AND {keyed}
         BEGIN
         {body}END;\n",
        table = entity.table,
        keyed = entity.keyed_sql("NEW"),
        body = appear_body(entity, version),
    )
}

/** A row that becomes keyed by an update is recorded whole, as if it was inserted then */
fn appear_trigger(entity: &Entity, version: u32) -> String {
    format!(
        "CREATE TRIGGER sync_{table}_appear AFTER UPDATE ON {table}
         WHEN {LOCAL_WRITE} AND {keyed} AND NOT ({was_keyed})
         BEGIN
         {body}END;\n",
        table = entity.table,
        keyed = entity.keyed_sql("NEW"),
        was_keyed = entity.keyed_sql("OLD"),
        body = appear_body(entity, version),
    )
}

/** Records the row `NEW` as existing, with all its groups */
fn appear_body(entity: &Entity, version: u32) -> String {
    let mut body = String::new();
    if entity.name == WORKOUT {
        // Every device knows a workout by its sync id. An imported file's is its hash, so the
        // same file imported on two devices is one workout; made in the editor, its key.
        body.push_str(
            "UPDATE workouts SET sync_id = CASE
                 WHEN NEW.source_hash IS NOT NULL AND NOT EXISTS
                   (SELECT 1 FROM workouts WHERE sync_id = 'file:' || NEW.source_hash)
                 THEN 'file:' || NEW.source_hash
                 ELSE coalesce(NEW.created_key, lower(hex(randomblob(16)))) END
               WHERE id = NEW.id AND sync_id IS NULL;\n",
        );
    }
    let key = entity.key_sql("NEW");
    body.push_str(NEXT_VERSION);
    body.push_str(&format!(
        "\nINSERT INTO sync_clock (entity, row_key, field, value, version, site_id, db_version)
           VALUES ('{name}', {key}, '', NULL, 1, {SITE}, {DB_VERSION})
           ON CONFLICT DO UPDATE SET
             version = CASE WHEN version % 2 = 0 THEN version + 1 ELSE version END,
             site_id = excluded.site_id, db_version = excluded.db_version;\n",
        name = entity.name,
    ));
    for group in entity.groups_of(version) {
        body.push_str(&clock_write(entity, group, &key, "NEW"));
    }
    body
}

fn update_trigger(entity: &Entity, group: &Group) -> String {
    let changed: Vec<String> = group
        .columns
        .iter()
        .map(|c| format!("OLD.{c} IS NOT NEW.{c}"))
        .collect();
    let key = entity.key_sql("NEW");
    format!(
        "CREATE TRIGGER sync_{table}_{field} AFTER UPDATE OF {columns} ON {table}
         WHEN {LOCAL_WRITE} AND {keyed} AND {was_keyed} AND ({changed})
         BEGIN
         {NEXT_VERSION}
         {write}END;\n",
        table = entity.table,
        field = group.name,
        columns = group.columns.join(", "),
        keyed = entity.keyed_sql("NEW"),
        was_keyed = entity.keyed_sql("OLD"),
        changed = changed.join(" OR "),
        write = clock_write(entity, group, &key, "NEW"),
    )
}

fn delete_trigger(entity: &Entity) -> String {
    format!(
        "CREATE TRIGGER sync_{table}_delete AFTER DELETE ON {table}
         WHEN {LOCAL_WRITE} AND {keyed}
         BEGIN
         {NEXT_VERSION}
         INSERT INTO sync_clock (entity, row_key, field, value, version, site_id, db_version)
           VALUES ('{name}', {key}, '', NULL, 2, {SITE}, {DB_VERSION})
           ON CONFLICT DO UPDATE SET
             version = CASE WHEN version % 2 = 1 THEN version + 1 ELSE version END,
             site_id = excluded.site_id, db_version = excluded.db_version;
         END;\n",
        table = entity.table,
        name = entity.name,
        keyed = entity.keyed_sql("OLD"),
        key = entity.key_sql("OLD"),
    )
}

fn clock_write(entity: &Entity, group: &Group, key: &str, r: &str) -> String {
    format!(
        "INSERT INTO sync_clock (entity, row_key, field, value, version, site_id, db_version)
           VALUES ('{name}', {key}, '{field}', {value}, {HLC}, {SITE}, {DB_VERSION})
           ON CONFLICT DO UPDATE SET value = excluded.value, version = excluded.version,
             site_id = excluded.site_id, db_version = excluded.db_version;\n",
        name = entity.name,
        field = group.name,
        value = group.value_sql(r),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_group_has_its_columns() {
        for entity in ENTITIES {
            for group in entity.groups {
                assert!(!group.columns.is_empty(), "{}.{}", entity.name, group.name);
            }
        }
    }
}
