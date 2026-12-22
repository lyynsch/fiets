use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use fiets_workout::validation::{validate_blocks, validate_cues};
use fiets_workout::workout_parser::{fitting_cues, Block, Cue, Workout};

use crate::codec::block::{BlocksCodec, StoredBlocks};
use crate::codec::{cues::CuesCodec, Codec};
use crate::database::{unix_ms_now, Database};
use crate::error::StoreError;
use crate::retry::RetryPolicy;

/**
 * The workouts the rider can choose from: imported from files, or made in the editor. Each
 * imported file is kept once, recognized by its bytes (`source_hash`), so importing it again
 * returns the workout that is already there, with its current name and blocks.
 */
#[derive(Clone)]
pub struct WorkoutLibrary {
    database: Database,
}

/** A library workout's id, the `workouts` row's */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorkoutId(pub i64);

/**
 * A library workout without its blocks: what the list shows. Read from the columns alone, so a
 * workout stored in a format this Fiets can't read still shows up.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryEntry {
    pub id: WorkoutId,
    pub name: String,
    /** The whole workout, its blocks back to back */
    pub duration_ms: u64,
    /** Unix ms */
    pub imported_at: i64,
    pub labels: WorkoutLabels,
    /** The built-in workout it was made from, while its blocks are still that one's */
    pub recipe: Option<RecipeLink>,
}

/**
 * Which built-in workout a workout was made from, and at what length: changing the length
 * makes its blocks again. Its blocks changed in the editor, it is no longer the built-in one's.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeLink {
    pub recipe_id: String,
    pub minutes: u32,
}

/**
 * How the rider sorts a workout: its category, if they gave it one, and their own tags, by
 * name. A file brings neither.
 */
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkoutLabels {
    pub category: Option<WorkoutCategory>,
    pub tags: Vec<String>,
}

/**
 * What kind of training a workout is.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkoutCategory {
    Recovery,
    Endurance,
    Tempo,
    SweetSpot,
    Threshold,
    Vo2Max,
    Anaerobic,
    Sprint,
}

impl WorkoutCategory {
    /** The `category` column's value, which never changes */
    pub(crate) fn column(self) -> &'static str {
        match self {
            WorkoutCategory::Recovery => "recovery",
            WorkoutCategory::Endurance => "endurance",
            WorkoutCategory::Tempo => "tempo",
            WorkoutCategory::SweetSpot => "sweet_spot",
            WorkoutCategory::Threshold => "threshold",
            WorkoutCategory::Vo2Max => "vo2_max",
            WorkoutCategory::Anaerobic => "anaerobic",
            WorkoutCategory::Sprint => "sprint",
        }
    }

    fn from_column(value: &str) -> Option<WorkoutCategory> {
        match value {
            "recovery" => Some(WorkoutCategory::Recovery),
            "endurance" => Some(WorkoutCategory::Endurance),
            "tempo" => Some(WorkoutCategory::Tempo),
            "sweet_spot" => Some(WorkoutCategory::SweetSpot),
            "threshold" => Some(WorkoutCategory::Threshold),
            "vo2_max" => Some(WorkoutCategory::Vo2Max),
            "anaerobic" => Some(WorkoutCategory::Anaerobic),
            "sprint" => Some(WorkoutCategory::Sprint),
            // The schema allows nothing else.
            _ => None,
        }
    }
}

/**
 * A library workout with its blocks and cues.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryWorkout {
    pub entry: LibraryEntry,
    pub blocks: Vec<Block>,
    pub cues: Vec<Cue>,
}

impl LibraryWorkout {
    /** The workout to ride: its name, blocks and cues */
    pub fn workout(&self) -> Workout {
        Workout {
            name: self.entry.name.clone(),
            blocks: self.blocks.clone(),
            cues: self.cues.clone(),
        }
    }
}

/**
 * Cues as their columns `cues_format_version` and `cues`: both NULL for none, so a workout
 * without cues is stored as before they were.
 */
pub(crate) fn encode_cues(cues: &[Cue]) -> Result<(Option<u32>, Option<String>), StoreError> {
    if cues.is_empty() {
        return Ok((None, None));
    }
    Ok((
        Some(CuesCodec::CURRENT),
        Some(CuesCodec::encode(&cues.to_vec())?),
    ))
}

/** What `encode_cues` stored, none for NULL */
pub(crate) fn decode_cues(
    format_version: Option<u32>,
    cues: Option<String>,
) -> Result<Vec<Cue>, StoreError> {
    match (format_version, cues) {
        (Some(version), Some(cues)) => Ok(CuesCodec::decode(version, &cues)?),
        _ => Ok(vec![]),
    }
}

const ENTRY_COLUMNS: &str =
    "id, name, duration_ms, imported_at, category, recipe_id, recipe_minutes";

/** In an UPDATE of a workout: whether its stored blocks are the new ones (?3, in format ?2) */
const SAME_BLOCKS: &str = "(blocks = ?3 AND format_version = ?2)";

/** Mirrored by the editor (`workoutEditor.models.ts`), so what it accepts can be saved */
const MAX_TAGS: usize = 20;
const MAX_TAG_CHARS: usize = 30;

impl WorkoutLibrary {
    pub(crate) fn new(database: Database) -> WorkoutLibrary {
        WorkoutLibrary { database }
    }

