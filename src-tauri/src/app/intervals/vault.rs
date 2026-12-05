//! Where the intervals.icu token is kept: the OS keychain (Keychain on macOS, Credential
//! Manager on Windows, the Secret Service on Linux; on Android a Keystore key, through
//! `app::android`), never the database or a file.

use async_trait::async_trait;
use thiserror::Error;
use fiets_intervals::api::AccessToken;

#[cfg(not(target_os = "android"))]
const SERVICE: &str = "dev.fiets";
#[cfg(not(target_os = "android"))]
const ACCOUNT: &str = "intervals.icu";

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
 * Keeps the one token Fiets has.
 */
#[async_trait]
pub trait TokenVault: Send + Sync {
    async fn load(&self) -> Result<Option<AccessToken>, VaultError>;
    async fn save(&self, token: &AccessToken) -> Result<(), VaultError>;
    /** Deleting a token that isn't there is fine */
    async fn delete(&self) -> Result<(), VaultError>;
}

/**
 * The OS keychain. Its calls block, so they run on tokio's blocking threads. The `keyring`
 * crate has no Android backend.
 */
#[cfg(not(target_os = "android"))]
pub struct KeyringVault;

#[cfg(not(target_os = "android"))]
#[async_trait]
impl TokenVault for KeyringVault {
    async fn load(&self) -> Result<Option<AccessToken>, VaultError> {
        blocking(|entry| match entry.get_password() {
            Ok(token) => Ok(Some(AccessToken::new(token))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e),
        })
        .await
    }

    async fn save(&self, token: &AccessToken) -> Result<(), VaultError> {
        let token = token.clone();
        blocking(move |entry| entry.set_password(token.secret())).await
    }

    async fn delete(&self) -> Result<(), VaultError> {
        blocking(|entry| match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e),
        })
        .await
    }
}

#[cfg(not(target_os = "android"))]
async fn blocking<T: Send + 'static>(
    call: impl FnOnce(&keyring::Entry) -> keyring::Result<T> + Send + 'static,
) -> Result<T, VaultError> {
    tokio::task::spawn_blocking(move || {
        let entry = keyring::Entry::new(SERVICE, ACCOUNT)?;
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
    token: std::sync::Mutex<Option<AccessToken>>,
}

#[cfg(any(test, feature = "e2e"))]
#[async_trait]
impl TokenVault for MemoryVault {
    async fn load(&self) -> Result<Option<AccessToken>, VaultError> {
        Ok(self.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone())
    }

    async fn save(&self, token: &AccessToken) -> Result<(), VaultError> {
        *self.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(token.clone());
        Ok(())
    }

    async fn delete(&self) -> Result<(), VaultError> {
        *self.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        Ok(())
    }
}
