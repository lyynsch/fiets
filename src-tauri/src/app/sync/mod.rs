//! Syncing between the rider's devices, through their own cloud storage: connecting (OAuth in
//! the browser and the refresh token in the keychain, or a folder on this computer), and a
//! background loop that runs a round (`engine.rs`) at startup, soon after a local change, and
//! every few minutes for the other devices' changes, never during a ride. Opt-in: nothing
//! leaves the device until the rider connects a storage. Tauri-free, so it runs in tests
//! against a folder in a temp dir.

pub mod engine;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use fiets_cloud::error::CloudError;
use fiets_cloud::folder::CloudFolder;
use fiets_cloud::google_drive::{self, GoogleDrive};
use fiets_cloud::local::LocalFolder;
use fiets_cloud::oauth::{OAuthClient, SignIn, Tokens};
use fiets_cloud::tokens::TokenSource;
use fiets_store::error::StoreError;
use fiets_store::sync::{ProfileChoice, SyncAccount, SyncDevice, SyncLog, SyncProvider};
use thiserror::Error;
use tokio::sync::{oneshot, watch, Mutex, Notify, RwLock};
use tokio::time::Instant;

use crate::app::vault::{TokenVault, VaultError};
use engine::{round_after, RoundError, UnreadableOwnFile};

const LOGGER_TARGET: &str = "Sync";

/** How often a round runs without a reason, for the other devices' changes */
const PULL_INTERVAL: Duration = Duration::from_secs(3 * 60);
/** How often the loop looks whether anything changed here */
const CHECK_INTERVAL: Duration = Duration::from_secs(5);
/** After a failed round, the next one waits at least this long, unless the rider asks */
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(60);
/** Changes that come together (a few edits) go in one round */
const SETTLE: Duration = Duration::from_secs(2);
/** How long the rider has to sign in in the browser */
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/**
 * Fiets's registrations with each provider, given at build time. A provider without one
 * can't be connected, and the profile says so.
 */
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CloudClients {
    pub google_drive: Option<(String, Option<String>)>,
    /** A folder on this computer: on desktops, whose sync clients keep one in step */
    pub folder: bool,
}

impl CloudClients {
    /** The build's. An empty one (a CI secret that isn't set) is none. */
    pub fn from_build() -> CloudClients {
        let given = |value: Option<&str>| value.filter(|v| !v.is_empty()).map(str::to_owned);
        CloudClients {
            google_drive: given(option_env!("FIETS_GOOGLE_CLIENT_ID"))
                .map(|id| (id, given(option_env!("FIETS_GOOGLE_CLIENT_SECRET")))),
            folder: cfg!(desktop),
        }
    }

    pub fn available(&self, provider: SyncProvider) -> bool {
        match provider {
            SyncProvider::GoogleDrive => self.google_drive.is_some(),
            SyncProvider::Folder => self.folder,
        }
    }

    fn oauth(&self, provider: SyncProvider) -> Option<OAuthClient> {
        match provider {
            SyncProvider::GoogleDrive => self
                .google_drive
                .clone()
                .map(|(id, secret)| google_drive::oauth_client(id, secret)),
            SyncProvider::Folder => None,
        }
    }
}