    /**
     * Adds `workout`, parsed from `source` (the file's bytes). A file imported before isn't
     * added again: its existing entry comes back, with the name it has now. (If it was
     * imported before Fiets kept cues, it takes the file's cues now.) Repeating the call (a
     * retry) can't add it twice either.
     */
    pub async fn import(
        &self,
        source: &[u8],
        workout: &Workout,
    ) -> Result<LibraryEntry, StoreError> {
        let source_hash = source_hash(source);
        let blocks = StoredBlocks::of(&workout.blocks)?;
        let (cues_format_version, cues) =
            encode_cues(&fitting_cues(&workout.blocks, workout.cues.clone()))?;
        let name = workout.name.clone();
        // A file's durations saturate at u64::MAX, more than an INTEGER holds.
        let duration_ms = i64::try_from(workout.duration_ms()).unwrap_or(i64::MAX);
        let imported_at = unix_ms_now();

        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                // An imported workout keeps its file's blocks (`update` unlinks it otherwise),
                // so the file's cues still fit them.
                tx.execute(
                    "INSERT INTO workouts
                       (name, source_hash, format_version, blocks, duration_ms, imported_at,
                        cues_format_version, cues)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT (source_hash) DO UPDATE
                       SET cues_format_version = excluded.cues_format_version,
                           cues = excluded.cues
                       WHERE workouts.cues IS NULL AND excluded.cues IS NOT NULL",
                    params![
                        name,
                        source_hash,
                        blocks.version,
                        blocks.json,
                        duration_ms,
                        imported_at,
                        cues_format_version,
                        cues
                    ],
                )?;
                let entry = tx.query_row(
                    &format!("SELECT {ENTRY_COLUMNS} FROM workouts WHERE source_hash = ?1"),
                    [&source_hash],
                    entry_from_row,
                )?;
                with_tags(tx, entry)
            })
            .await
    }

    /**
     * Adds a workout made in the editor. Its name is trimmed and mustn't be empty, its blocks
     * must pass `validate_blocks`, and its tags are kept as `Edited::of` says. Repeating the
     * call (a retry) can't add it twice.
     */
    pub async fn create(
        &self,
        workout: &Workout,
        labels: &WorkoutLabels,
    ) -> Result<LibraryEntry, StoreError> {
        let created_key = Uuid::new_v4().to_string();
        let Edited {
            name,
            blocks,
            duration_ms,
            cues_format_version,
            cues,
            category,
            tags,
        } = Edited::of(workout, labels)?;
        let imported_at = unix_ms_now();

        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "INSERT INTO workouts
                       (name, created_key, format_version, blocks, duration_ms, imported_at,
                        category, cues_format_version, cues)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                     ON CONFLICT (created_key) DO NOTHING",
                    params![
                        name,
                        created_key,
                        blocks.version,
                        blocks.json,
                        duration_ms,
                        imported_at,
                        category,
                        cues_format_version,
                        cues
                    ],
                )?;
                let entry = tx.query_row(
                    &format!("SELECT {ENTRY_COLUMNS} FROM workouts WHERE created_key = ?1"),
                    [&created_key],
                    entry_from_row,
                )?;
                set_tags(tx, entry.id, &tags)?;
                with_tags(tx, entry)
            })
            .await
    }

    /**
     * Adds a copy of a workout to the library, with its name, blocks, cues and labels: a plan's own
     * workout from intervals.icu, which isn't in the library, or a library one. The copy is a
     * workout of its own, as if made in the editor; the original and its plans stay as they
     * are. Repeating the call (a retry) can't add it twice.
     */
    pub async fn copy_to_library(&self, id: WorkoutId) -> Result<LibraryEntry, StoreError> {
        let created_key = Uuid::new_v4().to_string();
        let imported_at = unix_ms_now();

        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                let copied = tx.execute(
                    "INSERT INTO workouts
                       (name, created_key, format_version, blocks, duration_ms, imported_at,
                        category, recipe_id, recipe_minutes, cues_format_version, cues)
                     SELECT name, ?2, format_version, blocks, duration_ms, ?3, category,
                            recipe_id, recipe_minutes, cues_format_version, cues
                       FROM workouts WHERE id = ?1
                     ON CONFLICT (created_key) DO NOTHING",
                    params![id.0, created_key, imported_at],
                )?;
                let entry = tx
                    .query_row(
                        &format!("SELECT {ENTRY_COLUMNS} FROM workouts WHERE created_key = ?1"),
                        [&created_key],
                        entry_from_row,
                    )
                    .optional()?
                    .ok_or(StoreError::WorkoutNotFound(id.0))?;
                if copied > 0 {
                    tx.execute(
                        "INSERT INTO workout_tags (workout_id, tag)
                         SELECT ?2, tag FROM workout_tags WHERE workout_id = ?1",
                        params![id.0, entry.id.0],
                    )?;
                }
                with_tags(tx, entry)
            })
            .await
    }

    /**
     * Adds a workout made from a built-in one to the library, linked to it, so its length can
     * be changed later (`remake`). Repeating the call (a retry) can't add it twice.
     */
    pub async fn add_from_recipe(
        &self,
        workout: &Workout,
        category: Option<WorkoutCategory>,
        link: &RecipeLink,
    ) -> Result<LibraryEntry, StoreError> {
        let made = FromRecipe::of(workout, category, link)?;
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                let id = insert_from_recipe(tx, &made, false)?;
                find_entry(tx, id)
            })
            .await
    }

    /**
     * Adds a workout made from a built-in one outside the library, to ride it without saving
     * it: the ride has a workout and a name. Unused, it stays a day, so it is still there when
     * the ride starts, then goes at the next clean-up (`remove_unused_plan_workouts`).
     */
    pub async fn add_unlisted_from_recipe(
        &self,
        workout: &Workout,
        category: Option<WorkoutCategory>,
        link: &RecipeLink,
    ) -> Result<WorkoutId, StoreError> {
        let made = FromRecipe::of(workout, category, link)?;
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                crate::planned_workouts::remove_unused_plan_workouts(tx)?;
                insert_from_recipe(tx, &made, true)
            })
            .await
    }

    /**
     * Replaces the blocks of a workout made from a built-in one with the ones made at another
     * length (`link.minutes`); its name and labels stay. Its plans ride the new blocks. One whose
     * blocks were changed since, or that came from another built-in workout, is refused with
     * `StoreError::NotFromRecipe`.
     */
    pub async fn remake(
        &self,
        id: WorkoutId,
        workout: &Workout,
        link: &RecipeLink,
    ) -> Result<LibraryWorkout, StoreError> {
        let (blocks, duration_ms) = encode_valid(&workout.blocks)?;
        let link = link.clone();
        let decoded = workout.blocks.clone();
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                remake_in(tx, id, &blocks, duration_ms, &link)?;
                let entry = find_entry(tx, id)?;
                let (format, cues) = tx.query_row(
                    "SELECT cues_format_version, cues FROM workouts WHERE id = ?1",
                    [id.0],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                Ok(LibraryWorkout {
                    entry,
                    blocks: decoded.clone(),
                    cues: decode_cues(format, cues)?,
                })
            })
            .await
    }

    /**
     * Replaces the workout's name, blocks, cues and labels, under the same rules as `create`. Its
     * plans ride the new blocks; its completed workouts keep the workout as it was ridden. An
     * imported workout whose blocks change is no longer its file's: it becomes one made in the
     * editor, so importing the file again adds it as a new workout. (Changing only its name or
     * labels keeps the link.)
     */
    pub async fn update(
        &self,
        id: WorkoutId,
        workout: &Workout,
        labels: &WorkoutLabels,
    ) -> Result<LibraryEntry, StoreError> {
        let Edited {
            name,
            blocks,
            duration_ms,
            cues_format_version,
            cues,
            category,
            tags,
        } = Edited::of(workout, labels)?;
        // Made before the job, so a retry sets the same key.
        let created_key = Uuid::new_v4().to_string();

        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                let entry = tx
                    .query_row(
                        &format!(
                            "UPDATE workouts
                             SET name = ?1, format_version = ?2, blocks = ?3, duration_ms = ?4,
                                 category = ?5,
                                 source_hash = CASE WHEN {SAME_BLOCKS} THEN source_hash END,
                                 recipe_id = CASE WHEN {SAME_BLOCKS} THEN recipe_id END,
                                 recipe_minutes = CASE WHEN {SAME_BLOCKS} THEN recipe_minutes END,
                                 created_key = CASE WHEN {SAME_BLOCKS} THEN created_key
                                                    ELSE coalesce(created_key, ?6) END,
                                 cues_format_version = ?8, cues = ?9
                             WHERE id = ?7 RETURNING {ENTRY_COLUMNS}"
                        ),
                        params![
                            name,
                            blocks.version,
                            blocks.json,
                            duration_ms,
                            category,
                            created_key,
                            id.0,
                            cues_format_version,
                            cues
                        ],
                        entry_from_row,
                    )
                    .optional()?;
                let entry = entry.ok_or(StoreError::WorkoutNotFound(id.0))?;
                set_tags(tx, entry.id, &tags)?;
                with_tags(tx, entry)
            })
            .await
    }

    /**
     * Every workout in the library, by name. The workouts that came with plans from
     * intervals.icu aren't in it.
     */
    pub async fn list(&self) -> Result<Vec<LibraryEntry>, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, |tx| {
                let mut statement = tx.prepare(&format!(
                    "SELECT {ENTRY_COLUMNS} FROM workouts WHERE plan_only = 0
                     ORDER BY name COLLATE NOCASE, id"
                ))?;
                let entries = statement.query_map([], entry_from_row)?;
                let entries = entries.collect::<Result<Vec<_>, _>>()?;
                let mut tags = all_tags(tx)?;
                Ok(entries
                    .into_iter()
                    .map(|mut entry| {
                        entry.labels.tags = tags.remove(&entry.id).unwrap_or_default();
                        entry
                    })
                    .collect())
            })
            .await
    }

    /**
     * The workout with its blocks and cues. A workout stored by a newer Fiets fails with
     * `StoreError::Codec` and stays in the library as it is.
     */
    pub async fn get(&self, id: WorkoutId) -> Result<LibraryWorkout, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, move |tx| {
                let row = tx
                    .query_row(
                        &format!(
                            "SELECT {ENTRY_COLUMNS}, format_version, blocks, cues_format_version, cues
                             FROM workouts WHERE id = ?1"
                        ),
                        [id.0],
                        |row| {
                            Ok((
                                entry_from_row(row)?,
                                row.get(7)?,
                                row.get::<_, String>(8)?,
                                row.get(9)?,
                                row.get(10)?,
                            ))
                        },
                    )
                    .optional()?;
                let (entry, format_version, blocks, cues_format_version, cues) =
                    row.ok_or(StoreError::WorkoutNotFound(id.0))?;
                let blocks = BlocksCodec::decode(format_version, &blocks)?;
                let cues = decode_cues(cues_format_version, cues)?;
                let entry = with_tags(tx, entry)?;
                Ok(LibraryWorkout {
                    entry,
                    blocks,
                    cues,
                })
            })
            .await
    }

    /**
     * Renames the workout in the library, and with it its plans and completed workouts.
     * Leading and trailing spaces are dropped; an empty name is refused.
     */
    pub async fn rename(&self, id: WorkoutId, name: &str) -> Result<LibraryEntry, StoreError> {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(StoreError::EmptyName);
        }

        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                let entry = tx
                    .query_row(
                        &format!(
                            "UPDATE workouts SET name = ?1 WHERE id = ?2 RETURNING {ENTRY_COLUMNS}"
                        ),
                        params![name, id.0],
                        entry_from_row,
                    )
                    .optional()?;
                with_tags(tx, entry.ok_or(StoreError::WorkoutNotFound(id.0))?)
            })
            .await
    }

    /**
     * Removes the workout from the library. Its plans and completed workouts stay, without a
     * workout or a name. Deleting a workout that is already gone does nothing.
     */
    pub async fn delete(&self, id: WorkoutId) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute("DELETE FROM workouts WHERE id = ?1", [id.0])?;
                Ok(())
            })
            .await
    }
}

