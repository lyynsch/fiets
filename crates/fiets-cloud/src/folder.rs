use async_trait::async_trait;

use crate::error::CloudError;

/**
 * One flat folder of named files in the rider's storage, which only Fiets writes to. Names
 * are plain ASCII (`[A-Za-z0-9._-]`), so every provider takes them as they are.
 */
#[async_trait]
pub trait CloudFolder: Send + Sync {
    /** Every file's name */
    async fn list(&self) -> Result<Vec<String>, CloudError>;
    /** Fails with `CloudError::NotFound` if the file isn't there (any more) */
    async fn read(&self, name: &str) -> Result<Vec<u8>, CloudError>;
    /** Writes the file whole, over one of the same name */
    async fn write(&self, name: &str, bytes: Vec<u8>) -> Result<(), CloudError>;
    /** Deleting a file that isn't there is fine */
    async fn delete(&self, name: &str) -> Result<(), CloudError>;
}
