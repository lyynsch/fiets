use rusqlite::{params, OptionalExtension, Row};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use velo_workout::validation::validate_blocks;
use velo_workout::workout_parser::{Block, Workout};

use crate::codec::{block::BlocksCodec, Codec};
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
 * workout stored in a format this Velo can't read still shows up.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryEntry {
    pub id: WorkoutId,
    pub name: String,
    /** The whole workout, its blocks back to back */
    pub duration_ms: u64,
    /** Unix ms */
    pub imported_at: i64,
}

/**
 * A library workout with its blocks.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryWorkout {
    pub entry: LibraryEntry,
    pub blocks: Vec<Block>,
}

const ENTRY_COLUMNS: &str = "id, name, duration_ms, imported_at";

impl WorkoutLibrary {
    pub(crate) fn new(database: Database) -> WorkoutLibrary {
        WorkoutLibrary { database }
    }

    /**
     * Adds `workout`, parsed from `source` (the file's bytes). A file imported before isn't
     * added again: its existing entry comes back, with the name it has now. Repeating the call
     * (a retry) can't add it twice either.
     */
    pub async fn import(
        &self,
        source: &[u8],
        workout: &Workout,
    ) -> Result<LibraryEntry, StoreError> {
        let source_hash = source_hash(source);
        let blocks = BlocksCodec::encode(&workout.blocks)?;
        let name = workout.name.clone();
        // A file's durations saturate at u64::MAX, more than an INTEGER holds.
        let duration_ms = i64::try_from(workout.duration_ms()).unwrap_or(i64::MAX);
        let imported_at = unix_ms_now();

        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "INSERT INTO workouts
                       (name, source_hash, format_version, blocks, duration_ms, imported_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT (source_hash) DO NOTHING",
                    params![
                        name,
                        source_hash,
                        BlocksCodec::CURRENT,
                        blocks,
                        duration_ms,
                        imported_at
                    ],
                )?;
                let entry = tx.query_row(
                    &format!("SELECT {ENTRY_COLUMNS} FROM workouts WHERE source_hash = ?1"),
                    [&source_hash],
                    entry_from_row,
                )?;
                Ok(entry)
            })
            .await
    }

    /**
     * Adds a workout made in the editor. Its name is trimmed and mustn't be empty, and its
     * blocks must pass `validate_blocks`. Repeating the call (a retry) can't add it twice.
     */
    pub async fn create(&self, workout: &Workout) -> Result<LibraryEntry, StoreError> {
        let created_key = Uuid::new_v4().to_string();
        let Edited {
            name,
            blocks,
            duration_ms,
        } = Edited::of(workout)?;
        let imported_at = unix_ms_now();

        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "INSERT INTO workouts
                       (name, created_key, format_version, blocks, duration_ms, imported_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT (created_key) DO NOTHING",
                    params![
                        name,
                        created_key,
                        BlocksCodec::CURRENT,
                        blocks,
                        duration_ms,
                        imported_at
                    ],
                )?;
                let entry = tx.query_row(
                    &format!("SELECT {ENTRY_COLUMNS} FROM workouts WHERE created_key = ?1"),
                    [&created_key],
                    entry_from_row,
                )?;
                Ok(entry)
            })
            .await
    }

    /**
     * Replaces the workout's name and blocks, under the same rules as `create`. Its plans ride
     * the new blocks; its completed workouts keep the workout as it was ridden. An imported
     * workout is no longer its file's: it becomes one made in the editor, so importing the file
     * again adds it as a new workout. (A rename keeps the link.)
     */
    pub async fn update(
        &self,
        id: WorkoutId,
        workout: &Workout,
    ) -> Result<LibraryEntry, StoreError> {
        let Edited {
            name,
            blocks,
            duration_ms,
        } = Edited::of(workout)?;
        // Made before the job, so a retry sets the same key.
        let created_key = Uuid::new_v4().to_string();

        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                let entry = tx
                    .query_row(
                        &format!(
                            "UPDATE workouts
                             SET name = ?1, format_version = ?2, blocks = ?3, duration_ms = ?4,
                                 source_hash = NULL,
                                 created_key = coalesce(created_key, ?5)
                             WHERE id = ?6 RETURNING {ENTRY_COLUMNS}"
                        ),
                        params![
                            name,
                            BlocksCodec::CURRENT,
                            blocks,
                            duration_ms,
                            created_key,
                            id.0
                        ],
                        entry_from_row,
                    )
                    .optional()?;
                entry.ok_or(StoreError::WorkoutNotFound(id.0))
            })
            .await
    }

    /**
     * Every workout in the library, by name.
     */
    pub async fn list(&self) -> Result<Vec<LibraryEntry>, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, |tx| {
                let mut statement = tx.prepare(&format!(
                    "SELECT {ENTRY_COLUMNS} FROM workouts ORDER BY name COLLATE NOCASE, id"
                ))?;
                let entries = statement.query_map([], entry_from_row)?;
                Ok(entries.collect::<Result<Vec<_>, _>>()?)
            })
            .await
    }

    /**
     * The workout with its blocks. A workout stored by a newer Velo fails with
     * `StoreError::Codec` and stays in the library as it is.
     */
    pub async fn get(&self, id: WorkoutId) -> Result<LibraryWorkout, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, move |tx| {
                let row = tx
                    .query_row(
                        &format!(
                            "SELECT {ENTRY_COLUMNS}, format_version, blocks FROM workouts WHERE id = ?1"
                        ),
                        [id.0],
                        |row| Ok((entry_from_row(row)?, row.get(4)?, row.get::<_, String>(5)?)),
                    )
                    .optional()?;
                let (entry, format_version, blocks) =
                    row.ok_or(StoreError::WorkoutNotFound(id.0))?;
                let blocks = BlocksCodec::decode(format_version, &blocks)?;
                Ok(LibraryWorkout { entry, blocks })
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
                entry.ok_or(StoreError::WorkoutNotFound(id.0))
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
    blocks: String,
    duration_ms: i64,
}