/**
 * A workout from the editor, checked and encoded for its row.
 */
struct Edited {
    name: String,
    blocks: StoredBlocks,
    duration_ms: i64,
    cues_format_version: Option<u32>,
    cues: Option<String>,
    category: Option<&'static str>,
    tags: Vec<String>,
}

impl Edited {
    /**
     * Tags are kept without leading and trailing spaces and once each, whatever their case.
     * Empty ones are dropped; too long ones, or too many, are refused. A cue a block no longer
     * holds (it was made shorter) is dropped.
     */
    fn of(workout: &Workout, labels: &WorkoutLabels) -> Result<Edited, StoreError> {
        let name = workout.name.trim().to_owned();
        if name.is_empty() {
            return Err(StoreError::EmptyName);
        }
        validate_blocks(&workout.blocks)?;
        validate_cues(&workout.cues)?;
        let (cues_format_version, cues) =
            encode_cues(&fitting_cues(&workout.blocks, workout.cues.clone()))?;
        Ok(Edited {
            name,
            blocks: StoredBlocks::of(&workout.blocks)?,
            // At most a day: validate_blocks checked it.
            duration_ms: i64::try_from(workout.duration_ms()).unwrap_or(i64::MAX),
            cues_format_version,
            cues,
            category: labels.category.map(WorkoutCategory::column),
            tags: cleaned_tags(&labels.tags)?,
        })
    }
}

fn cleaned_tags(tags: &[String]) -> Result<Vec<String>, StoreError> {
    let mut seen = HashSet::new();
    let cleaned: Vec<String> = tags
        .iter()
        .map(|tag| tag.trim())
        .filter(|tag| !tag.is_empty() && seen.insert(tag.to_lowercase()))
        .map(str::to_owned)
        .collect();
    if cleaned.len() > MAX_TAGS {
        return Err(StoreError::InvalidTags("A workout has 20 tags at most."));
    }
    if cleaned
        .iter()
        .any(|tag| tag.chars().count() > MAX_TAG_CHARS)
    {
        return Err(StoreError::InvalidTags(
            "A tag is 30 characters long at most.",
        ));
    }
    Ok(cleaned)
}

/** Replaces the workout's tags. */
fn set_tags(connection: &Connection, id: WorkoutId, tags: &[String]) -> Result<(), StoreError> {
    connection.execute("DELETE FROM workout_tags WHERE workout_id = ?1", [id.0])?;
    let mut insert =
        connection.prepare("INSERT INTO workout_tags (workout_id, tag) VALUES (?1, ?2)")?;
    for tag in tags {
        insert.execute(params![id.0, tag])?;
    }
    Ok(())
}

