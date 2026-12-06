use serde::{Deserialize, Serialize};

use fiets_store::sync::SyncProvider;

use crate::app::sync::{SyncAccountStatus, SyncStatus};

/**
 * Where the devices meet. `SyncProvider` in src/sync/sync.models.ts. Also an argument.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncProviderDto {
    Dropbox,
    GoogleDrive,
    OneDrive,
    Folder,
}

/**
 * Syncing with the rider's other devices. `SyncStatus` in src/sync/sync.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatusDto {
    /** The providers this build can connect */
    pub available: Vec<SyncProviderDto>,
    /** The storage Fiets syncs through, null while syncing is off */
    pub account: Option<SyncAccountDto>,
    /** Waiting for the rider to sign in in the browser */
    pub connecting: bool,
    pub syncing: bool,
    /** Unix ms, the last round that went through */
    pub last_sync_at: Option<i64>,
    /** What went wrong last, until a round goes through */
    pub error: Option<String>,
    /** A problem that didn't stop syncing */
    pub warning: Option<String>,
    /** The storage no longer takes Fiets's access: connect again */
    pub needs_reconnect: bool,
    /** The other devices that sync through the storage */
    pub devices: usize,
    /** Changes whenever another device's changes were written here: read everything again */
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncAccountDto {
    pub provider: SyncProviderDto,
    pub account_name: Option<String>,
    pub folder: Option<String>,
}

impl From<SyncProvider> for SyncProviderDto {
    fn from(provider: SyncProvider) -> SyncProviderDto {
        match provider {
            SyncProvider::Dropbox => SyncProviderDto::Dropbox,
            SyncProvider::GoogleDrive => SyncProviderDto::GoogleDrive,
            SyncProvider::OneDrive => SyncProviderDto::OneDrive,
            SyncProvider::Folder => SyncProviderDto::Folder,
        }
    }
}

impl From<SyncProviderDto> for SyncProvider {
    fn from(provider: SyncProviderDto) -> SyncProvider {
        match provider {
            SyncProviderDto::Dropbox => SyncProvider::Dropbox,
            SyncProviderDto::GoogleDrive => SyncProvider::GoogleDrive,
            SyncProviderDto::OneDrive => SyncProvider::OneDrive,
            SyncProviderDto::Folder => SyncProvider::Folder,
        }
    }
}

impl From<&SyncStatus> for SyncStatusDto {
    fn from(status: &SyncStatus) -> SyncStatusDto {
        SyncStatusDto {
            available: status
                .available
                .iter()
                .copied()
                .map(SyncProviderDto::from)
                .collect(),
            account: status.account.as_ref().map(SyncAccountDto::from),
            connecting: status.connecting,
            syncing: status.syncing,
            last_sync_at: status.last_sync_at,
            error: status.error.clone(),
            warning: status.warning.clone(),
            needs_reconnect: status.needs_reconnect,
            devices: status.devices,
            revision: status.revision,
        }
    }
}

impl From<&SyncAccountStatus> for SyncAccountDto {
    fn from(account: &SyncAccountStatus) -> SyncAccountDto {
        SyncAccountDto {
            provider: account.provider.into(),
            account_name: account.account_name.clone(),
            folder: account.folder.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_is_camel_case() {
        let status = SyncStatusDto::from(&SyncStatus {
            available: vec![SyncProvider::GoogleDrive, SyncProvider::Folder],
            account: Some(SyncAccountStatus {
                provider: SyncProvider::OneDrive,
                account_name: Some("Lyn".into()),
                folder: None,
            }),
            connecting: false,
            syncing: true,
            last_sync_at: Some(1_000),
            error: None,
            warning: Some("newer".into()),
            needs_reconnect: false,
            devices: 2,
            revision: 7,
        });

        assert_eq!(
            serde_json::to_value(status).unwrap(),
            serde_json::json!({
                "available": ["googleDrive", "folder"],
                "account": { "provider": "oneDrive", "accountName": "Lyn", "folder": null },
                "connecting": false,
                "syncing": true,
                "lastSyncAt": 1_000,
                "error": null,
                "warning": "newer",
                "needsReconnect": false,
                "devices": 2,
                "revision": 7,
            })
        );
    }

    #[test]
    fn a_provider_argument_reads_back() {
        let provider: SyncProviderDto = serde_json::from_str("\"dropbox\"").unwrap();

        assert_eq!(SyncProvider::from(provider), SyncProvider::Dropbox);
    }
}
