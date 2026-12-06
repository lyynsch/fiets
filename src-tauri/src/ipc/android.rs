//! What Android's plugins (`BluetoothPlugin.kt`, `TokenVaultPlugin.kt` in `gen/android`)
//! answer, and the arguments they take. Kotlin, not the frontend, is on the other side.

use serde::Deserialize;
#[cfg(target_os = "android")]
use serde::Serialize;
#[cfg(target_os = "android")]
use tauri::ipc::Channel;

use crate::bluetooth::adapter_state::BluetoothStatus;

/**
 * Bluetooth's state as the plugin tells it (`state`, `requestAccess` and each change on the
 * `watchState` channel): `{ "state": "on" }`.
 */
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlatformStateDto {
    pub state: PlatformStatusDto,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PlatformStatusDto {
    On,
    Off,
    Unknown,
    /** No Bluetooth adapter */
    Unavailable,
    /** Fiets lacks a permission Bluetooth needs */
    Unauthorized,
}

/**
 * `watchState`'s argument: the channel the plugin sends each change on.
 */
#[cfg(target_os = "android")]
#[derive(Serialize)]
pub struct WatchStateArgs {
    pub channel: Channel<PlatformStateDto>,
}

/**
 * The token `loadToken` found: `{}` without one, `{ "token": "…" }` with one.
 */
#[derive(Deserialize, Debug, Default, PartialEq, Eq)]
pub struct StoredTokenDto {
    #[serde(default)]
    pub token: Option<String>,
}

/**
 * `saveToken`'s argument.
 */
#[cfg(target_os = "android")]
#[derive(Serialize)]
pub struct SaveTokenArgs {
    pub token: String,
    /** Which token, none for the intervals.icu one */
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/**
 * `loadToken`'s and `deleteToken`'s argument: which token, none for the intervals.icu one.
 */
#[cfg(target_os = "android")]
#[derive(Serialize)]
pub struct TokenNameArgs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl From<PlatformStateDto> for BluetoothStatus {
    fn from(state: PlatformStateDto) -> BluetoothStatus {
        match state.state {
            PlatformStatusDto::On => BluetoothStatus::On,
            PlatformStatusDto::Off => BluetoothStatus::Off,
            PlatformStatusDto::Unknown => BluetoothStatus::Unknown,
            PlatformStatusDto::Unavailable => BluetoothStatus::Unavailable,
            PlatformStatusDto::Unauthorized => BluetoothStatus::Unauthorized,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_each_state_the_plugin_sends() {
        let statuses = [
            ("on", BluetoothStatus::On),
            ("off", BluetoothStatus::Off),
            ("unknown", BluetoothStatus::Unknown),
            ("unavailable", BluetoothStatus::Unavailable),
            ("unauthorized", BluetoothStatus::Unauthorized),
        ];
        for (state, status) in statuses {
            let json = format!(r#"{{"state":"{state}"}}"#);
            let dto: PlatformStateDto = serde_json::from_str(&json).unwrap();
            assert_eq!(BluetoothStatus::from(dto), status, "{json}");
        }
    }

    #[test]
    fn reads_a_stored_token_or_none() {
        let stored: StoredTokenDto = serde_json::from_str(r#"{"token":"abc"}"#).unwrap();
        assert_eq!(stored.token.as_deref(), Some("abc"));

        let none: StoredTokenDto = serde_json::from_str("{}").unwrap();
        assert_eq!(none, StoredTokenDto::default());
    }
}