/** The entry with its tags, which `entry_from_row` can't read from its row */
fn with_tags(connection: &Connection, mut entry: LibraryEntry) -> Result<LibraryEntry, StoreError> {
    let mut statement =
        connection.prepare("SELECT tag FROM workout_tags WHERE workout_id = ?1 ORDER BY tag")?;
    let tags = statement.query_map([entry.id.0], |row| row.get(0))?;
    entry.labels.tags = tags.collect::<Result<_, _>>()?;
    Ok(entry)
}

/** Every workout's tags, each workout's by name */
fn all_tags(connection: &Connection) -> Result<HashMap<WorkoutId, Vec<String>>, StoreError> {
    let mut statement =
        connection.prepare("SELECT workout_id, tag FROM workout_tags ORDER BY tag")?;
    let rows = statement.query_map([], |row| Ok((WorkoutId(row.get(0)?), row.get(1)?)))?;
    let mut tags: HashMap<WorkoutId, Vec<String>> = HashMap::new();
    for row in rows {
        let (id, tag) = row?;
        tags.entry(id).or_default().push(tag);
    }
    Ok(tags)
}

/**
 * SHA-256 of the file's bytes, in hex. It doesn't change when the workout is renamed or stored
 * in a new format, so it recognizes a file imported before.
 */
fn source_hash(source: &[u8]) -> String {
    format!("{:x}", Sha256::digest(source))
}

fn entry_from_row(row: &Row<'_>) -> rusqlite::Result<LibraryEntry> {
    Ok(LibraryEntry {
        id: WorkoutId(row.get(0)?),
        name: row.get(1)?,
        duration_ms: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
        imported_at: row.get(3)?,
        labels: WorkoutLabels {
            category: row
                .get::<_, Option<String>>(4)?
                .as_deref()
                .and_then(WorkoutCategory::from_column),
            tags: Vec::new(),
        },
        recipe: link_from_columns(row.get(5)?, row.get(6)?),
    })
}

/** The entry `id` with its tags, in the job's transaction */
fn find_entry(tx: &Transaction<'_>, id: WorkoutId) -> Result<LibraryEntry, StoreError> {
    let entry = tx
        .query_row(
            &format!("SELECT {ENTRY_COLUMNS} FROM workouts WHERE id = ?1"),
            [id.0],
            entry_from_row,
        )
        .optional()?
        .ok_or(StoreError::WorkoutNotFound(id.0))?;
    with_tags(tx, entry)
}

/** `remake`'s write, in the job's transaction: refused unless the workout is `link`'s recipe's */
pub(crate) fn remake_in(
    tx: &Transaction<'_>,
    id: WorkoutId,
    blocks: &StoredBlocks,
    duration_ms: i64,
    link: &RecipeLink,
) -> Result<(), StoreError> {
    let linked: Option<Option<String>> = tx
        .query_row(
            "SELECT recipe_id FROM workouts WHERE id = ?1",
            [id.0],
            |row| row.get(0),
        )
        .optional()?;
    match linked {
        None => return Err(StoreError::WorkoutNotFound(id.0)),
        Some(recipe_id) if recipe_id.as_deref() != Some(link.recipe_id.as_str()) => {
            return Err(StoreError::NotFromRecipe(id.0))
        }
        Some(_) => {}
    }
    tx.execute(
        "UPDATE workouts SET format_version = ?1, blocks = ?2, duration_ms = ?3, recipe_minutes = ?4
         WHERE id = ?5",
        params![blocks.version, blocks.json, duration_ms, link.minutes, id.0],
    )?;
    Ok(())
}

/** A link from its two columns, which are set together */
pub(crate) fn link_from_columns(
    recipe_id: Option<String>,
    minutes: Option<i64>,
) -> Option<RecipeLink> {
    Some(RecipeLink {
        recipe_id: recipe_id?,
        minutes: u32::try_from(minutes?).ok()?,
    })
}

/**
 * Inserts a workout made from a built-in one, under a new key: in the library, or not
 * (`plan_only`: a plan's own, or one ridden without saving it). Returns its id.
 */
