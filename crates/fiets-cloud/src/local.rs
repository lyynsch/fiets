//! A folder on this computer that another program keeps in step between the rider's devices:
//! iCloud Drive (on a Mac, or on Windows with iCloud for Windows), Syncthing, Nextcloud's or
//! another storage's desktop client. Fiets writes its files into a `Fiets sync` folder in it.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use async_trait::async_trait;

use crate::error::CloudError;
use crate::folder::CloudFolder;

/** The folder Fiets keeps its files in, inside the one the rider picked */
pub const SUBFOLDER: &str = "Fiets sync";
/** A file being written: renamed to its name once whole, never listed */
const PARTIAL: &str = ".partial";

pub struct LocalFolder {
    path: PathBuf,
}

impl LocalFolder {
    /** Fiets's folder in `picked`, created if needed */
    pub async fn open(picked: &Path) -> Result<LocalFolder, CloudError> {
        if !tokio::fs::try_exists(picked).await.unwrap_or(false) {
            return Err(CloudError::Folder(format!(
                "{} isn't there",
                picked.display()
            )));
        }
        let path = picked.join(SUBFOLDER);
        tokio::fs::create_dir_all(&path)
            .await
            .map_err(folder_error)?;
        Ok(LocalFolder { path })
    }
}

#[async_trait]
impl CloudFolder for LocalFolder {
    async fn list(&self) -> Result<Vec<String>, CloudError> {
        let mut entries = tokio::fs::read_dir(&self.path)
            .await
            .map_err(folder_error)?;
        let mut names = Vec::new();
        while let Some(entry) = entries.next_entry().await.map_err(folder_error)? {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            // iCloud Drive keeps a file that isn't downloaded yet as `.<name>.icloud`.
            if let Some(evicted) = name
                .strip_prefix('.')
                .and_then(|rest| rest.strip_suffix(".icloud"))
            {
                names.push(evicted.to_owned());
            } else if !name.starts_with('.') && !name.ends_with(PARTIAL) {
                names.push(name);
            }
        }
        names.sort();
        names.dedup();
        Ok(names)
    }

    async fn read(&self, name: &str) -> Result<Vec<u8>, CloudError> {
        match tokio::fs::read(self.path.join(name)).await {
            Ok(bytes) => Ok(bytes),
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if tokio::fs::try_exists(self.path.join(format!(".{name}.icloud")))
                    .await
                    .unwrap_or(false)
                {
                    // Not downloaded yet: iCloud fetches it once it is asked for, so later.
                    return Err(CloudError::Folder(format!("{name} isn't downloaded yet")));
                }
                Err(CloudError::NotFound(name.to_owned()))
            }
            Err(e) => Err(folder_error(e)),
        }
    }

    async fn write(&self, name: &str, bytes: Vec<u8>) -> Result<(), CloudError> {
        let partial = self.path.join(format!("{name}{PARTIAL}"));
        tokio::fs::write(&partial, bytes)
            .await
            .map_err(folder_error)?;
        tokio::fs::rename(&partial, self.path.join(name))
            .await
            .map_err(folder_error)
    }

    async fn delete(&self, name: &str) -> Result<(), CloudError> {
        match tokio::fs::remove_file(self.path.join(name)).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(folder_error(e)),
        }
    }
}

fn folder_error(error: std::io::Error) -> CloudError {
    CloudError::Folder(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn files_go_into_fiets_s_folder_and_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let folder = LocalFolder::open(dir.path()).await.unwrap();

        folder.write("b.json", b"2".to_vec()).await.unwrap();
        folder.write("a.json", b"1".to_vec()).await.unwrap();
        folder.write("a.json", b"one".to_vec()).await.unwrap();

        assert_eq!(folder.list().await.unwrap(), ["a.json", "b.json"]);
        assert_eq!(folder.read("a.json").await.unwrap(), b"one");
        assert!(dir.path().join(SUBFOLDER).join("b.json").exists());
        folder.delete("a.json").await.unwrap();
        folder.delete("a.json").await.unwrap();
        assert!(matches!(
            folder.read("a.json").await.unwrap_err(),
            CloudError::NotFound(_)
        ));
    }

    #[tokio::test]
    async fn a_file_icloud_has_not_downloaded_is_listed_and_comes_later() {
        let dir = tempfile::tempdir().unwrap();
        let folder = LocalFolder::open(dir.path()).await.unwrap();
        std::fs::write(dir.path().join(SUBFOLDER).join(".c.json.icloud"), b"").unwrap();
        std::fs::write(dir.path().join(SUBFOLDER).join("d.json.partial"), b"").unwrap();

        assert_eq!(folder.list().await.unwrap(), ["c.json"]);
        assert!(folder.read("c.json").await.unwrap_err().is_transient());
    }

    #[tokio::test]
    async fn a_folder_that_is_not_there_is_refused() {
        let dir = tempfile::tempdir().unwrap();

        let result = LocalFolder::open(&dir.path().join("gone")).await;

        assert!(matches!(result, Err(CloudError::Folder(_))));
    }
}
