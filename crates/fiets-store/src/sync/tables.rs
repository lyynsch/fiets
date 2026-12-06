//! Which tables sync between devices, and the triggers that record every local change to them
//! in `sync_clock`. Part of schema version 2: once released, never edited. A change is a
//! migration that drops the triggers and creates new ones.
//!
//! Each synced row is an entity (`ENTITIES`) with a key every device agrees on (a UUID, never
//! the local integer id) and its columns in groups. A group changes as a whole: a workout's
//! blocks, their format and their duration can't be mixed from two devices' edits.

/** How a column group is written into `sync_clock.value`: a JSON array, `{r}` the row */
pub(crate) struct Group {
    pub name: &'static str,
    /** What an UPDATE of the row must change for the group to count as changed */
    pub columns: &'static [&'static str],
    /** SQL giving the JSON array; `{r}` is NEW or OLD */
    pub value: &'static str,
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
}

pub(crate) const PROFILE: &str = "profile";
pub(crate) const WORKOUT: &str = "workout";
pub(crate) const WORKOUT_TAG: &str = "workout_tag";
pub(crate) const PLAN: &str = "plan";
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
        }
    };
}

/**
 * Every synced table, in the order a merge writes them: a workout before its tags and plans.
 * What stays on one device: the rides (intervals.icu has them), the recording journal, the
 * intervals.icu account and uploads (each device's own connection) and the last devices.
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
            },
            single!("imported_at"),
            single!("category"),
            single!("plan_only"),
        ],
    },
    Entity {
        name: WORKOUT_TAG,
        table: "workout_tags",
        key: "json_array((SELECT sync_id FROM workouts WHERE id = {r}.workout_id), lower({r}.tag))",
        keyed: "(SELECT sync_id FROM workouts WHERE id = {r}.workout_id) IS NOT NULL",
        groups: &[single!("tag")],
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
                ],
                value: "json_array({r}.intervals_event_id, {r}.synced_planned_for, \
                        {r}.synced_content, {r}.synced_updated)",
            },
        ],
    },
    Entity {
        name: DELETED_EVENT,
        table: "intervals_deleted_events",
        key: "CAST({r}.event_id AS TEXT)",
        keyed: "1",
        groups: &[],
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
    pub(crate) fn key_sql(&self, r: &str) -> String {
        self.key.replace("{r}", r)
    }

    fn keyed_sql(&self, r: &str) -> String {
        self.keyed.replace("{r}", r)
    }
}

/** True unless a merge is writing a peer's changes */
const LOCAL_WRITE: &str = "(SELECT applying FROM sync_state) = 0";
const NEXT_VERSION: &str = "UPDATE sync_state SET db_version = db_version + 1;";
const SITE: &str = "(SELECT site_id FROM sync_state)";
const DB_VERSION: &str = "(SELECT db_version FROM sync_state)";

/**
 * The triggers of every synced table, which record each local insert, update and delete in
 * `sync_clock`: a field's version goes up by one on each change, the row's existence (field
 * `EXISTS`) becomes odd on an insert and even on a delete. While a merge writes a peer's
 * changes (`sync_state.applying`), they record nothing.
 */
pub(crate) fn triggers_sql() -> String {
    let mut sql = String::new();
    for entity in ENTITIES {
        sql.push_str(&insert_trigger(entity));
        for group in entity.groups {
            sql.push_str(&update_trigger(entity, group));
        }
        sql.push_str(&delete_trigger(entity));
    }
    sql
}

/**
 * Records what is already there, for a database from before: each row as inserted by this
 * device, at db_version 1.
 */
pub(crate) fn backfill_sql() -> String {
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
        for group in entity.groups {
            sql.push_str(&format!(
                "INSERT INTO sync_clock (entity, row_key, field, value, version, site_id, db_version)
                 SELECT '{name}', {key}, '{field}', {value}, 1, {SITE}, 1 FROM {table} WHERE {keyed};\n",
                name = entity.name,
                table = entity.table,
                field = group.name,
                value = group.value_sql(entity.table),
            ));
        }
    }
    sql.push_str("UPDATE sync_state SET db_version = 1;\n");
    sql
}

fn insert_trigger(entity: &Entity) -> String {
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
    for group in entity.groups {
        body.push_str(&clock_write(entity, group, &key, "NEW"));
    }
    format!(
        "CREATE TRIGGER sync_{table}_insert AFTER INSERT ON {table}
         WHEN {LOCAL_WRITE} AND {keyed}
         BEGIN
         {body}END;\n",
        table = entity.table,
        keyed = entity.keyed_sql("NEW"),
    )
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
         WHEN {LOCAL_WRITE} AND {keyed} AND ({changed})
         BEGIN
         {NEXT_VERSION}
         {write}END;\n",
        table = entity.table,
        field = group.name,
        columns = group.columns.join(", "),
        keyed = entity.keyed_sql("NEW"),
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
           VALUES ('{name}', {key}, '{field}', {value}, 1, {SITE}, {DB_VERSION})
           ON CONFLICT DO UPDATE SET value = excluded.value, version = version + 1,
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
