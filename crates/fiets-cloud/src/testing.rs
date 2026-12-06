//! A cloud folder in memory, for the app's tests: two devices share one.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;

use crate::error::CloudError;
use crate::folder::CloudFolder;

#[derive(Default)]
pub struct MemoryFolder {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    /** The next call fails with this */
    fail_next: Mutex<Option<CloudError>>,
}

impl MemoryFolder {
    pub fn names(&self) -> Vec<String> {
        self.files().keys().cloned().collect()
    }

    pub fn fail_next(&self, error: CloudError) {
        *self
            .fail_next
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(error);
    }

    fn files(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Vec<u8>>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn failure(&self) -> Result<(), CloudError> {
        match self
            .fail_next
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

#[async_trait]
impl CloudFolder for MemoryFolder {
    async fn list(&self) -> Result<Vec<String>, CloudError> {
        self.failure()?;
        Ok(self.names())
    }

    async fn read(&self, name: &str) -> Result<Vec<u8>, CloudError> {
        self.failure()?;
        self.files()
            .get(name)
            .cloned()
            .ok_or_else(|| CloudError::NotFound(name.to_owned()))
    }

    async fn write(&self, name: &str, bytes: Vec<u8>) -> Result<(), CloudError> {
        self.failure()?;
        self.files().insert(name.to_owned(), bytes);
        Ok(())
    }

    async fn delete(&self, name: &str) -> Result<(), CloudError> {
        self.failure()?;
        self.files().remove(name);
        Ok(())
    }
}