impl Edited {
    fn of(workout: &Workout) -> Result<Edited, StoreError> {
        let name = workout.name.trim().to_owned();
        if name.is_empty() {
            return Err(StoreError::EmptyName);
        }
        validate_blocks(&workout.blocks)?;
        Ok(Edited {
            name,
            blocks: BlocksCodec::encode(&workout.blocks)?,
            // At most a day: validate_blocks checked it.
            duration_ms: i64::try_from(workout.duration_ms()).unwrap_or(i64::MAX),
        })
    }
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
    })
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
        };

        let error = library.import(SOURCE, &workout).await.unwrap_err();

        assert!(matches!(error, StoreError::Codec(_)), "{error}");
        assert!(library.list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_workout_in_a_newer_format_is_listed_but_not_read_and_kept() {
        let (dir, library) = library();
        let entry = library.import(SOURCE, &sweet_spot()).await.unwrap();
        set_format_version(&dir, entry.id, 2);

        let error = library.get(entry.id).await.unwrap_err();

        assert!(error.to_string().contains("format version 2"), "{error}");
        assert_eq!(library.list().await.unwrap(), vec![entry]);
    }

    #[tokio::test]
    async fn creates_a_workout_made_in_the_editor() {
        let (_dir, library) = library();
        let mut workout = editor_workout();
        workout.name = "  Over-unders ".into();

        let entry = library.create(&workout).await.unwrap();
        let stored = library.get(entry.id).await.unwrap();

        assert_eq!(entry.name, "Over-unders");
        assert_eq!(entry.duration_ms, 960_000);
        assert_eq!(stored.blocks, workout.blocks);
        assert_eq!(library.list().await.unwrap(), vec![entry]);
    }

    #[tokio::test]
    async fn the_same_workout_made_twice_is_two_workouts() {
        let (_dir, library) = library();

        let first = library.create(&editor_workout()).await.unwrap();
        let second = library.create(&editor_workout()).await.unwrap();

        assert_ne!(first.id, second.id);
        assert_eq!(library.list().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn an_invalid_workout_is_not_created_or_updated() {
        let (_dir, library) = library();
        let entry = library.create(&editor_workout()).await.unwrap();
        let empty = Workout {
            name: "Empty".into(),
            blocks: vec![],
        };
        let unnamed = Workout {
            name: " ".into(),
            ..editor_workout()
        };

        let create = library.create(&empty).await.unwrap_err();
        let update = library.update(entry.id, &empty).await.unwrap_err();
        let rename = library.update(entry.id, &unnamed).await.unwrap_err();

        assert!(matches!(create, StoreError::InvalidWorkout(_)), "{create}");
        assert_eq!(update.to_string(), "A workout needs at least one block.");
        assert!(matches!(rename, StoreError::EmptyName), "{rename}");
        assert_eq!(library.list().await.unwrap(), vec![entry]);
    }

    #[tokio::test]
    async fn updates_a_workouts_name_and_blocks() {
        let (_dir, library) = library();
        let entry = library.import(SOURCE, &sweet_spot()).await.unwrap();

        let updated = library.update(entry.id, &editor_workout()).await.unwrap();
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
        let edited = library.update(entry.id, &editor_workout()).await.unwrap();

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
        let entry = library.create(&editor_workout()).await.unwrap();
        let mut changed = editor_workout();
        changed.name = "Over-unders 2".into();

        library.update(entry.id, &changed).await.unwrap();
        let again = library.update(entry.id, &changed).await.unwrap();

        assert_eq!(again.id, entry.id);
        assert_eq!(library.list().await.unwrap(), vec![again]);
    }

    #[tokio::test]
    async fn updating_a_missing_workout_is_not_found() {
        let (_dir, library) = library();

        let error = library
            .update(WorkoutId(42), &editor_workout())
            .await
            .unwrap_err();

        assert!(matches!(error, StoreError::WorkoutNotFound(42)), "{error}");
    }

    #[test]
    fn the_source_hash_is_the_sha_256_of_the_bytes() {
        assert_eq!(
            source_hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    const SOURCE: &[u8] = b"<workout_file><name>Sweet spot</name>...</workout_file>";

    fn library() -> (TempDir, WorkoutLibrary) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("velo.db"), Arc::new(|_| {}));
        (dir, store.library)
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
        }
    }

    /// Changes a row behind the library's back, as a newer Velo would have stored it.
    fn set_format_version(dir: &TempDir, id: WorkoutId, version: u32) {
        let connection = rusqlite::Connection::open(dir.path().join("velo.db")).unwrap();
        connection
            .execute(
                "UPDATE workouts SET format_version = ?1 WHERE id = ?2",
                params![version, id.0],
            )
            .unwrap();
    }
}
