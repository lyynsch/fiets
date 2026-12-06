//! What Android does for Fiets through the app's Kotlin plugins (in `gen/android`):
//! Bluetooth's state and the permissions it needs (`BluetoothPlugin.kt`), for
//! `bluetooth::android`, keeping the intervals.icu token (`TokenVaultPlugin.kt`), for
//! `IntervalsService`, and keeping the screen on during a ride (`ScreenPlugin.kt`), for
//! `app::screen`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use futures::stream::{self, BoxStream, StreamExt};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::plugin::mobile::PluginInvokeError;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{App, Manager, Runtime};
use tokio::sync::mpsc;

use crate::app::vault::{TokenVault, VaultEntry, VaultError};
use crate::app::screen::{ScreenAwake, ScreenError};
use crate::bluetooth::adapter_state::BluetoothStatus;
use crate::bluetooth::android::{set_platform, PlatformBluetooth};
use crate::ipc::android::{
    PlatformStateDto, SaveTokenArgs, StoredTokenDto, TokenNameArgs, WatchStateArgs,
};

const LOGGER_TARGET: &str = "Android";
const PLUGIN_PACKAGE: &str = "dev.fiets";

/**
 * The Tauri plugins that register the Kotlin ones, one each: Tauri keeps one Kotlin plugin per
 * Tauri plugin, a second registration replaces the first. Bluetooth's goes to
 * `bluetooth::android`; the token vault and the screen are managed for [`token_vault`] and
 * [`screen`]. Add them before anything uses Bluetooth; their setup runs before the app's.
 */
pub fn plugins<R: Runtime>() -> [TauriPlugin<R>; 3] {
    [
        Builder::new("fiets-bluetooth")
            .setup(|_app, api| {
                let handle = api.register_android_plugin(PLUGIN_PACKAGE, "BluetoothPlugin")?;
                set_platform(Arc::new(AndroidBluetooth {
                    handle,
                    asked: AtomicBool::new(false),
                }));
                Ok(())
            })
            .build(),
        Builder::new("fiets-token-vault")
            .setup(|app, api| {
                let handle = api.register_android_plugin(PLUGIN_PACKAGE, "TokenVaultPlugin")?;
                app.manage(AndroidVault(handle));
                Ok(())
            })
            .build(),
        Builder::new("fiets-screen")
            .setup(|app, api| {
                let handle = api.register_android_plugin(PLUGIN_PACKAGE, "ScreenPlugin")?;
                app.manage(AndroidScreenAwake(Arc::new(AndroidScreen { handle })));
                Ok(())
            })
            .build(),
    ]
}

/**
 * The vault [`plugins`] set up for `entry`: the secret encrypted with a key in the Android
 * Keystore.
 */
pub fn token_vault<R: Runtime>(app: &App<R>, entry: VaultEntry) -> Arc<dyn TokenVault> {
    match app.try_state::<AndroidVault<R>>() {
        Some(vault) => Arc::new(KeystoreVault {
            handle: vault.0.clone(),
            entry,
        }),
        None => {
            log::error!(target: LOGGER_TARGET, "The token vault plugin isn't set up.");
            Arc::new(MissingVault)
        }
    }
}

/**
 * The screen [`plugins`] set up: the activity's window kept on. None without the plugin.
 */
pub fn screen<R: Runtime>(app: &App<R>) -> Option<Arc<dyn ScreenAwake>> {
    let screen = app.try_state::<AndroidScreenAwake>();
    if screen.is_none() {
        log::error!(target: LOGGER_TARGET, "The screen plugin isn't set up.");
    }
    screen.map(|screen| screen.0.clone())
}

struct AndroidVault<R: Runtime>(PluginHandle<R>);

struct AndroidScreenAwake(Arc<dyn ScreenAwake>);

/**
 * Keeps the activity's window on (`FLAG_KEEP_SCREEN_ON`): the display stays on while Fiets is
 * in front, without a permission.
 */
struct AndroidScreen<R: Runtime> {
    handle: PluginHandle<R>,
}

impl<R: Runtime> ScreenAwake for AndroidScreen<R> {
    fn keep_on(&self) -> Result<(), ScreenError> {
        self.handle
            .run_mobile_plugin::<()>("keepScreenOn", ())
            .map_err(|e| ScreenError(e.to_string()))
    }

    fn allow_off(&self) -> Result<(), ScreenError> {
        self.handle
            .run_mobile_plugin::<()>("allowScreenOff", ())
            .map_err(|e| ScreenError(e.to_string()))
    }
}

struct KeystoreVault<R: Runtime> {
    handle: PluginHandle<R>,
    entry: VaultEntry,
}

