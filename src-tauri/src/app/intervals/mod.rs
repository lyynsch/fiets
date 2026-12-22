//! intervals.icu in the app: connecting (OAuth in the browser, the token in the keychain), and
//! a background loop that uploads the rides and keeps the plans in step with the calendar.
//! Tauri-free, so it runs in tests against `fiets_intervals::testing::FakeIntervals`.

pub mod plan_sync;
pub mod uploads;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::Local;
use fiets_intervals::api::{AccessToken, Athlete, IntervalsApi};
use fiets_intervals::client::IntervalsClient;
use fiets_intervals::error::IntervalsError;
use fiets_intervals::oauth::{Authorization, SignIn};
use fiets_store::error::StoreError;
use fiets_store::intervals::IntervalsLinks;
use fiets_store::workout_history::CompletedWorkoutId;
use thiserror::Error;
use tokio::sync::{oneshot, watch, Mutex, Notify, RwLock};
use tokio::time::Instant;

use crate::app::vault::{TokenVault, VaultError};
use plan_sync::{sync_plans, LocalDays};
use uploads::{send_efforts, upload_due};

const LOGGER_TARGET: &str = "Intervals";

/**
 * Fiets's OAuth client id on intervals.icu, given at build time. Without it the app can't
 * connect, and says so.
 */
pub const CLIENT_ID: Option<&str> = option_env!("FIETS_INTERVALS_CLIENT_ID");