pub(crate) fn insert_from_recipe(
    tx: &Transaction<'_>,
    made: &FromRecipe,
    plan_only: bool,
) -> Result<WorkoutId, StoreError> {
    tx.execute(
        "INSERT INTO workouts
           (name, created_key, format_version, blocks, duration_ms, imported_at, category,
            plan_only, recipe_id, recipe_minutes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT (created_key) DO NOTHING",
        params![
            made.name,
            made.created_key,
            made.blocks.version,
            made.blocks.json,
            made.duration_ms,
            made.imported_at,
            made.category,
            plan_only,
            made.link.recipe_id,
            made.link.minutes,
        ],
    )?;
    let id = tx.query_row(
        "SELECT id FROM workouts WHERE created_key = ?1",
        [&made.created_key],
        |row| row.get(0),
    )?;
    Ok(WorkoutId(id))
}

/**
 * A workout made from a built-in one, encoded for its row, with the key made before the job so
 * a retry adds it once.
 */
pub(crate) struct FromRecipe {
    pub(crate) name: String,
    pub(crate) created_key: String,
    pub(crate) blocks: StoredBlocks,
    pub(crate) duration_ms: i64,
    pub(crate) imported_at: i64,
    pub(crate) category: Option<&'static str>,
    pub(crate) link: RecipeLink,
}

impl FromRecipe {
    /** Its blocks must pass `validate_blocks`, as the editor's do */
    pub(crate) fn of(
        workout: &Workout,
        category: Option<WorkoutCategory>,
        link: &RecipeLink,
    ) -> Result<FromRecipe, StoreError> {
        let (blocks, duration_ms) = encode_valid(&workout.blocks)?;
        Ok(FromRecipe {
            name: workout.name.clone(),
            created_key: Uuid::new_v4().to_string(),
            blocks,
            duration_ms,
            imported_at: unix_ms_now(),
            category: category.map(WorkoutCategory::column),
            link: link.clone(),
        })
    }
}

/** Blocks checked by `validate_blocks` and encoded, with their duration */
pub(crate) fn encode_valid(blocks: &[Block]) -> Result<(StoredBlocks, i64), StoreError> {
    validate_blocks(blocks)?;
    let duration_ms =
        i64::try_from(blocks.iter().map(Block::duration_ms).sum::<u64>()).unwrap_or(i64::MAX);
    Ok((StoredBlocks::of(&blocks.to_vec())?, duration_ms))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tempfile::TempDir;

    use super::*;
    use crate::Store;

    // Real SQLite in a temp dir, in real time (see database.rs).

    #[tokio::test]
    async fn imports_a_workout() {
        let (_dir, library) = library();

        let entry = library.import(SOURCE, &sweet_spot()).await.unwrap();
        let workout = library.get(entry.id).await.unwrap();

        assert_eq!(entry.name, "Sweet spot");
        assert_eq!(entry.duration_ms, sweet_spot().duration_ms());
        assert!(entry.imported_at > 0);
        assert_eq!(workout.entry, entry);
        assert_eq!(workout.blocks, sweet_spot().blocks);
        assert_eq!(library.list().await.unwrap(), vec![entry]);
    }

    #[tokio::test]
    async fn importing_the_same_file_again_returns_the_existing_workout() {
        let (_dir, library) = library();
        let first = library.import(SOURCE, &sweet_spot()).await.unwrap();

        let again = library.import(SOURCE, &sweet_spot()).await.unwrap();

        assert_eq!(again, first);
        assert_eq!(library.list().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn importing_a_renamed_workout_again_keeps_the_new_name() {
        let (_dir, library) = library();
        let first = library.import(SOURCE, &sweet_spot()).await.unwrap();
        library.rename(first.id, "Tuesday").await.unwrap();

        let again = library.import(SOURCE, &sweet_spot()).await.unwrap();

        assert_eq!(again.id, first.id);
        assert_eq!(again.name, "Tuesday");
    }

    #[tokio::test]
    async fn another_file_is_another_workout_even_with_the_same_name() {
        let (_dir, library) = library();
        let first = library.import(SOURCE, &sweet_spot()).await.unwrap();

        let second = library
            .import(b"<workout_file>other bytes</workout_file>", &sweet_spot())
            .await
            .unwrap();

        assert_ne!(second.id, first.id);
        assert_eq!(library.list().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_duration_too_long_to_store_is_kept_as_the_longest_it_can() {
        let (_dir, library) = library();
        let workout = Workout {
            name: "Endless".into(),
            blocks: vec![Block::FreeRide {
                duration_ms: u64::MAX,
                cadence: None,
            }],
            cues: vec![],
        };

        let entry = library.import(SOURCE, &workout).await.unwrap();

        assert_eq!(entry.duration_ms, i64::MAX as u64);
        assert_eq!(library.list().await.unwrap(), vec![entry]);
    }

    #[tokio::test]
    async fn lists_by_name_ignoring_case() {
        let (_dir, library) = library();
        for (source, name) in [(b"1", "tempo"), (b"2", "Anaerobic"), (b"3", "VO2max")] {
            let workout = Workout {
                name: name.into(),
                blocks: vec![],
                cues: vec![],
            };
            library.import(source, &workout).await.unwrap();
        }

        let names: Vec<String> = library
            .list()
            .await
            .unwrap()
            .into_iter()
            .map(|entry| entry.name)
            .collect();

        assert_eq!(names, ["Anaerobic", "tempo", "VO2max"]);
    }

    #[tokio::test]
    async fn renames_a_workout() {
        let (_dir, library) = library();
        let entry = library.import(SOURCE, &sweet_spot()).await.unwrap();

        let renamed = library
            .rename(entry.id, "  Sweet spot 3x10 ")
            .await
            .unwrap();

        assert_eq!(renamed.name, "Sweet spot 3x10");
        assert_eq!(renamed.id, entry.id);
        assert_eq!(library.get(entry.id).await.unwrap().entry, renamed);
    }

    #[tokio::test]
    async fn an_empty_name_is_refused() {
        let (_dir, library) = library();
        let entry = library.import(SOURCE, &sweet_spot()).await.unwrap();

        let error = library.rename(entry.id, "   ").await.unwrap_err();

        assert!(matches!(error, StoreError::EmptyName), "{error}");
        assert_eq!(
            library.get(entry.id).await.unwrap().entry.name,
            "Sweet spot"
        );
    }

    #[tokio::test]
    async fn a_missing_workout_is_not_found() {
        let (_dir, library) = library();

        let get = library.get(WorkoutId(42)).await.unwrap_err();
        let rename = library.rename(WorkoutId(42), "New").await.unwrap_err();

        assert!(matches!(get, StoreError::WorkoutNotFound(42)), "{get}");
        assert!(
            matches!(rename, StoreError::WorkoutNotFound(42)),
            "{rename}"
        );
    }

    #[tokio::test]
    async fn deletes_a_workout_and_deleting_it_again_does_nothing() {
        let (_dir, library) = library();
        let entry = library.import(SOURCE, &sweet_spot()).await.unwrap();

        library.delete(entry.id).await.unwrap();
        library.delete(entry.id).await.unwrap();

        assert!(library.list().await.unwrap().is_empty());
        assert!(matches!(
            library.get(entry.id).await,
            Err(StoreError::WorkoutNotFound(_))
        ));
    }

    #[tokio::test]
    async fn a_deleted_workout_can_be_imported_again() {
        let (_dir, library) = library();
        let entry = library.import(SOURCE, &sweet_spot()).await.unwrap();
        library.delete(entry.id).await.unwrap();

        let again = library.import(SOURCE, &sweet_spot()).await.unwrap();

        assert_eq!(library.list().await.unwrap(), vec![again]);
    }

    #[tokio::test]
    async fn a_workout_with_a_power_that_is_not_finite_is_not_stored() {
        let (_dir, library) = library();
        let workout = Workout {
            name: "Broken".into(),
            blocks: vec![Block::SteadyState {
                duration_ms: 1_000,
                power: f64::NAN,
                cadence: None,
            }],
            cues: vec![],
        };

        let error = library.import(SOURCE, &workout).await.unwrap_err();

        assert!(matches!(error, StoreError::Codec(_)), "{error}");
        assert!(library.list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_workout_in_a_newer_format_is_listed_but_not_read_and_kept() {
        let (dir, library) = library();
        let entry = library.import(SOURCE, &sweet_spot()).await.unwrap();
        set_format_version(&dir, entry.id, 3);

        let error = library.get(entry.id).await.unwrap_err();

        assert!(error.to_string().contains("format version 3"), "{error}");
        assert_eq!(library.list().await.unwrap(), vec![entry]);
    }

    #[tokio::test]
    async fn creates_a_workout_made_in_the_editor() {
        let (_dir, library) = library();
        let mut workout = editor_workout();
        workout.name = "  Over-unders ".into();

        let entry = library
            .create(&workout, &WorkoutLabels::default())
            .await
            .unwrap();
        let stored = library.get(entry.id).await.unwrap();

        assert_eq!(entry.name, "Over-unders");
        assert_eq!(entry.duration_ms, 960_000);
        assert_eq!(stored.blocks, workout.blocks);
        assert_eq!(library.list().await.unwrap(), vec![entry]);
    }

    #[tokio::test]
    async fn the_same_workout_made_twice_is_two_workouts() {
        let (_dir, library) = library();

        let first = library
            .create(&editor_workout(), &WorkoutLabels::default())
            .await
            .unwrap();
        let second = library
            .create(&editor_workout(), &WorkoutLabels::default())
            .await
            .unwrap();

        assert_ne!(first.id, second.id);
        assert_eq!(library.list().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn an_invalid_workout_is_not_created_or_updated() {
        let (_dir, library) = library();
        let entry = library
            .create(&editor_workout(), &WorkoutLabels::default())
            .await
            .unwrap();
        let empty = Workout {
            name: "Empty".into(),
            blocks: vec![],
            cues: vec![],
        };
        let unnamed = Workout {
            name: " ".into(),
            ..editor_workout()
        };

        let create = library
            .create(&empty, &WorkoutLabels::default())
            .await
            .unwrap_err();
        let update = library
            .update(entry.id, &empty, &WorkoutLabels::default())
            .await
            .unwrap_err();
        let rename = library
            .update(entry.id, &unnamed, &WorkoutLabels::default())
            .await
            .unwrap_err();

        assert!(matches!(create, StoreError::InvalidWorkout(_)), "{create}");
        assert_eq!(update.to_string(), "A workout needs at least one block.");
        assert!(matches!(rename, StoreError::EmptyName), "{rename}");
        assert_eq!(library.list().await.unwrap(), vec![entry]);
    }

    #[tokio::test]
    async fn updates_a_workouts_name_and_blocks() {
        let (_dir, library) = library();
        let entry = library.import(SOURCE, &sweet_spot()).await.unwrap();

        let updated = library
            .update(entry.id, &editor_workout(), &WorkoutLabels::default())
            .await
            .unwrap();
        let stored = library.get(entry.id).await.unwrap();

        assert_eq!(updated.id, entry.id);
        assert_eq!(updated.name, "Over-unders");
        assert_eq!(updated.duration_ms, 960_000);
        assert_eq!(updated.imported_at, entry.imported_at);
        assert_eq!(stored.blocks, editor_workout().blocks);
    }

    #[tokio::test]
    async fn an_edited_import_is_no_longer_its_files_so_importing_it_again_adds_a_copy() {
        let (_dir, library) = library();
        let entry = library.import(SOURCE, &sweet_spot()).await.unwrap();
        let edited = library
            .update(entry.id, &editor_workout(), &WorkoutLabels::default())
            .await
            .unwrap();

        let again = library.import(SOURCE, &sweet_spot()).await.unwrap();
        let once_more = library.import(SOURCE, &sweet_spot()).await.unwrap();

        assert_ne!(again.id, edited.id);
        assert_eq!(again.name, "Sweet spot");
        assert_eq!(
            library.get(again.id).await.unwrap().blocks,
            sweet_spot().blocks
        );
        assert_eq!(once_more, again, "the copy is the file's now");
        assert_eq!(library.list().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn editing_a_workout_twice_keeps_it_one_workout() {
        let (_dir, library) = library();
        let entry = library
            .create(&editor_workout(), &WorkoutLabels::default())
            .await
            .unwrap();
        let mut changed = editor_workout();
        changed.name = "Over-unders 2".into();

        library
            .update(entry.id, &changed, &WorkoutLabels::default())
            .await
            .unwrap();
        let again = library
            .update(entry.id, &changed, &WorkoutLabels::default())
            .await
            .unwrap();

        assert_eq!(again.id, entry.id);
        assert_eq!(library.list().await.unwrap(), vec![again]);
    }

    #[tokio::test]
    async fn a_copy_is_a_workout_of_its_own_with_the_same_blocks_and_labels() {
        let (_dir, library) = library();
        let labels = WorkoutLabels {
            category: Some(WorkoutCategory::SweetSpot),
            tags: vec!["indoor".into()],
        };
        let original = library.create(&editor_workout(), &labels).await.unwrap();

        let copy = library.copy_to_library(original.id).await.unwrap();

        assert_ne!(copy.id, original.id);
        assert_eq!((copy.name.as_str(), copy.duration_ms), ("Over-unders", 960_000));
        assert_eq!(copy.labels, labels);
        assert_eq!(
            library.get(copy.id).await.unwrap().blocks,
            library.get(original.id).await.unwrap().blocks
        );
        library.rename(original.id, "Renamed").await.unwrap();
        assert_eq!(library.get(copy.id).await.unwrap().entry.name, "Over-unders");
    }

    #[tokio::test]
    async fn copying_a_missing_workout_is_not_found() {
        let (_dir, library) = library();

        let error = library.copy_to_library(WorkoutId(42)).await.unwrap_err();

        assert!(matches!(error, StoreError::WorkoutNotFound(42)), "{error}");
        assert!(library.list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn updating_a_missing_workout_is_not_found() {
        let (_dir, library) = library();

        let error = library
            .update(WorkoutId(42), &editor_workout(), &WorkoutLabels::default())
            .await
            .unwrap_err();

        assert!(matches!(error, StoreError::WorkoutNotFound(42)), "{error}");
    }

    #[tokio::test]
    async fn a_new_import_has_no_labels() {
        let (_dir, library) = library();

        let entry = library.import(SOURCE, &sweet_spot()).await.unwrap();

        assert_eq!(entry.labels, WorkoutLabels::default());
    }

    #[tokio::test]
    async fn a_workout_keeps_its_category_and_tags() {
        let (_dir, library) = library();
        let labels = WorkoutLabels {
            category: Some(WorkoutCategory::SweetSpot),
            tags: vec!["indoor".into(), "Base".into()],
        };

        let entry = library.create(&editor_workout(), &labels).await.unwrap();

        let expected = WorkoutLabels {
            category: Some(WorkoutCategory::SweetSpot),
            tags: vec!["Base".into(), "indoor".into()],
        };
        assert_eq!(entry.labels, expected, "tags by name");
        assert_eq!(library.get(entry.id).await.unwrap().entry, entry);
        assert_eq!(library.list().await.unwrap(), vec![entry]);
    }

    #[tokio::test]
    async fn every_category_survives_being_stored() {
        for category in [
            WorkoutCategory::Recovery,
            WorkoutCategory::Endurance,
            WorkoutCategory::Tempo,
            WorkoutCategory::SweetSpot,
            WorkoutCategory::Threshold,
            WorkoutCategory::Vo2Max,
            WorkoutCategory::Anaerobic,
            WorkoutCategory::Sprint,
        ] {
            assert_eq!(
                WorkoutCategory::from_column(category.column()),
                Some(category)
            );
        }
        let (_dir, library) = library();
        let labels = WorkoutLabels {
            category: Some(WorkoutCategory::Vo2Max),
            tags: vec![],
        };

        let entry = library.create(&editor_workout(), &labels).await.unwrap();

        assert_eq!(entry.labels, labels);
    }

    #[tokio::test]
    async fn updating_replaces_the_labels() {
        let (_dir, library) = library();
        let labels = WorkoutLabels {
            category: Some(WorkoutCategory::Tempo),
            tags: vec!["old".into(), "kept".into()],
        };
        let entry = library.create(&editor_workout(), &labels).await.unwrap();
        let changed = WorkoutLabels {
            category: None,
            tags: vec!["kept".into(), "new".into()],
        };

        let updated = library
            .update(entry.id, &editor_workout(), &changed)
            .await
            .unwrap();

        assert_eq!(updated.labels.category, None);
        assert_eq!(updated.labels.tags, ["kept", "new"]);
    }

    #[tokio::test]
    async fn tags_are_kept_trimmed_and_once_whatever_their_case() {
        let (_dir, library) = library();
        let labels = WorkoutLabels {
            category: None,
            tags: vec![
                " Base ".into(),
                "base".into(),
                "".into(),
                "   ".into(),
                "Äpfel".into(),
                "äpfel".into(),
            ],
        };

        let entry = library.create(&editor_workout(), &labels).await.unwrap();

        assert_eq!(entry.labels.tags, ["Base", "Äpfel"]);
    }

    #[tokio::test]
    async fn too_many_or_too_long_tags_are_refused() {
        let (_dir, library) = library();
        let too_many = WorkoutLabels {
            category: None,
            tags: (0..=MAX_TAGS).map(|i| format!("tag {i}")).collect(),
        };
        let too_long = WorkoutLabels {
            category: None,
            tags: vec!["x".repeat(MAX_TAG_CHARS + 1)],
        };
        let longest = WorkoutLabels {
            category: None,
            tags: vec!["ä".repeat(MAX_TAG_CHARS)],
        };

        let many = library
            .create(&editor_workout(), &too_many)
            .await
            .unwrap_err();
        let long = library
            .create(&editor_workout(), &too_long)
            .await
            .unwrap_err();

        assert_eq!(many.to_string(), "A workout has 20 tags at most.");
        assert_eq!(long.to_string(), "A tag is 30 characters long at most.");
        assert!(library.list().await.unwrap().is_empty());
        library.create(&editor_workout(), &longest).await.unwrap();
    }

    #[tokio::test]
    async fn renaming_keeps_the_labels() {
        let (_dir, library) = library();
        let labels = WorkoutLabels {
            category: Some(WorkoutCategory::Sprint),
            tags: vec!["short".into()],
        };
        let entry = library.create(&editor_workout(), &labels).await.unwrap();

        let renamed = library.rename(entry.id, "Sprints").await.unwrap();

        assert_eq!(renamed.labels, labels);
    }

    #[tokio::test]
    async fn labelling_an_import_keeps_it_its_files() {
        let (_dir, library) = library();
        let entry = library.import(SOURCE, &sweet_spot()).await.unwrap();
        let labels = WorkoutLabels {
            category: Some(WorkoutCategory::SweetSpot),
            tags: vec!["base".into()],
        };

        let updated = library
            .update(entry.id, &sweet_spot(), &labels)
            .await
            .unwrap();
        let again = library.import(SOURCE, &sweet_spot()).await.unwrap();

        assert_eq!(again, updated, "the file's workout, with its labels");
        assert_eq!(library.list().await.unwrap().len(), 1);
    }

    #[test]
    fn the_source_hash_is_the_sha_256_of_the_bytes() {
        assert_eq!(
            source_hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[tokio::test]
    async fn a_workout_from_a_built_in_one_keeps_its_link_and_can_be_made_at_another_length() {
        let (_dir, library) = library();
        let link = vo2max(60);

        let entry = library
            .add_from_recipe(&minutes_long(60), Some(WorkoutCategory::Vo2Max), &link)
            .await
            .unwrap();
        assert_eq!(entry.recipe, Some(link));
        assert_eq!(entry.labels.category, Some(WorkoutCategory::Vo2Max));
        assert_eq!(library.list().await.unwrap(), vec![entry.clone()]);

        let remade = library
            .remake(entry.id, &minutes_long(90), &vo2max(90))
            .await
            .unwrap();

        assert_eq!(remade.blocks, minutes_long(90).blocks);
        assert_eq!(remade.entry.duration_ms, 90 * 60_000);
        assert_eq!(remade.entry.recipe, Some(vo2max(90)));
        assert_eq!(remade.entry.name, entry.name);
        assert_eq!(library.get(entry.id).await.unwrap(), remade);
    }

    #[tokio::test]
    async fn blocks_changed_in_the_editor_are_no_longer_the_built_in_ones() {
        let (_dir, library) = library();
        let entry = library
            .add_from_recipe(&minutes_long(60), None, &vo2max(60))
            .await
            .unwrap();
        let labels = WorkoutLabels {
            category: None,
            tags: vec!["mine".into()],
        };

        let renamed = Workout {
            name: "My VO2max".into(),
            ..minutes_long(60)
        };
        let kept = library.update(entry.id, &renamed, &labels).await.unwrap();
        assert_eq!(kept.recipe, Some(vo2max(60)), "same blocks: still linked");

        let edited = library
            .update(entry.id, &minutes_long(61), &labels)
            .await
            .unwrap();
        assert_eq!(edited.recipe, None);
        assert!(matches!(
            library
                .remake(entry.id, &minutes_long(90), &vo2max(90))
                .await,
            Err(StoreError::NotFromRecipe(_))
        ));
    }

    #[tokio::test]
    async fn a_copy_keeps_the_link_and_one_ridden_unsaved_is_not_listed() {
        let (_dir, library) = library();
        let entry = library
            .add_from_recipe(&minutes_long(60), None, &vo2max(60))
            .await
            .unwrap();

        let copy = library.copy_to_library(entry.id).await.unwrap();
        let unlisted = library
            .add_unlisted_from_recipe(&minutes_long(45), None, &vo2max(45))
            .await
            .unwrap();

        assert_eq!(copy.recipe, Some(vo2max(60)));
        assert!(!library
            .list()
            .await
            .unwrap()
            .iter()
            .any(|e| e.id == unlisted));
        assert_eq!(
            library.get(unlisted).await.unwrap().entry.recipe,
            Some(vo2max(45))
        );
    }

    #[tokio::test]
    async fn a_remake_of_another_built_in_workout_or_a_gone_one_is_refused() {
        let (_dir, library) = library();
        let entry = library
            .add_from_recipe(&minutes_long(60), None, &vo2max(60))
            .await
            .unwrap();
        let other = RecipeLink {
            recipe_id: "sprints".into(),
            minutes: 45,
        };

        assert!(matches!(
            library.remake(entry.id, &minutes_long(45), &other).await,
            Err(StoreError::NotFromRecipe(_))
        ));
        assert!(matches!(
            library
                .remake(WorkoutId(999), &minutes_long(45), &vo2max(45))
                .await,
            Err(StoreError::WorkoutNotFound(999))
        ));
    }

    const SOURCE: &[u8] = b"<workout_file><name>Sweet spot</name>...</workout_file>";

    #[tokio::test]
    async fn an_imported_workout_keeps_its_cues_that_fit() {
        let (_dir, library) = library();
        let mut workout = sweet_spot();
        workout.cues = vec![
            cue(1, 0, "Three of them"),
            cue(0, 600_000, "Past its block"),
            cue(7, 0, "No such block"),
            cue(0, 10_000, "Easy"),
        ];

        let entry = library.import(SOURCE, &workout).await.unwrap();

        assert_eq!(
            library.get(entry.id).await.unwrap().cues,
            vec![cue(0, 10_000, "Easy"), cue(1, 0, "Three of them")]
        );
    }

    #[tokio::test]
    async fn an_imported_workout_with_a_long_message_can_be_saved_in_the_editor() {
        let (_dir, library) = library();
        let mut workout = sweet_spot();
        workout.cues = vec![cue(0, 0, &"x".repeat(600))];
        let entry = library.import(SOURCE, &workout).await.unwrap();
        let imported = library.get(entry.id).await.unwrap();

        library
            .update(entry.id, &imported.workout(), &WorkoutLabels::default())
            .await
            .unwrap();

        assert_eq!(library.get(entry.id).await.unwrap().cues, imported.cues);
    }

    #[tokio::test]
    async fn a_file_imported_before_cues_were_kept_takes_them_when_imported_again() {
        let (_dir, library) = library();
        let entry = library.import(SOURCE, &sweet_spot()).await.unwrap();
        let mut with_cues = sweet_spot();
        with_cues.cues = vec![cue(1, 0, "Three of them")];

        let again = library.import(SOURCE, &with_cues).await.unwrap();
        library.import(SOURCE, &sweet_spot()).await.unwrap();

        assert_eq!(again.id, entry.id);
        assert_eq!(library.get(entry.id).await.unwrap().cues, with_cues.cues);
    }

    #[tokio::test]
    async fn the_editor_keeps_the_cues_its_blocks_still_hold_and_a_copy_too() {
        let (_dir, library) = library();
        let mut workout = editor_workout();
        workout.cues = vec![cue(0, 200_000, "Over"), cue(1, 400_000, "Spin down")];
        let entry = library
            .create(&workout, &WorkoutLabels::default())
            .await
            .unwrap();
        assert_eq!(library.get(entry.id).await.unwrap().cues, workout.cues);

        // The free ride made shorter: its cue is past its end now
        workout.blocks[1] = Block::FreeRide {
            duration_ms: 300_000,
            cadence: None,
        };
        library
            .update(entry.id, &workout, &WorkoutLabels::default())
            .await
            .unwrap();
        let copy = library.copy_to_library(entry.id).await.unwrap();

        assert_eq!(
            library.get(entry.id).await.unwrap().cues,
            vec![cue(0, 200_000, "Over")]
        );
        assert_eq!(
            library.get(copy.id).await.unwrap().cues,
            vec![cue(0, 200_000, "Over")]
        );

        workout.cues = vec![];
        library
            .update(entry.id, &workout, &WorkoutLabels::default())
            .await
            .unwrap();
        assert_eq!(library.get(entry.id).await.unwrap().cues, vec![]);
    }

    #[tokio::test]
    async fn a_cue_without_a_message_is_refused() {
        let (_dir, library) = library();
        let mut workout = editor_workout();
        workout.cues = vec![cue(0, 0, "  ")];

        let error = library
            .create(&workout, &WorkoutLabels::default())
            .await
            .unwrap_err();

        assert_eq!(error.to_string(), "Cue 1 has no message.");
    }

    fn cue(block: usize, offset_ms: u64, message: &str) -> Cue {
        Cue {
            block,
            offset_ms,
            message: message.into(),
            duration_ms: None,
        }
    }

    fn library() -> (TempDir, WorkoutLibrary) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
        (dir, store.library)
    }

    fn vo2max(minutes: u32) -> RecipeLink {
        RecipeLink {
            recipe_id: "vo2max".into(),
            minutes,
        }
    }

    /** What a built-in workout made at `minutes` stands in for here: any valid blocks */
    fn minutes_long(minutes: u64) -> Workout {
        Workout {
            name: "VO2max intervals".into(),
            blocks: vec![Block::SteadyState {
                duration_ms: minutes * 60_000,
                power: 1.15,
                cadence: None,
            }],
            cues: vec![],
        }
    }

    fn sweet_spot() -> Workout {
        Workout {
            name: "Sweet spot".into(),
            blocks: vec![
                Block::Ramp {
                    duration_ms: 600_000,
                    power_low: 0.4,
                    power_high: 0.75,
                    cadence: None,
                },
                Block::Interval {
                    repeat: 3,
                    on_power: 0.9,
                    on_duration_ms: 600_000,
                    off_power: 0.5,
                    off_duration_ms: 300_000,
                    on_cadence: None,
                    off_cadence: None,
                },
                Block::FreeRide {
                    duration_ms: 300_000,
                    cadence: None,
                },
            ],
            cues: vec![],
        }
    }

    /** 16 minutes: 2 × (3 min at 95 %, 1 min at 105 % at 100 rpm), then 8 min free */
    fn editor_workout() -> Workout {
        Workout {
            name: "Over-unders".into(),
            blocks: vec![
                Block::Repeat {
                    repeat: 2,
                    blocks: vec![
                        Block::SteadyState {
                            duration_ms: 180_000,
                            power: 0.95,
                            cadence: None,
                        },
                        Block::SteadyState {
                            duration_ms: 60_000,
                            power: 1.05,
                            cadence: Some(100),
                        },
                    ],
                },
                Block::FreeRide {
                    duration_ms: 480_000,
                    cadence: None,
                },
            ],
            cues: vec![],
        }
    }

    /// Changes a row behind the library's back, as a newer Fiets would have stored it.
    fn set_format_version(dir: &TempDir, id: WorkoutId, version: u32) {
        let connection = rusqlite::Connection::open(dir.path().join("fiets.db")).unwrap();
        connection
            .execute(
                "UPDATE workouts SET format_version = ?1 WHERE id = ?2",
                params![version, id.0],
            )
            .unwrap();
    }
}