#[async_trait]
impl<R: Runtime> TokenVault for KeystoreVault<R> {
    async fn load(&self) -> Result<Option<String>, VaultError> {
        let args = self.name_args();
        let stored = self
            .run(|handle| handle.run_mobile_plugin::<StoredTokenDto>("loadToken", args))
            .await?;
        Ok(stored.token)
    }

    async fn save(&self, secret: &str) -> Result<(), VaultError> {
        let args = SaveTokenArgs {
            token: secret.to_owned(),
            name: self.name_args().name,
        };
        self.run(|handle| handle.run_mobile_plugin::<()>("saveToken", args))
            .await
    }

    async fn delete(&self) -> Result<(), VaultError> {
        let args = self.name_args();
        self.run(|handle| handle.run_mobile_plugin::<()>("deleteToken", args))
            .await
    }
}

impl<R: Runtime> KeystoreVault<R> {
    /**
     * Which secret: none for the intervals.icu token, which the plugin kept alone before, so
     * riders keep theirs.
     */
    fn name_args(&self) -> TokenNameArgs {
        TokenNameArgs {
            name: match self.entry {
                VaultEntry::Intervals => None,
                other => Some(other.name().to_owned()),
            },
        }
    }

    /** Calls the plugin off the async threads: the call blocks until it answers. */
    async fn run<T: Send + 'static>(
        &self,
        call: impl FnOnce(PluginHandle<R>) -> Result<T, PluginInvokeError> + Send + 'static,
    ) -> Result<T, VaultError> {
        let handle = self.handle.clone();
        tokio::task::spawn_blocking(move || call(handle))
            .await
            .map_err(|e| VaultError::new(e.to_string()))?
            .map_err(|e| VaultError::new(e.to_string()))
    }
}

/** Where the token would go without the plugin: every call fails. */
struct MissingVault;

#[async_trait]
impl TokenVault for MissingVault {
    async fn load(&self) -> Result<Option<String>, VaultError> {
        Err(missing())
    }

    async fn save(&self, _secret: &str) -> Result<(), VaultError> {
        Err(missing())
    }

    async fn delete(&self) -> Result<(), VaultError> {
        Err(missing())
    }
}

fn missing() -> VaultError {
    VaultError::new("Android's token vault isn't set up")
}

struct AndroidBluetooth<R: Runtime> {
    handle: PluginHandle<R>,
    /** Whether `request_access` asked the rider already. */
    asked: AtomicBool,
}

#[async_trait]
impl<R: Runtime> PlatformBluetooth for AndroidBluetooth<R> {
    async fn status(&self) -> BluetoothStatus {
        self.call("state").await
    }

    async fn request_access(&self) -> BluetoothStatus {
        if self.asked.swap(true, Ordering::SeqCst) {
            return self.status().await;
        }
        self.call("requestAccess").await
    }

    fn changes(&self) -> BoxStream<'static, BluetoothStatus> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let channel = Channel::new(move |body: InvokeResponseBody| {
            match body.deserialize::<PlatformStateDto>() {
                Ok(state) => {
                    // The stream was dropped: nothing follows the state any more.
                    let _ = sender.send(BluetoothStatus::from(state));
                }
                Err(e) => {
                    log::warn!(target: LOGGER_TARGET, "Unexpected state from the plugin: {e}")
                }
            }
            Ok(())
        });
        let handle = self.handle.clone();
        let watch = async move {
            let watched = tokio::task::spawn_blocking(move || {
                handle.run_mobile_plugin::<()>("watchState", WatchStateArgs { channel })
            })
            .await;
            match watched {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    log::warn!(target: LOGGER_TARGET, "Can't follow Bluetooth's state: {e}")
                }
                Err(e) => log::warn!(target: LOGGER_TARGET, "Can't follow Bluetooth's state: {e}"),
            }
        };
        let changes = stream::unfold(receiver, |mut receiver| async move {
            receiver.recv().await.map(|status| (status, receiver))
        });
        stream::once(watch)
            .filter_map(|()| async { None })
            .chain(changes)
            .boxed()
    }
}

impl<R: Runtime> AndroidBluetooth<R> {
    /**
     * Calls a plugin command without arguments that answers with the state, off the async
     * threads: the call blocks until Kotlin answers, which for `requestAccess` is when the rider
     * has.
     */
    async fn call(&self, command: &'static str) -> BluetoothStatus {
        let handle = self.handle.clone();
        let answer = tokio::task::spawn_blocking(move || {
            handle.run_mobile_plugin::<PlatformStateDto>(command, ())
        })
        .await;
        match answer {
            Ok(Ok(state)) => state.into(),
            Ok(Err(e)) => {
                log::warn!(target: LOGGER_TARGET, "{command} failed: {e}");
                BluetoothStatus::Unknown
            }
            Err(e) => {
                log::warn!(target: LOGGER_TARGET, "{command} failed: {e}");
                BluetoothStatus::Unknown
            }
        }
    }
}