/**
 * What syncing is doing, for the profile page.
 */
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncStatus {
    /** The providers this build can connect */
    pub available: Vec<SyncProvider>,
    /** The storage Fiets syncs through; None while syncing is off */
    pub account: Option<SyncAccountStatus>,
    /** Waiting for the rider to sign in in the browser */
    pub connecting: bool,
    pub syncing: bool,
    /** Unix ms, the last round that went through */
    pub last_sync_at: Option<i64>,
    /** What went wrong last, until a round goes through */
    pub error: Option<String>,
    /** A problem that didn't stop the round, such as a device on a newer Fiets */
    pub warning: Option<String>,
    /** The storage no longer takes Fiets's access: the rider has to connect again */
    pub needs_reconnect: bool,
    /** The devices that sync through the storage, this one first */
    pub devices: Vec<SyncDevice>,
    /** After connecting, this device's profile and the other devices' differ: which to keep */
    pub profile_choice: Option<ProfileChoice>,
    /** Waiting for a ride to end before the next round */
    pub paused: bool,
    /** Bumped whenever a round changed data here: read it again */
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncAccountStatus {
    pub provider: SyncProvider,
    pub account_name: Option<String>,
    pub folder: Option<String>,
}

#[derive(Debug, Error)]
pub enum SyncServiceError {
    #[error("This build of Fiets can't connect to that storage.")]
    NotConfigured,
    #[error("Pick the folder to sync through.")]
    NoFolder,
    #[error("Fiets is connecting already. Finish in the browser.")]
    AlreadyConnecting,
    #[error("{0} didn't allow Fiets to stay connected (no refresh token). Try again.")]
    NoRefreshToken(&'static str),
    #[error("Could not open the browser: {0}")]
    Browser(String),
    #[error("Syncing is off.")]
    NotConnected,
    #[error(transparent)]
    Cloud(#[from] CloudError),
    #[error(transparent)]
    Storage(#[from] StoreError),
    #[error(transparent)]
    Vault(#[from] VaultError),
}

/** Called after a round wrote another device's changes here */
pub type MergedHook = Arc<dyn Fn() + Send + Sync>;
/** Whether rounds wait for now: true during a ride */
pub type PauseWhile = Arc<dyn Fn() -> bool + Send + Sync>;

/**
 * Syncing with the rider's other devices. Cheap to clone.
 */
#[derive(Clone)]
pub struct SyncService {
    inner: Arc<Inner>,
}

struct Inner {
    log: SyncLog,
    vault: Arc<dyn TokenVault>,
    clients: CloudClients,
    folder: RwLock<Option<Arc<dyn CloudFolder>>>,
    status: watch::Sender<SyncStatus>,
    wake: Notify,
    on_merged: std::sync::Mutex<Option<MergedHook>>,
    pause_while: std::sync::Mutex<Option<PauseWhile>>,
    /** How this device is named to the others, until the rider names it */
    device_name: String,
    cancel_sign_in: Mutex<Option<oneshot::Sender<()>>>,
    /** One round at a time, with what the rounds before found unreadable */
    running: Mutex<UnreadableOwnFile>,
}

impl SyncService {
    pub fn new(log: SyncLog, vault: Arc<dyn TokenVault>, clients: CloudClients) -> SyncService {
        let available = [SyncProvider::GoogleDrive, SyncProvider::Folder]
            .into_iter()
            .filter(|p| clients.available(*p))
            .collect();
        let (status, _) = watch::channel(SyncStatus {
            available,
            ..SyncStatus::default()
        });
        SyncService {
            inner: Arc::new(Inner {
                log,
                vault,
                clients,
                folder: RwLock::new(None),
                status,
                wake: Notify::new(),
                on_merged: std::sync::Mutex::new(None),
                pause_while: std::sync::Mutex::new(None),
                device_name: default_device_name(),
                cancel_sign_in: Mutex::new(None),
                running: Mutex::new(UnreadableOwnFile::default()),
            }),
        }
    }

    /** What to do after another device's changes were written here: sync intervals.icu */
    pub fn on_merged(&self, hook: MergedHook) {
        *self
            .inner
            .on_merged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(hook);
    }

    /**
     * When rounds wait: during a ride, so a merge never competes with the recording for the
     * database or the CPU. The next round comes once it is over.
     */
    pub fn pause_while(&self, paused: PauseWhile) {
        *self
            .inner
            .pause_while
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(paused);
    }

    pub fn status(&self) -> SyncStatus {
        self.inner.status.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<SyncStatus> {
        self.inner.status.subscribe()
    }

    /**
     * Picks up the storage of the last run, then syncs: at once, a few seconds after a local
     * change, every `PULL_INTERVAL`, and when woken. Runs until the app exits.
     */
    pub async fn run(self) {
        if let Err(e) = self.restore().await {
            log::warn!(target: LOGGER_TARGET, "Could not pick up the sync storage: {e}");
            self.update(|status| status.error = Some(e.to_string()));
        }
        let mut last_round: Option<(Instant, bool)> = None;
        let mut synced_version: Option<i64> = None;
        let mut woken = true;
        loop {
            let version = self.inner.log.local_version().await.ok();
            let changed = version.is_some() && version != synced_version;
            let due = match last_round {
                None => true,
                Some((at, ok)) => {
                    let wait = if ok {
                        Duration::ZERO
                    } else {
                        RETRY_AFTER_FAILURE
                    };
                    woken
                        || (changed && at.elapsed() >= wait)
                        || at.elapsed() >= PULL_INTERVAL.max(wait)
                }
            };
            let paused = self.paused();
            if paused != self.status().paused {
                self.update(|status| status.paused = paused);
            }
            if due && !paused && self.connected().await {
                let ok = self.round().await;
                last_round = Some((Instant::now(), ok));
                if ok {
                    // A round's own merge doesn't count as a change here.
                    synced_version = self.inner.log.local_version().await.ok();
                }
            }
            woken = tokio::select! {
                () = self.inner.wake.notified() => {
                    tokio::time::sleep(SETTLE).await;
                    true
                }
                () = tokio::time::sleep(CHECK_INTERVAL) => false,
            };
        }
    }

    /**
     * Connects a storage and syncs through it from now on: signs the rider in in the browser
     * (`open_browser`, at most `SIGN_IN_TIMEOUT` or until `cancel_connect`), or for a folder
     * uses `folder`. Keeps the refresh token in the keychain.
     */
    pub async fn connect(
        &self,
        provider: SyncProvider,
        folder: Option<String>,
        open_browser: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<SyncStatus, SyncServiceError> {
        if !self.inner.clients.available(provider) {
            return Err(SyncServiceError::NotConfigured);
        }
        let (cloud, account_name, folder) = match provider {
            SyncProvider::Folder => {
                let folder = folder.ok_or(SyncServiceError::NoFolder)?;
                let local = LocalFolder::open(&PathBuf::from(&folder)).await?;
                (Arc::new(local) as Arc<dyn CloudFolder>, None, Some(folder))
            }
            _ => {
                let client = self
                    .inner
                    .clients
                    .oauth(provider)
                    .ok_or(SyncServiceError::NotConfigured)?;
                let tokens = self
                    .sign_in_cancellable(client.clone(), open_browser)
                    .await?;
                let refresh = tokens
                    .refresh
                    .clone()
                    .ok_or(SyncServiceError::NoRefreshToken(client.provider))?;
                self.inner.vault.save(&refresh).await?;
                let (cloud, account_name) = self
                    .open_oauth(provider, client, refresh, Some(tokens))
                    .await?;
                (cloud, account_name, None)
            }
        };
        let account = self
            .inner
            .log
            .connect(
                provider,
                account_name.as_deref(),
                folder.as_deref(),
                &self.inner.device_name,
            )
            .await?;
        let devices = self.inner.log.devices().await?;
        *self.inner.folder.write().await = Some(cloud);
        self.update(|status| {
            status.account = Some(account_status(&account));
            status.needs_reconnect = false;
            status.error = None;
            status.warning = None;
            status.last_sync_at = account.last_sync_at;
            status.devices = devices;
        });
        self.sync_soon();
        Ok(self.status())
    }

    /** Stops waiting for the browser */
    pub async fn cancel_connect(&self) {
        if let Some(cancel) = self.inner.cancel_sign_in.lock().await.take() {
            let _ = cancel.send(());
        }
    }

    /**
     * Stops syncing on this device (opting out): forgets the storage and the token. The data
     * here stays, and so do this device's files in the storage, for the other devices.
     */
    pub async fn disconnect(&self) -> Result<SyncStatus, SyncServiceError> {
        let _running = self.inner.running.lock().await;
        *self.inner.folder.write().await = None;
        self.inner.vault.delete().await?;
        self.inner.log.disconnect().await?;
        self.update(|status| {
            status.account = None;
            status.syncing = false;
            status.needs_reconnect = false;
            status.error = None;
            status.warning = None;
            status.devices = Vec::new();
            status.profile_choice = None;
            status.last_sync_at = None;
        });
        Ok(self.status())
    }

    /** Names a device, this one or another, on every device */
    pub async fn rename_device(
        &self,
        site: &str,
        name: &str,
    ) -> Result<SyncStatus, SyncServiceError> {
        self.inner.log.rename_device(site, name).await?;
        self.devices_changed().await
    }

    /**
     * Removes another device from syncing: its files are deleted and ignored, on every device,
     * and it stops syncing once it hears of it. What it synced stays.
     */
    pub async fn remove_device(&self, site: &str) -> Result<SyncStatus, SyncServiceError> {
        self.inner.log.remove_device(site).await?;
        self.devices_changed().await
    }

    /** The rider chose which profile to keep after connecting */
    pub async fn keep_profile(&self, this_device: bool) -> Result<SyncStatus, SyncServiceError> {
        if self.status().account.is_none() {
            return Err(SyncServiceError::NotConnected);
        }
        self.inner.log.keep_profile(this_device).await?;
        self.update(|status| {
            status.profile_choice = None;
            if this_device {
                status.revision = status.revision.wrapping_add(1);
            }
        });
        self.sync_soon();
        Ok(self.status())
    }

    /** Runs a round soon */
    pub fn sync_soon(&self) {
        self.inner.wake.notify_one();
    }

    async fn connected(&self) -> bool {
        if self.inner.folder.read().await.is_some() {
            return true;
        }
        // A folder that wasn't there at startup (a drive mounted later) is tried again.
        let status = self.status();
        if status.account.is_some() && !status.needs_reconnect {
            if let Err(e) = self.restore().await {
                self.update(|status| status.error = Some(e.to_string()));
            }
        }
        self.inner.folder.read().await.is_some()
    }

    async fn restore(&self) -> Result<(), SyncServiceError> {
        let Some(account) = self.inner.log.account().await? else {
            return Ok(());
        };
        let devices = self.inner.log.devices().await?;
        let profile_choice = self.inner.log.profile_choice(devices.len() > 1).await?;
        self.update(|status| {
            status.account = Some(account_status(&account));
            status.last_sync_at = account.last_sync_at;
            status.devices = devices;
            status.profile_choice = profile_choice;
        });
        let cloud: Arc<dyn CloudFolder> = match account.provider {
            SyncProvider::Folder => {
                let folder = account.folder.clone().ok_or(SyncServiceError::NoFolder)?;
                Arc::new(LocalFolder::open(&PathBuf::from(folder)).await?)
            }
            provider => {
                let Some(client) = self.inner.clients.oauth(provider) else {
                    return Err(SyncServiceError::NotConfigured);
                };
                let Some(refresh) = self.inner.vault.load().await? else {
                    log::warn!(target: LOGGER_TARGET, "Connected, but the keychain has no token");
                    self.update(|status| status.needs_reconnect = true);
                    return Ok(());
                };
                let tokens = Arc::new(self.token_source(client, refresh, None));
                folder_for(provider, tokens)?
            }
        };
        *self.inner.folder.write().await = Some(cloud);
        Ok(())
    }

    async fn sign_in_cancellable(
        &self,
        client: OAuthClient,
        open_browser: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<Tokens, SyncServiceError> {
        let (cancel, cancelled) = oneshot::channel();
        {
            let mut current = self.inner.cancel_sign_in.lock().await;
            if current.as_ref().is_some_and(|c| !c.is_closed()) {
                return Err(SyncServiceError::AlreadyConnecting);
            }
            *current = Some(cancel);
        }
        self.update(|status| status.connecting = true);
        let result = async {
            let sign_in = SignIn::start(client).await?;
            open_browser(&sign_in.authorize_url()?).map_err(SyncServiceError::Browser)?;
            tokio::select! {
                result = tokio::time::timeout(SIGN_IN_TIMEOUT, sign_in.finish()) => {
                    Ok(result.map_err(|_| CloudError::SignInAbandoned)??)
                }
                _ = cancelled => Err(CloudError::SignInAbandoned.into()),
            }
        }
        .await;
        *self.inner.cancel_sign_in.lock().await = None;
        self.update(|status| status.connecting = false);
        result
    }

    /** The provider's folder for a fresh sign-in, and whose it is */
    async fn open_oauth(
        &self,
        provider: SyncProvider,
        client: OAuthClient,
        refresh: String,
        tokens: Option<Tokens>,
    ) -> Result<(Arc<dyn CloudFolder>, Option<String>), SyncServiceError> {
        let tokens = Arc::new(self.token_source(client, refresh, tokens));
        let account_name = match provider {
            SyncProvider::GoogleDrive => GoogleDrive::new(tokens.clone())?.account_name().await,
            SyncProvider::Folder => Ok(None),
        };
        let account_name = account_name.unwrap_or_else(|e| {
            log::warn!(target: LOGGER_TARGET, "Could not ask whose storage it is: {e}");
            None
        });
        Ok((folder_for(provider, tokens)?, account_name))
    }

    /** Tokens renewed as needed; a refresh token the provider replaces goes to the keychain */
    fn token_source(
        &self,
        client: OAuthClient,
        refresh: String,
        tokens: Option<Tokens>,
    ) -> TokenSource {
        let vault = self.inner.vault.clone();
        TokenSource::new(
            client,
            refresh,
            tokens,
            Arc::new(move |new_refresh| {
                let vault = vault.clone();
                tokio::spawn(async move {
                    if let Err(e) = vault.save(&new_refresh).await {
                        log::warn!(target: LOGGER_TARGET, "Could not keep the new refresh token: {e}");
                    }
                });
            }),
        )
    }

    /** Runs one round. Whether it went through. */
    async fn round(&self) -> bool {
        let mut running = self.inner.running.lock().await;
        let Some(folder) = self.inner.folder.read().await.clone() else {
            return false;
        };
        self.update(|status| status.syncing = true);
        let now = chrono::Utc::now().timestamp_millis();
        let result = round_after(
            folder.as_ref(),
            &self.inner.log,
            &self.inner.device_name,
            now,
            &mut running,
        )
        .await;
        if let Some(merged) = result
            .as_ref()
            .ok()
            .filter(|report| report.removed)
            .map(|report| report.rows_changed > 0)
        {
            drop(running);
            self.removed_elsewhere().await;
            self.update(|status| {
                status.syncing = false;
                if merged {
                    status.revision = status.revision.wrapping_add(1);
                }
            });
            if merged {
                self.run_on_merged();
            }
            return false;
        }
        let after = match &result {
            Ok(report) => {
                let devices = self.inner.log.devices().await;
                let choice = self.inner.log.profile_choice(report.devices > 0).await;
                match (devices, choice) {
                    (Ok(devices), Ok(choice)) => Some((devices, choice)),
                    (Err(e), _) | (_, Err(e)) => {
                        log::warn!(target: LOGGER_TARGET, "Could not read the devices: {e}");
                        None
                    }
                }
            }
            Err(_) => None,
        };
        let unauthorized = result
            .as_ref()
            .err()
            .is_some_and(RoundError::is_unauthorized);
        if unauthorized {
            *self.inner.folder.write().await = None;
        }
        match &result {
            Ok(report) => log::info!(target: LOGGER_TARGET, "Synced: {report:?}"),
            Err(e) => log::warn!(target: LOGGER_TARGET, "Sync failed: {e}"),
        }
        let merged = result.as_ref().is_ok_and(|report| report.rows_changed > 0);
        self.update(|status| {
            status.syncing = false;
            status.needs_reconnect |= unauthorized;
            match &result {
                Ok(report) => {
                    status.error = None;
                    status.warning = report.warnings.first().cloned().or_else(|| {
                        report.started_over.then(|| {
                            "This device's database was copied from another device. It now \
                             syncs as a device of its own."
                                .to_owned()
                        })
                    });
                    status.last_sync_at = Some(now);
                    if let Some((devices, choice)) = after {
                        status.devices = devices;
                        status.profile_choice = choice;
                    }
                    if merged {
                        status.revision = status.revision.wrapping_add(1);
                    }
                }
                Err(e) => status.error = Some(e.to_string()),
            }
        });
        if merged {
            self.run_on_merged();
        }
        result.is_ok()
    }

    /** What happens after a round merged something: intervals.icu syncs soon */
    fn run_on_merged(&self) {
        let hook = self
            .inner
            .on_merged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(hook) = hook {
            hook();
        }
    }

    /**
     * Another device removed this one: it stops syncing, as turned off, and takes a new name
     * to the others, so turning syncing on again makes it a new device rather than one they
     * ignore.
     */
    async fn removed_elsewhere(&self) {
        log::warn!(target: LOGGER_TARGET, "Another device removed this one from syncing");
        if let Err(e) = self.disconnect().await {
            log::warn!(target: LOGGER_TARGET, "Could not turn syncing off: {e}");
        }
        if let Err(e) = self
            .inner
            .log
            .start_over_as_new_device(&self.inner.device_name)
            .await
        {
            log::warn!(target: LOGGER_TARGET, "Could not start over as a new device: {e}");
        }
        self.update(|status| {
            status.error = Some(
                "Another of your devices removed this one from syncing. Turn syncing on again \
                 to sync it as a new device."
                    .into(),
            );
        });
    }

    async fn devices_changed(&self) -> Result<SyncStatus, SyncServiceError> {
        let devices = self.inner.log.devices().await?;
        self.update(|status| status.devices = devices);
        self.sync_soon();
        Ok(self.status())
    }

    fn paused(&self) -> bool {
        self.inner
            .pause_while
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .is_some_and(|paused| paused())
    }

    fn update(&self, change: impl FnOnce(&mut SyncStatus)) {
        self.inner.status.send_modify(change);
    }
}

/**
 * What this device is called to the others until the rider names it: the computer's name, or
 * what it is.
 */
fn default_device_name() -> String {
    computer_name()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty() && name != "localhost")
        .unwrap_or_else(|| {
            if cfg!(target_os = "android") {
                "Android phone".into()
            } else if cfg!(target_os = "ios") {
                "iPhone".into()
            } else {
                "Computer".into()
            }
        })
}

fn computer_name() -> Option<String> {
    if cfg!(target_os = "windows") {
        return std::env::var("COMPUTERNAME").ok();
    }
    if cfg!(target_os = "macos") {
        let output = std::process::Command::new("scutil")
            .args(["--get", "ComputerName"])
            .output()
            .ok()?;
        return String::from_utf8(output.stdout).ok();
    }
    if cfg!(target_os = "linux") {
        return std::fs::read_to_string("/etc/hostname")
            .or_else(|_| std::fs::read_to_string("/proc/sys/kernel/hostname"))
            .ok();
    }
    None
}

fn folder_for(
    provider: SyncProvider,
    tokens: Arc<TokenSource>,
) -> Result<Arc<dyn CloudFolder>, SyncServiceError> {
    Ok(match provider {
        SyncProvider::GoogleDrive => Arc::new(GoogleDrive::new(tokens)?),
        SyncProvider::Folder => return Err(SyncServiceError::NoFolder),
    })
}

fn account_status(account: &SyncAccount) -> SyncAccountStatus {
    SyncAccountStatus {
        provider: account.provider,
        account_name: account.account_name.clone(),
        folder: account.folder.clone(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use fiets_store::user_profiles::{DateFormat, UserProfile, WeightUnit};
    use fiets_store::Store;

    use super::*;
    use crate::app::vault::MemoryVault;

    // Real SQLite and a real folder in temp dirs, in real time.

    #[tokio::test]
    async fn a_provider_this_build_has_no_registration_for_is_refused() {
        let (_dir, _store, service) = device(CloudClients::default());

        let error = service
            .connect(SyncProvider::GoogleDrive, None, |_| Ok(()))
            .await
            .unwrap_err();

        assert!(matches!(error, SyncServiceError::NotConfigured));
        assert!(service.status().available.is_empty());
    }

    #[tokio::test]
    async fn two_devices_sync_through_a_shared_folder_and_the_hook_hears_of_it() {
        let shared = tempfile::tempdir().unwrap();
        let folder = shared.path().to_string_lossy().into_owned();
        let (_da, a, service_a) = device(folders());
        let (_db, b, service_b) = device(folders());
        let merged = Arc::new(AtomicUsize::new(0));
        let heard = merged.clone();
        service_b.on_merged(Arc::new(move || {
            heard.fetch_add(1, Ordering::SeqCst);
        }));
        a.profiles.save(&profile(250)).await.unwrap();

        service_a
            .connect(SyncProvider::Folder, Some(folder.clone()), |_| Ok(()))
            .await
            .unwrap();
        service_b
            .connect(SyncProvider::Folder, Some(folder), |_| Ok(()))
            .await
            .unwrap();
        assert!(service_a.round().await);
        assert!(service_b.round().await);

        assert_eq!(b.profiles.get().await.unwrap().unwrap().ftp_w, Some(250));
        let status = service_b.status();
        assert_eq!(status.devices.len(), 2, "this device and A");
        assert!(status.devices[0].this_device);
        assert_eq!(status.revision, 1);
        assert!(status.last_sync_at.is_some());
        assert_eq!(merged.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn disconnecting_stops_syncing_and_the_next_run_stays_off() {
        let shared = tempfile::tempdir().unwrap();
        let (dir, store, service) = device(folders());
        service
            .connect(
                SyncProvider::Folder,
                Some(shared.path().to_string_lossy().into_owned()),
                |_| Ok(()),
            )
            .await
            .unwrap();

        let status = service.disconnect().await.unwrap();

        assert_eq!(status.account, None);
        assert!(!service.round().await);
        drop(store);
        let again = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
        let next = SyncService::new(
            again.sync.clone(),
            Arc::new(MemoryVault::default()),
            folders(),
        );
        next.restore().await.unwrap();
        assert_eq!(next.status().account, None);
    }

    #[tokio::test]
    async fn the_profile_choice_waits_for_a_round_that_brings_the_others() {
        let shared = tempfile::tempdir().unwrap();
        let folder = shared.path().to_string_lossy().into_owned();
        let (_da, a, service_a) = device(folders());
        let (db, b, service_b) = device(folders());
        b.profiles.save(&profile(200)).await.unwrap();
        a.profiles.save(&profile(250)).await.unwrap();
        service_a
            .connect(SyncProvider::Folder, Some(folder.clone()), |_| Ok(()))
            .await
            .unwrap();
        assert!(service_a.round().await);
        service_b
            .connect(SyncProvider::Folder, Some(folder), |_| Ok(()))
            .await
            .unwrap();

        // The app quits before B's first round, and starts again
        let again = Store::open(db.path().join("fiets.db"), Arc::new(|_| {}));
        let next = SyncService::new(
            again.sync.clone(),
            Arc::new(MemoryVault::default()),
            folders(),
        );
        next.restore().await.unwrap();
        assert!(
            next.status().profile_choice.is_none(),
            "nothing to choose yet"
        );
        assert!(next.round().await);

        let choice = next.status().profile_choice.expect("asked which to keep");
        assert_eq!(choice.this_device.ftp_w, Some(200));
        drop(b);
    }

    #[tokio::test]
    async fn the_profile_offered_is_this_device_s_as_it_was_when_the_others_arrived() {
        let shared = tempfile::tempdir().unwrap();
        let folder = shared.path().to_string_lossy().into_owned();
        let (_da, a, service_a) = device(folders());
        let (_db, b, service_b) = device(folders());
        b.profiles.save(&profile(200)).await.unwrap();
        service_b
            .connect(SyncProvider::Folder, Some(folder.clone()), |_| Ok(()))
            .await
            .unwrap();
        // Alone in the storage so far (or the others' files not copied in yet)
        assert!(service_b.round().await);
        assert!(service_b.status().profile_choice.is_none());
        b.profiles.save(&profile(210)).await.unwrap();
        assert!(service_b.round().await);

        a.profiles.save(&profile(250)).await.unwrap();
        service_a
            .connect(SyncProvider::Folder, Some(folder), |_| Ok(()))
            .await
            .unwrap();
        assert!(service_a.round().await);
        assert!(service_b.round().await);

        let choice = service_b
            .status()
            .profile_choice
            .expect("asked which to keep");
        assert_eq!(choice.this_device.ftp_w, Some(210));
        assert_eq!(choice.synced.ftp_w, Some(250));
    }

    #[tokio::test]
    async fn the_next_run_picks_up_the_folder() {
        let shared = tempfile::tempdir().unwrap();
        let (dir, _store, service) = device(folders());
        service
            .connect(
                SyncProvider::Folder,
                Some(shared.path().to_string_lossy().into_owned()),
                |_| Ok(()),
            )
            .await
            .unwrap();

        let again = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
        let next = SyncService::new(
            again.sync.clone(),
            Arc::new(MemoryVault::default()),
            folders(),
        );
        next.restore().await.unwrap();

        assert_eq!(
            next.status().account.unwrap().folder.as_deref(),
            Some(shared.path().to_string_lossy().as_ref())
        );
        assert!(next.round().await);
    }

    #[tokio::test]
    async fn a_folder_that_is_not_there_is_refused() {
        let (_dir, _store, service) = device(folders());

        let error = service
            .connect(SyncProvider::Folder, Some("/nowhere/fiets".into()), |_| {
                Ok(())
            })
            .await
            .unwrap_err();

        assert!(
            matches!(error, SyncServiceError::Cloud(CloudError::Folder(_))),
            "{error}"
        );
        assert_eq!(service.status().account, None);
    }

    fn folders() -> CloudClients {
        CloudClients {
            folder: true,
            ..CloudClients::default()
        }
    }

    #[tokio::test]
    async fn a_device_removed_on_another_turns_syncing_off_and_comes_back_as_a_new_one() {
        let shared = tempfile::tempdir().unwrap();
        let folder = shared.path().to_string_lossy().into_owned();
        let (_da, a, service_a) = device(folders());
        let (_db, b, service_b) = device(folders());
        for service in [&service_a, &service_b] {
            service
                .connect(SyncProvider::Folder, Some(folder.clone()), |_| Ok(()))
                .await
                .unwrap();
            assert!(service.round().await);
        }
        assert!(service_a.round().await);
        let old = b.sync.site_id().await.unwrap();

        service_a.remove_device(&old).await.unwrap();
        a.profiles.save(&profile(260)).await.unwrap();
        assert!(service_a.round().await);
        let revision = service_b.status().revision;
        assert!(!service_b.round().await);

        let status = service_b.status();
        assert_eq!(status.account, None);
        assert!(!status.syncing);
        assert_eq!(
            status.revision,
            revision + 1,
            "what the last round merged is shown"
        );
        assert_eq!(b.profiles.get().await.unwrap().unwrap().ftp_w, Some(260));
        assert!(status.error.unwrap().contains("removed this one"));
        assert_ne!(b.sync.site_id().await.unwrap(), old);
        service_b
            .connect(SyncProvider::Folder, Some(folder), |_| Ok(()))
            .await
            .unwrap();
        assert!(service_b.round().await);
        assert!(service_a.round().await);
        assert_eq!(
            service_a.status().devices.len(),
            2,
            "A and B, under its new id"
        );
    }

    #[tokio::test]
    async fn rounds_wait_while_paused() {
        let (_dir, _store, service) = device(folders());
        let riding = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let flag = riding.clone();
        service.pause_while(Arc::new(move || flag.load(Ordering::SeqCst)));

        assert!(service.paused());
        riding.store(false, Ordering::SeqCst);
        assert!(!service.paused());
    }

    fn device(clients: CloudClients) -> (tempfile::TempDir, Store, SyncService) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
        let service = SyncService::new(
            store.sync.clone(),
            Arc::new(MemoryVault::default()),
            clients,
        );
        (dir, store, service)
    }

    fn profile(ftp_w: u16) -> UserProfile {
        UserProfile {
            name: "Lyn".into(),
            weight_g: None,
            ftp_w: Some(ftp_w),
            date_format: DateFormat::System,
            weight_unit: WeightUnit::Kg,
        }
    }
}
