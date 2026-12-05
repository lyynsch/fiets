use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use fliets_workout::recorder::UnsavedRecord;

use crate::codec::{unsaved_record::UnsavedRecordCodec, Codec};
use crate::database::sibling;
use crate::error::StoreError;

const EXTENSION: &str = "json";

/** A fallback file, and its record or why it can't be read */
pub(crate) type UnsavedFile = (PathBuf, Result<UnsavedRecord, StoreError>);

/**
 * The fallback files beside the database (`fliets.db.unsaved/`): one per record the database
 * couldn't take before the app exited, until the next start imports it. Beside the file, not
 * just in its folder, so `fliets-dev.db` and `fliets.db` keep theirs apart.
 */
#[derive(Debug, Clone)]
pub(crate) struct UnsavedRecords {
    folder: PathBuf,
}

impl UnsavedRecords {
    pub(crate) fn beside(database: &Path) -> UnsavedRecords {
        UnsavedRecords {
            folder: sibling(database, ".unsaved"),
        }
    }

    /**
     * Writes the record's file: a temporary file, synced to disk, then renamed into place, so
     * a file is either whole or not there. One the same recording had is replaced.
     */
    pub(crate) fn write(&self, unsaved: &UnsavedRecord) -> Result<PathBuf, StoreError> {
        let json = UnsavedRecordCodec::encode(unsaved)?;
        fs::create_dir_all(&self.folder)?;
        let name = file_name(unsaved.header.recording_id.as_str());
        let path = self.folder.join(format!("{name}.{EXTENSION}"));
        let temporary = self.folder.join(format!("{name}.tmp"));
        let mut file = File::create(&temporary)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, &path)?;
        // The rename is only durable once the folder is synced too; not every platform can.
        if let Ok(folder) = File::open(&self.folder) {
            let _ = folder.sync_all();
        }
        Ok(path)
    }

    /**
     * Every file there, with its record or why it can't be read. A temporary file that was
     * never renamed is left out. No folder: none.
     */
    pub(crate) fn read_all(&self) -> Result<Vec<UnsavedFile>, StoreError> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e.into()),
        };
        let mut paths = entries
            .map(|entry| Ok(entry?.path()))
            .collect::<Result<Vec<_>, std::io::Error>>()?;
        paths.retain(|path| {
            path.extension()
                .is_some_and(|extension| extension == EXTENSION)
        });
        paths.sort();
        Ok(paths
            .into_iter()
            .map(|path| {
                let unsaved = read(&path);
                (path, unsaved)
            })
            .collect())
    }

    /** Removes a file once its record is in the database. */
    pub(crate) fn remove(&self, path: &Path) -> Result<(), StoreError> {
        match fs::remove_file(path) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

fn read(path: &Path) -> Result<UnsavedRecord, StoreError> {
    let json = fs::read_to_string(path)?;
    let version = UnsavedRecordCodec::version(&json)?;
    Ok(UnsavedRecordCodec::decode(version, &json)?)
}

/** The recording id (a UUID) with anything that isn't safe in a file name left out */
fn file_name(recording_id: &str) -> String {
    let name: String = recording_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    if name.is_empty() {
        "recording".into()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_beside_the_database_file() {
        assert_eq!(
            UnsavedRecords::beside(Path::new("/data/fliets-dev.db")).folder,
            PathBuf::from("/data/fliets-dev.db.unsaved")
        );
    }

    #[test]
    fn a_file_name_keeps_only_safe_characters() {
        assert_eq!(file_name("7f0c2a52-8a51"), "7f0c2a52-8a51");
        assert_eq!(file_name("../../etc/passwd"), "etcpasswd");
        assert_eq!(file_name("/"), "recording");
    }
}
