//! Where Fiets keeps its secrets: the OS keychain (Keychain on macOS, Credential Manager on
//! Windows, the Secret Service on Linux; on Android a Keystore key, through `app::android`),
//! never the database or a file. One entry each: the intervals.icu token, and the cloud
//! storage's refresh token for syncing.

use async_trait::async_trait;
use thiserror::Error;

#[cfg(not(target_os = "android"))]
const SERVICE: &str = "dev.fiets";

/**
 * Which secret a vault keeps. The names are the keychain's accounts, which never change: a new
 * name would lose what riders have kept under the old one.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultEntry {
    /** The intervals.icu access token */
    Intervals,
    /** The refresh token of the cloud storage the devices sync through */
    CloudSync,
}

impl VaultEntry {
    pub fn name(self) -> &'static str {
        match self {
            VaultEntry::Intervals => "intervals.icu",
            VaultEntry::CloudSync => "cloud sync",
        }
    }
}

#[derive(Debug, Error)]
#[error("The system keychain failed: {0}")]
pub struct VaultError(String);

#[cfg(target_os = "android")]
impl VaultError {
    pub fn new(message: impl Into<String>) -> VaultError {
        VaultError(message.into())
    }
}

/**
 * Keeps one secret.
 */
#[async_trait]
pub trait TokenVault: Send + Sync {
    async fn load(&self) -> Result<Option<String>, VaultError>;
    async fn save(&self, secret: &str) -> Result<(), VaultError>;
    /** Deleting a secret that isn't there is fine */
    async fn delete(&self) -> Result<(), VaultError>;
}

/**
 * The OS keychain. Its calls block, so they run on tokio's blocking threads. The `keyring`
 * crate has no Android backend.
 */
#[cfg(not(target_os = "android"))]
pub struct KeyringVault(pub VaultEntry);

#[cfg(not(target_os = "android"))]
#[async_trait]
impl TokenVault for KeyringVault {
    async fn load(&self) -> Result<Option<String>, VaultError> {
        blocking(self.0, |entry| match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e),
        })
        .await
    }

    async fn save(&self, secret: &str) -> Result<(), VaultError> {
        let secret = secret.to_owned();
        blocking(self.0, move |entry| entry.set_password(&secret)).await
    }

    async fn delete(&self) -> Result<(), VaultError> {
        blocking(self.0, |entry| match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e),
        })
        .await
    }
}

#[cfg(not(target_os = "android"))]
async fn blocking<T: Send + 'static>(
    which: VaultEntry,
    call: impl FnOnce(&keyring::Entry) -> keyring::Result<T> + Send + 'static,
) -> Result<T, VaultError> {
    tokio::task::spawn_blocking(move || {
        let entry = keyring::Entry::new(SERVICE, which.name())?;
        call(&entry)
    })
    .await
    .map_err(|e| VaultError(e.to_string()))?
    .map_err(|e| VaultError(e.to_string()))
}

/**
 * A vault in memory, for tests and the e2e server.
 */
#[cfg(any(test, feature = "e2e"))]
#[derive(Default)]
pub struct MemoryVault {
    secret: std::sync::Mutex<Option<String>>,
}

#[cfg(any(test, feature = "e2e"))]
#[async_trait]
impl TokenVault for MemoryVault {
    async fn load(&self) -> Result<Option<String>, VaultError> {
        Ok(self
            .secret
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone())
    }

    async fn save(&self, secret: &str) -> Result<(), VaultError> {
        *self
            .secret
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(secret.to_owned());
        Ok(())
    }

    async fn delete(&self) -> Result<(), VaultError> {
        *self
            .secret
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        Ok(())
    }
}