/** How often the plans are synced without a reason */
const PLAN_INTERVAL: Duration = Duration::from_secs(30 * 60);
/** How often the upload queue is looked at without a reason */
const UPLOAD_INTERVAL: Duration = Duration::from_secs(60);
/** Changes that come together (a few edits, a ride being saved) go in one sync */
const SETTLE: Duration = Duration::from_secs(3);
/** How long the rider has to sign in in the browser */
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/**
 * What the connection to intervals.icu is doing, for the profile page.
 */
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IntervalsStatus {
    /** Whether this build can connect (has a client id) */
    pub configured: bool,
    /** The account Fiets is connected to */
    pub account: Option<IntervalsAccountStatus>,
    /** Waiting for the rider to sign in in the browser */
    pub connecting: bool,
    pub syncing: bool,
    /** Unix ms, the last plan sync that went through */
    pub last_sync_at: Option<i64>,
    /** What went wrong last, until something goes through */
    pub error: Option<String>,
    /** intervals.icu no longer accepts the token: the rider has to connect again */
    pub needs_reconnect: bool,
    /** Planned rides on intervals.icu that Fiets can't run */
    pub not_runnable: usize,
    /**
     * While not connected here: the athlete the plans are linked to (connected on another
     * device that syncs, or here before), by name
     */
    pub linked_athlete: Option<String>,
    /** Bumped whenever a sync changed the plans or the rides' uploads: read them again */
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntervalsAccountStatus {
    pub athlete_id: String,
    pub athlete_name: Option<String>,
}

#[derive(Debug, Error)]
pub enum IntervalsServiceError {
    #[error("This build of Fiets can't connect to intervals.icu: it has no client id.")]
    NotConfigured,
    #[error("Fiets is connecting to intervals.icu already. Finish in the browser.")]
    AlreadyConnecting,
    #[error("Could not open the browser: {0}")]
    Browser(String),
    /**
     * Signed in as another athlete than the plans are linked to (maybe on another device):
     * not connected, unless the rider says so
     */
    #[error("Your plans are linked to {linked}'s intervals.icu account, and you signed in as {signed_in}.")]
    AnotherAthlete { linked: String, signed_in: String },
    #[error(transparent)]
    Intervals(#[from] IntervalsError),
    #[error(transparent)]
    Storage(#[from] StoreError),
    #[error(transparent)]
    Vault(#[from] VaultError),
}

/**
 * What a sync or an upload stopped at.
 */
#[derive(Debug, Error)]
pub enum SyncError {
    #[error(transparent)]
    Intervals(#[from] IntervalsError),
    #[error(transparent)]
    Storage(#[from] StoreError),
}

/** Makes the API for a token: `IntervalsClient` in the app, the fake in tests */
pub type ClientFactory =
    Arc<dyn Fn(AccessToken) -> Result<Arc<dyn IntervalsApi>, IntervalsError> + Send + Sync>;

/**
 * The intervals.icu connection and its background work. Cheap to clone.
 */
#[derive(Clone)]
pub struct IntervalsService {
    inner: Arc<Inner>,
}

struct Inner {
    links: IntervalsLinks,
    vault: Arc<dyn TokenVault>,
    client_id: Option<String>,
    clients: ClientFactory,
    api: RwLock<Option<Arc<dyn IntervalsApi>>>,
    status: watch::Sender<IntervalsStatus>,
    wake: Notify,
    plans_due: AtomicBool,
    /** Stops the sign-in in progress */
    cancel_sign_in: Mutex<Option<oneshot::Sender<()>>>,
    /** One sync or upload round at a time */
    running: Mutex<()>,
}

impl IntervalsService {
    pub fn new(
        links: IntervalsLinks,
        vault: Arc<dyn TokenVault>,
        client_id: Option<&str>,
        clients: ClientFactory,
    ) -> IntervalsService {
        let (status, _) = watch::channel(IntervalsStatus {
            configured: client_id.is_some(),
            ..IntervalsStatus::default()
        });
        IntervalsService {
            inner: Arc::new(Inner {
                links,
                vault,
                client_id: client_id.map(str::to_owned),
                clients,
                api: RwLock::new(None),
                status,
                wake: Notify::new(),
                plans_due: AtomicBool::new(true),
                cancel_sign_in: Mutex::new(None),
                running: Mutex::new(()),
            }),
        }
    }

    /** The app's: the real client, the token in `vault` (the OS's), the build's client id */
    pub fn for_app(links: IntervalsLinks, vault: Arc<dyn TokenVault>) -> IntervalsService {
        IntervalsService::new(links, vault, CLIENT_ID, real_clients())
    }

    /**
     * The e2e server's: no client id, whatever the build has, and the token in memory, so it
     * can't connect and never reads the rider's keychain. It shows as a build that can't
     * connect.
     */
    #[cfg(feature = "e2e")]
    pub fn unconfigured(links: IntervalsLinks) -> IntervalsService {
        IntervalsService::new(
            links,
            Arc::new(crate::app::vault::MemoryVault::default()),
            None,
            real_clients(),
        )
    }

    pub fn status(&self) -> IntervalsStatus {
        self.inner.status.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<IntervalsStatus> {
        self.inner.status.subscribe()
    }

    /**
     * Picks up the connection of the last run, then uploads and syncs: when woken, the plans
     * every `PLAN_INTERVAL`, the uploads every `UPLOAD_INTERVAL`. Runs until the app exits.
     */
    pub async fn run(self) {
        if let Err(e) = self.restore().await {
            log::warn!(target: LOGGER_TARGET, "Could not pick up the connection: {e}");
            self.update(|status| status.error = Some(e.to_string()));
        }
        let mut plans_synced: Option<Instant> = None;
        loop {
            self.follow_linked_athlete().await;
            let plans_due = self.inner.plans_due.swap(false, Ordering::SeqCst)
                || plans_synced.is_none_or(|at| at.elapsed() >= PLAN_INTERVAL);
            if self.round(plans_due).await && plans_due {
                plans_synced = Some(Instant::now());
            }
            tokio::select! {
                () = self.inner.wake.notified() => tokio::time::sleep(SETTLE).await,
                () = tokio::time::sleep(UPLOAD_INTERVAL) => {}
            }
        }
    }

    /**
     * Signs the rider in: opens the authorize page with `open_browser` and waits for them to
     * come back (at most `SIGN_IN_TIMEOUT`, or until `cancel_connect`). Then keeps the token,
     * remembers the account and syncs. Another athlete than the plans are linked to (here or,
     * synced, on another device) is refused with `AnotherAthlete` unless `replace`: connecting
     * them unlinks the plans everywhere.
     */
    pub async fn connect(
        &self,
        replace: bool,
        open_browser: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<IntervalsStatus, IntervalsServiceError> {
        let client_id = self
            .inner
            .client_id
            .clone()
            .ok_or(IntervalsServiceError::NotConfigured)?;
        let (cancel, cancelled) = oneshot::channel();
        {
            let mut current = self.inner.cancel_sign_in.lock().await;
            if current.as_ref().is_some_and(|c| !c.is_closed()) {
                return Err(IntervalsServiceError::AlreadyConnecting);
            }
            *current = Some(cancel);
        }
        self.update(|status| status.connecting = true);
        let result = self.sign_in(&client_id, open_browser, cancelled).await;
        *self.inner.cancel_sign_in.lock().await = None;
        self.update(|status| status.connecting = false);
        let authorization = result?;
        if !replace {
            self.same_athlete(&authorization.athlete).await?;
        }
        self.connected(authorization).await
    }

    /**
     * Fails with `AnotherAthlete` if the plans are linked to events of another athlete than
     * `athlete`: connecting them would unlink every plan, on every device that syncs.
     */
    async fn same_athlete(&self, athlete: &Athlete) -> Result<(), IntervalsServiceError> {
        let Some(linked) = self.inner.links.account().await? else {
            return Ok(());
        };
        if linked.athlete_id == athlete.id || self.inner.links.linked_plans().await? == 0 {
            return Ok(());
        }
        Err(IntervalsServiceError::AnotherAthlete {
            linked: linked.athlete_name.unwrap_or(linked.athlete_id),
            signed_in: athlete.name.clone().unwrap_or_else(|| athlete.id.clone()),
        })
    }

    /** Stops waiting for the browser */
    pub async fn cancel_connect(&self) {
        if let Some(cancel) = self.inner.cancel_sign_in.lock().await.take() {
            let _ = cancel.send(());
        }
    }

    /**
     * Ends Fiets's access on intervals.icu (if it can be reached) and forgets the token. The
     * plans stay, with their links, should the same athlete connect again.
     */
    pub async fn disconnect(&self) -> Result<IntervalsStatus, IntervalsServiceError> {
        let api = self.inner.api.write().await.take();
        if let Some(api) = api {
            if let Err(e) = api.revoke().await {
                log::warn!(target: LOGGER_TARGET, "Could not end Fiets's access on intervals.icu: {e}");
            }
        }
        self.inner.vault.delete().await?;
        self.inner.links.disconnect().await?;
        self.update(|status| {
            status.account = None;
            status.needs_reconnect = false;
            status.error = None;
            status.not_runnable = 0;
        });
        Ok(self.status())
    }

    /** Uploads and syncs the plans soon */
    pub fn sync_soon(&self) {
        self.inner.plans_due.store(true, Ordering::SeqCst);
        self.inner.wake.notify_one();
    }

    /**
     * The app is in front again: a round now, which also catches up on a plan sync that failed
     * meanwhile (it stays due until one goes through)
     */
    pub fn resumed(&self) {
        self.inner.wake.notify_one();
    }

    /** Looks at the upload queue soon: a ride was saved, or rated */
    pub fn rides_changed(&self) {
        self.inner.wake.notify_one();
    }

    /** Uploads the ride soon: one recorded before Fiets was connected, or one that failed */
    pub async fn upload(&self, id: CompletedWorkoutId) -> Result<(), IntervalsServiceError> {
        self.inner.links.request_upload(id).await?;
        self.bump_revision();
        self.rides_changed();
        Ok(())
    }

    async fn restore(&self) -> Result<(), IntervalsServiceError> {
        let Some(account) = self.inner.links.account().await? else {
            return Ok(());
        };
        if !account.connected {
            return Ok(());
        }
        let account_status = IntervalsAccountStatus {
            athlete_id: account.athlete_id,
            athlete_name: account.athlete_name,
        };
        let Some(token) = self.inner.vault.load().await?.map(AccessToken::new) else {
            log::warn!(target: LOGGER_TARGET, "Connected, but the keychain has no token");
            self.update(|status| {
                status.account = Some(account_status);
                status.needs_reconnect = true;
                status.last_sync_at = account.last_sync_at;
            });
            return Ok(());
        };
        *self.inner.api.write().await = Some((self.inner.clients)(token)?);
        self.update(|status| {
            status.account = Some(account_status);
            status.last_sync_at = account.last_sync_at;
        });
        Ok(())
    }

    async fn sign_in(
        &self,
        client_id: &str,
        open_browser: impl FnOnce(&str) -> Result<(), String>,
        cancelled: oneshot::Receiver<()>,
    ) -> Result<Authorization, IntervalsServiceError> {
        let sign_in = SignIn::start(client_id).await?;
        open_browser(&sign_in.authorize_url()?).map_err(IntervalsServiceError::Browser)?;
        tokio::select! {
            result = tokio::time::timeout(SIGN_IN_TIMEOUT, sign_in.finish()) => {
                Ok(result.map_err(|_| IntervalsError::SignInAbandoned)??)
            }
            _ = cancelled => Err(IntervalsError::SignInAbandoned.into()),
        }
    }

    async fn connected(
        &self,
        authorization: Authorization,
    ) -> Result<IntervalsStatus, IntervalsServiceError> {
        let api = (self.inner.clients)(authorization.token.clone())?;
        self.inner.vault.save(authorization.token.secret()).await?;
        let account = self
            .inner
            .links
            .connect(
                &authorization.athlete.id,
                authorization.athlete.name.as_deref(),
            )
            .await?;
        *self.inner.api.write().await = Some(api);
        self.update(|status| {
            status.account = Some(IntervalsAccountStatus {
                athlete_id: account.athlete_id,
                athlete_name: account.athlete_name,
            });
            status.needs_reconnect = false;
            status.error = None;
            status.last_sync_at = account.last_sync_at;
        });
        self.sync_soon();
        Ok(self.status())
    }

    /**
     * Uploads what is due and, if `plans`, syncs the plans. Returns whether the plans were
     * synced.
     */
    async fn round(&self, plans: bool) -> bool {
        let _running = self.inner.running.lock().await;
        let Some(api) = self.inner.api.read().await.clone() else {
            return false;
        };
        if !self.still_connected().await {
            return false;
        }
        self.update(|status| status.syncing = true);
        let now = chrono::Utc::now().timestamp_millis();
        let mut changed = false;
        let mut error = None;
        let mut synced = false;
        let mut not_runnable = None;

        match upload_due(api.as_ref(), &self.inner.links, now).await {
            Ok(queued_or_uploaded) => changed |= queued_or_uploaded,
            Err(e) => error = Some(e),
        }
        if error.is_none() {
            if let Err(e) = send_efforts(api.as_ref(), &self.inner.links).await {
                error = Some(e);
            }
        }
        if plans {
            let days = LocalDays::new(Local);
            let today = Local::now().date_naive();
            match sync_plans(api.as_ref(), &self.inner.links, &days, today).await {
                Ok(report) => {
                    log::info!(target: LOGGER_TARGET, "Synced the plans: {report:?}");
                    changed |= report.changed_here > 0;
                    not_runnable = Some(report.not_runnable);
                    synced = true;
                    if let Err(e) = self.inner.links.set_last_sync(now).await {
                        log::warn!(target: LOGGER_TARGET, "Could not keep the sync time: {e}");
                    }
                }
                Err(e) => error = Some(e),
            }
        }

        let unauthorized = matches!(
            error,
            Some(SyncError::Intervals(IntervalsError::Unauthorized))
        );
        if unauthorized {
            *self.inner.api.write().await = None;
        }
        if let Some(e) = &error {
            log::warn!(target: LOGGER_TARGET, "Sync failed: {e}");
        }
        self.update(|status| {
            status.syncing = false;
            status.needs_reconnect |= unauthorized;
            status.error = error.as_ref().map(ToString::to_string);
            if synced {
                status.last_sync_at = Some(now);
            }
            if let Some(not_runnable) = not_runnable {
                status.not_runnable = not_runnable;
            }
            if changed {
                status.revision = status.revision.wrapping_add(1);
            }
        });
        synced
    }

    /**
     * Whether the account is still the one this device's token is for. Another device that
     * connected another athlete changed it here too (syncing): the token is the old athlete's,
     * so this device forgets it and asks the rider to connect again.
     */
    async fn still_connected(&self) -> bool {
        let account = match self.inner.links.account().await {
            Ok(account) => account,
            Err(e) => {
                log::warn!(target: LOGGER_TARGET, "Could not read the account: {e}");
                return true;
            }
        };
        let ours = self.status().account.map(|a| a.athlete_id);
        let same = account
            .as_ref()
            .is_some_and(|a| a.connected && Some(&a.athlete_id) == ours.as_ref());
        if same {
            return true;
        }
        log::warn!(target: LOGGER_TARGET, "Another device connected another intervals.icu athlete");
        *self.inner.api.write().await = None;
        if let Err(e) = self.inner.vault.delete().await {
            log::warn!(target: LOGGER_TARGET, "Could not forget the token: {e}");
        }
        let name = account.map(|a| a.athlete_name.unwrap_or(a.athlete_id));
        self.update(|status| {
            status.account = None;
            status.error = name.map(|name| {
                format!(
                    "Another of your devices connected intervals.icu as {name}. Connect here \
                     again to sync with that account."
                )
            });
        });
        false
    }

    /** Shows whose account the plans are linked to while this device isn't connected */
    async fn follow_linked_athlete(&self) {
        let linked = match self.inner.links.account().await {
            Ok(account) => account
                .filter(|a| !a.connected)
                .map(|a| a.athlete_name.unwrap_or(a.athlete_id)),
            Err(e) => {
                log::warn!(target: LOGGER_TARGET, "Could not read the account: {e}");
                return;
            }
        };
        if self.status().linked_athlete != linked {
            self.update(|status| status.linked_athlete = linked);
        }
    }

    fn bump_revision(&self) {
        self.update(|status| status.revision = status.revision.wrapping_add(1));
    }

    fn update(&self, change: impl FnOnce(&mut IntervalsStatus)) {
        self.inner.status.send_modify(change);
    }
}

/** `IntervalsClient` over HTTPS for each token */
fn real_clients() -> ClientFactory {
    Arc::new(|token| Ok(Arc::new(IntervalsClient::new(token)?) as Arc<dyn IntervalsApi>))
}

#[cfg(test)]
mod tests {
    use fiets_intervals::testing::FakeIntervals;
    use fiets_store::Store;

    use super::*;
    use crate::app::vault::MemoryVault;

    // Real SQLite in a temp dir, in real time.

    #[tokio::test]
    async fn without_a_client_id_connecting_is_refused() {
        let (_dir, service, _fake, _vault) = setup(None);

        let error = service.connect(false, |_| Ok(())).await.unwrap_err();

        assert!(matches!(error, IntervalsServiceError::NotConfigured));
        assert!(!service.status().configured);
    }

    #[tokio::test]
    async fn connecting_keeps_the_token_and_a_round_syncs() {
        let (_dir, service, fake, vault) = setup(Some("fiets"));
        fake.add_event(Local::now().date_naive(), "Ride", None);

        let status = service.connected(authorization()).await.unwrap();
        assert!(service.round(true).await);

        assert_eq!(status.account.unwrap().athlete_id, "i1");
        assert_eq!(vault.load().await.unwrap().as_deref(), Some("t0k3n"));
        assert!(fake.calls().contains(&"list".to_owned()));
        let after = service.status();
        assert_eq!(after.not_runnable, 1);
        assert!(after.last_sync_at.is_some());
        assert_eq!(after.error, None);
    }

    #[tokio::test]
    async fn a_revoked_token_needs_the_rider_to_connect_again() {
        let (_dir, service, fake, _vault) = setup(Some("fiets"));
        service.connected(authorization()).await.unwrap();

        fake.fail_next(IntervalsError::Unauthorized);
        service.round(true).await;

        assert!(service.status().needs_reconnect);
        assert!(!service.round(true).await, "nothing to sync with");
    }

    #[tokio::test]
    async fn disconnecting_revokes_and_forgets_the_token_and_the_next_run_stays_disconnected() {
        let (dir, service, fake, vault) = setup(Some("fiets"));
        service.connected(authorization()).await.unwrap();

        let status = service.disconnect().await.unwrap();

        assert_eq!(status.account, None);
        assert!(fake.calls().contains(&"revoke".to_owned()));
        assert_eq!(vault.load().await.unwrap(), None);
        let store = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
        let next = service_on(&store, &fake, vault.clone(), Some("fiets"));
        next.restore().await.unwrap();
        assert_eq!(next.status().account, None);
    }

    #[tokio::test]
    async fn the_next_run_picks_up_the_connection() {
        let (dir, service, fake, vault) = setup(Some("fiets"));
        service.connected(authorization()).await.unwrap();

        let store = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
        let next = service_on(&store, &fake, vault, Some("fiets"));
        next.restore().await.unwrap();

        assert_eq!(next.status().account.unwrap().athlete_id, "i1");
        assert!(next.round(true).await);
    }

    #[tokio::test]
    async fn another_athlete_than_the_plans_are_linked_to_is_asked_about_first() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
        let fake = Arc::new(FakeIntervals::default());
        let service = service_on(
            &store,
            &fake,
            Arc::new(MemoryVault::default()),
            Some("fiets"),
        );
        let kim = Athlete {
            id: "i2".into(),
            name: Some("Kim".into()),
        };
        assert!(
            service.same_athlete(&kim).await.is_ok(),
            "nothing linked yet"
        );

        service.connected(authorization()).await.unwrap();
        assert!(
            service.same_athlete(&kim).await.is_ok(),
            "no plan linked yet"
        );
        let workout = store
            .library
            .create(
                &fiets_workout::workout_parser::Workout {
                    name: "Steady".into(),
                    blocks: vec![fiets_workout::workout_parser::Block::SteadyState {
                        duration_ms: 60_000,
                        power: 0.7,
                        cadence: None,
                    }],
                    cues: vec![],
                },
                &fiets_store::workout_library::WorkoutLabels::default(),
            )
            .await
            .unwrap();
        let plan = store.plans.plan(workout.id, 0, None).await.unwrap();
        store
            .intervals
            .set_synced(
                plan.id,
                42,
                fiets_store::intervals::SyncedState {
                    planned_for: 0,
                    content: String::new(),
                    updated: None,
                },
            )
            .await
            .unwrap();

        let error = service.same_athlete(&kim).await.unwrap_err();
        assert!(
            matches!(&error, IntervalsServiceError::AnotherAthlete { linked, signed_in }
                if linked == "Lyn" && signed_in == "Kim"),
            "{error:?}"
        );
        assert!(service.same_athlete(&authorization().athlete).await.is_ok());
    }

    #[tokio::test]
    async fn another_athlete_connected_on_another_device_disconnects_this_one() {
        let (_dir, service, _fake, vault) = setup(Some("fiets"));
        service.connected(authorization()).await.unwrap();
        // What a merge of another device's change does
        service
            .inner
            .links
            .connect("i2", Some("Kim"))
            .await
            .unwrap();
        service.inner.links.disconnect().await.unwrap();

        assert!(!service.round(true).await);

        let status = service.status();
        assert_eq!(status.account, None);
        assert!(status.error.unwrap().contains("as Kim"));
        assert_eq!(vault.load().await.unwrap(), None, "the token was Lyn's");
    }

    fn authorization() -> Authorization {
        Authorization {
            token: AccessToken::new("t0k3n"),
            athlete: Athlete {
                id: "i1".into(),
                name: Some("Lyn".into()),
            },
            scope: None,
        }
    }

    fn setup(
        client_id: Option<&str>,
    ) -> (
        tempfile::TempDir,
        IntervalsService,
        Arc<FakeIntervals>,
        Arc<MemoryVault>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
        let fake = Arc::new(FakeIntervals::default());
        let vault = Arc::new(MemoryVault::default());
        let service = service_on(&store, &fake, vault.clone(), client_id);
        (dir, service, fake, vault)
    }

    fn service_on(
        store: &Store,
        fake: &Arc<FakeIntervals>,
        vault: Arc<MemoryVault>,
        client_id: Option<&str>,
    ) -> IntervalsService {
        let fake = fake.clone();
        IntervalsService::new(
            store.intervals.clone(),
            vault,
            client_id,
            Arc::new(move |_| Ok(fake.clone() as Arc<dyn IntervalsApi>)),
        )
    }
}
