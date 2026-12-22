use std::collections::HashSet;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use btleplug::api::{Characteristic, ValueNotification};
use futures::StreamExt;
use tokio::sync::{watch, Mutex};
use tokio::time;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::connectivity::{
    ConnectionError, SubscriptionError, CONNECT_TIMEOUT, GATT_TIMEOUT, IS_CONNECTED_TIMEOUT,
};

use super::gatt::{GattPeripheral, NotificationStream};
use super::link_supervisor::Link;

/**
 * What a service does with its link: which characteristics every new link needs, where the
 * notifications go, and what to forget when the link is lost. `FitnessMachineService` and
 * `HeartRateService` each have one.
 */
pub(crate) trait SessionHandler: Send + Sync + fmt::Debug + 'static {
    /**
     * Subscribed to on every new link, before its session starts. A link whose subscribe fails
     * gets no session, so `ensure_session` (or the supervisor's next check) tries again.
     */
    fn subscriptions(&self) -> &[Characteristic] {
        &[]
    }

    /**
     * A notification or indication the session `session` received.
     */
    fn on_notification(&self, session: u64, notification: ValueNotification);

    /**
     * The session and the subscriptions are gone: the link state was reset, or the session's
     * stream ended. Called while the link state is held, so it must not call into the link.
     */
    fn on_link_lost(&self) {}
}

/**
 * The connection to a peripheral and its notification session, shared by the GATT services:
 * connects and disconnects with timeouts, starts one session per link that reads the
 * notification stream and hands every notification to the `SessionHandler`, remembers the
 * link's subscriptions, and publishes whether the link is up. Reconnecting is the link
 * supervisor's job: the link is a `Link`. Clones share everything.
 */
#[derive(Debug)]
pub(crate) struct GattLink<P: GattPeripheral, H: SessionHandler> {
    // A cheap handle whose methods take &self, so it needs no lock.
    peripheral: P,
    handler: Arc<H>,
    // The service's, so the log says which link it is.
    logger_target: &'static str,
    // Lock order: `connecting`, then `state`, then what the handler locks in `on_link_lost`.
    // `state` is never held across an await.
    // Serializes connect, disconnect and adopting a link, and is held across their BLE calls.
    connecting: Arc<Mutex<()>>,
    state: Arc<StdMutex<LinkState>>,
    // Counts adopted links, so streams know when to subscribe again.
    link: Arc<watch::Sender<u64>>,
    // `is_link_up`, published while `state` is held, so it changes in the same order.
    link_up: Arc<watch::Sender<bool>>,
    // Set by `close`. Then nothing connects through this link or its clones again.
    closed: Arc<AtomicBool>,
}

/**
 * What doesn't survive the link. Reset on every connect, disconnect and adopted link.
 */
#[derive(Debug, Default)]
struct LinkState {
    // Bumped on every reset, so a subscribe that finishes after one doesn't record a
    // subscription for the new link.
    generation: u64,
    subscriptions: HashSet<Uuid>,
    // The link's notification session. None until the link is adopted, and again after its
    // stream ended.
    session: Option<Session>,
    next_session_id: u64,
}

/**
 * The one task per link that reads the peripheral's notification stream.
 */
#[derive(Debug)]
struct Session {
    id: u64,
    // Ends the session task.
    token: CancellationToken,
}

impl<P: GattPeripheral, H: SessionHandler> GattLink<P, H> {
    pub(crate) fn new(peripheral: P, handler: H, logger_target: &'static str) -> GattLink<P, H> {
        GattLink {
            peripheral,
            handler: Arc::new(handler),
            logger_target,
            connecting: Arc::new(Mutex::new(())),
            state: Arc::new(StdMutex::new(LinkState::default())),
            link: Arc::new(watch::channel(0).0),
            link_up: Arc::new(watch::channel(false).0),
            closed: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(crate) fn peripheral(&self) -> &P {
        &self.peripheral
    }

    pub(crate) fn handler(&self) -> &H {
        &self.handler
    }

    /**
     * Connects unless connected, and adopts the link unless it has a session. A link without
     * a session still counts as connected: `ensure_session`, or the supervisor's next check,
     * tries again. Gives up after `CONNECT_TIMEOUT` and then disconnects, since dropping the
     * connect doesn't cancel the OS connect on every platform, unless the link is up by then:
     * BlueZ's connect also discovers the services, which takes far longer at a slow connection
     * interval (37 s for a heart rate strap at 2 s). The link is kept then, and the next
     * connect adopts it.
     */
    pub(crate) async fn connect(&self) -> Result<(), ConnectionError> {
        let _connecting = self.connecting.lock().await;
        // Checked under the lock, so a connect that waited for it sees a `close` in between.
        if self.is_closed() {
            return Err(ConnectionError::Closed);
        }
        // If the state can't be read, try connecting anyway.
        if self.is_connected().await {
            log::info!(target: self.logger_target, "Device already connected.");
        } else {
            // Nothing set on the old link survives it.
            self.reset_link_state();
            self.connect_peripheral().await?;
        }
        // Connected another way (by discovery, or by the OS), the link may be new to it.
        if !self.is_link_up() {
            if let Err(e) = self.adopt_link().await {
                log::warn!(target: self.logger_target, "Connected, but could not start the session yet: {e}");
            }
        }
        Ok(())
    }

    /**
     * Adopts the link unless it already has a session: after the session's stream ended, a
     * subscribe failed, or the link came up without `connect` (restored by the OS).
     */
    pub(crate) async fn ensure_session(&self) -> Result<(), SubscriptionError> {
        let _connecting = self.connecting.lock().await;
        if self.is_closed() {
            return Err(ConnectionError::Closed.into());
        }
        if self.is_link_up() {
            return Ok(());
        }
        self.adopt_link().await
    }

    /**
     * Subscribes to `characteristic` unless already subscribed on this link.
     */
    pub(crate) async fn subscribe(
        &self,
        characteristic: &Characteristic,
    ) -> Result<(), SubscriptionError> {
        let generation = {
            let state = self.state();
            if state.subscriptions.contains(&characteristic.uuid) {
                return Ok(());
            }
            state.generation
        };

        self.subscribe_peripheral(characteristic).await?;
        let mut state = self.state();
        if state.generation == generation {
            state.subscriptions.insert(characteristic.uuid);
        }
        Ok(())
    }

    pub(crate) fn is_subscribed(&self, uuid: Uuid) -> bool {
        self.state().subscriptions.contains(&uuid)
    }

    /**
     * Runs `with` on the current session's id while the link state is held, so the session
     * can't end in between: whatever `with` sets up for it, `on_link_lost` takes down. None
     * without a session.
     */
    pub(crate) fn with_session<R>(&self, with: impl FnOnce(u64) -> R) -> Option<R> {
        let state = self.state();
        state.session.as_ref().map(|session| with(session.id))
    }

    /**
     * Whether the link is up as far as the service knows: it has a notification session.
     * Doesn't ask the peripheral, so it's cheap, but it notices a lost link only when the
     * session's stream ends or the link supervisor checks. Use `is_connected` to be sure.
     */
    pub(crate) fn is_link_up(&self) -> bool {
        self.state().session.is_some()
    }

    /**
     * `is_link_up`, and its changes: when a session starts or ends.
     */
    pub(crate) fn link_up_changes(&self) -> watch::Receiver<bool> {
        self.link_up.subscribe()
    }

    /**
     * Changes on every new link: a connect, or a link adopted without one (restored by the OS,
     * or a new session after the old stream ended).
     */
    pub(crate) fn link_changes(&self) -> watch::Receiver<u64> {
        self.link.subscribe()
    }

    /**
     * False if the state can't be read within `IS_CONNECTED_TIMEOUT`.
     */
    pub(crate) async fn is_connected(&self) -> bool {
        matches!(
            time::timeout(IS_CONNECTED_TIMEOUT, self.peripheral.is_connected()).await,
            Ok(Ok(true))
        )
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /**
     * Ends the session without disconnecting, and refuses every later connect, also through
     * clones. Disconnecting still works.
     */
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.reset_link_state();
    }

    pub(crate) async fn disconnect(&self) -> Result<(), ConnectionError> {
        let _connecting = self.connecting.lock().await;

        // If the state can't be read, try disconnecting anyway.
        if let Ok(Ok(false)) =
            time::timeout(IS_CONNECTED_TIMEOUT, self.peripheral.is_connected()).await
        {
            log::info!(target: self.logger_target, "Device not connected.");
            return Ok(());
        }

        let result = time::timeout(GATT_TIMEOUT, self.peripheral.disconnect()).await;
        self.reset_link_state();

        match result {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => {
                log::error!(target: self.logger_target, "Could not disconnect from peripheral. Error: {e}");
                Err(ConnectionError::Unknown(e.to_string()))
            }
            Err(_) => {
                log::error!(target: self.logger_target, "Disconnecting from peripheral timed out");
                Err(ConnectionError::Timeout)
            }
        }
    }

    /**
     * Connects the peripheral. The caller holds `connecting`.
     */
    async fn connect_peripheral(&self) -> Result<(), ConnectionError> {
        match time::timeout(CONNECT_TIMEOUT, self.peripheral.connect()).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => {
                log::error!(target: self.logger_target, "Could not connect to peripheral {}. Error: {e}", self.peripheral.id());
                Err(ConnectionError::Unknown(e.to_string()))
            }
            Err(_) => {
                if self.is_connected().await {
                    log::warn!(target: self.logger_target, "Connecting to peripheral {} timed out with the link up: keeping it while its services are discovered", self.peripheral.id());
                    return Err(ConnectionError::Timeout);
                }
                log::error!(target: self.logger_target, "Connecting to peripheral {} timed out", self.peripheral.id());
                match time::timeout(GATT_TIMEOUT, self.peripheral.disconnect()).await {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => {
                        log::warn!(target: self.logger_target, "Could not cancel the connect: {e}")
                    }
                    Err(_) => {
                        log::warn!(target: self.logger_target, "Cancelling the connect timed out")
                    }
                }
                Err(ConnectionError::Timeout)
            }
        }
    }

    async fn subscribe_peripheral(
        &self,
        characteristic: &Characteristic,
    ) -> Result<(), SubscriptionError> {
        let uuid = characteristic.uuid;
        match time::timeout(GATT_TIMEOUT, self.peripheral.subscribe(characteristic)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => {
                log::error!(target: self.logger_target, "Could not subscribe to {uuid}. Error: {e}");
                Err(SubscriptionError::Unknown(e.to_string()))
            }
            Err(_) => {
                log::error!(target: self.logger_target, "Subscribing to {uuid} timed out");
                Err(SubscriptionError::Timeout)
            }
        }
    }

    /**
     * Treats the link as new: takes the notification stream, subscribes to the handler's
     * `subscriptions` (they don't survive the link), resets the link state, starts the session
     * and bumps `link`. The stream is taken first, so no notification is missed. The caller
     * holds `connecting`.
     */
    async fn adopt_link(&self) -> Result<(), SubscriptionError> {
        let notifications = match time::timeout(GATT_TIMEOUT, self.peripheral.notifications()).await
        {
            Ok(Ok(notifications)) => notifications,
            Ok(Err(e)) => return Err(ConnectionError::Unknown(e.to_string()).into()),
            Err(_) => return Err(ConnectionError::Timeout.into()),
        };
        for characteristic in self.handler.subscriptions() {
            self.subscribe_peripheral(characteristic).await?;
        }

        let token = CancellationToken::new();
        let id = {
            let mut state = self.state();
            self.reset(&mut state);
            state
                .subscriptions
                .extend(self.handler.subscriptions().iter().map(|c| c.uuid));
            let id = state.next_session_id;
            state.next_session_id = id.wrapping_add(1);
            state.session = Some(Session {
                id,
                token: token.clone(),
            });
            self.publish_link_up(&state);
            id
        };
        tokio::spawn(self.clone().run_session(id, token, notifications));

        self.link
            .send_modify(|count| *count = count.wrapping_add(1));
        log::debug!(target: self.logger_target, "Notification session {id} started");
        Ok(())
    }

    /**
     * The session task: hands every notification to the handler until the stream ends or the
     * session is reset.
     */
    async fn run_session(
        self,
        id: u64,
        token: CancellationToken,
        mut notifications: NotificationStream,
    ) {
        loop {
            let notification = tokio::select! {
                _ = token.cancelled() => break,
                notification = notifications.next() => notification,
            };
            let Some(notification) = notification else {
                log::info!(target: self.logger_target, "Notification stream ended");
                self.on_session_end(id);
                break;
            };
            self.handler.on_notification(id, notification);
        }
        log::debug!(target: self.logger_target, "Notification session {id} ended");
    }

    /**
     * The session's stream ended. Unless a newer session replaced it, forgets the session and
     * the subscriptions, so the next `ensure_session` adopts the link again.
     */
    pub(crate) fn on_session_end(&self, id: u64) {
        let mut state = self.state();
        if state.session.as_ref().map(|session| session.id) != Some(id) {
            return;
        }
        state.session = None;
        state.subscriptions.clear();
        self.handler.on_link_lost();
        self.publish_link_up(&state);
    }

    /**
     * The supervisor found the link down. Resets the link state unless it's up again by now,
     * so a link that comes back without `connect` isn't mistaken for the old one.
     */
    async fn on_link_down(&self) {
        let _connecting = self.connecting.lock().await;
        if !self.is_connected().await {
            self.reset_link_state();
        }
    }

    /**
     * The OS reported the link lost. Resets the link state even if the link is up again by
     * now: the session and the subscriptions were the old link's, so the next check adopts the
     * new one (a new session, subscribed again).
     */
    async fn on_reported_loss(&self) {
        let _connecting = self.connecting.lock().await;
        self.reset_link_state();
    }

    fn reset_link_state(&self) {
        let mut state = self.state();
        self.reset(&mut state);
        self.publish_link_up(&state);
    }

    /**
     * Publishes whether `state` has a session. The caller holds `state`.
     */
    fn publish_link_up(&self, state: &LinkState) {
        let up = state.session.is_some();
        self.link_up.send_if_modified(|current| {
            let changed = *current != up;
            *current = up;
            changed
        });
    }

    /**
     * Ends the session and forgets the subscriptions, and tells the handler.
     */
    fn reset(&self, state: &mut LinkState) {
        state.generation = state.generation.wrapping_add(1);
        state.subscriptions.clear();
        if let Some(session) = state.session.take() {
            session.token.cancel();
        }
        self.handler.on_link_lost();
    }

    fn state(&self) -> MutexGuard<'_, LinkState> {
        // The state stays consistent if a holder panicked: every update is a single step.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    pub(crate) fn session_id(&self) -> Option<u64> {
        self.state().session.as_ref().map(|session| session.id)
    }

    #[cfg(test)]
    pub(crate) fn has_subscriptions(&self) -> bool {
        !self.state().subscriptions.is_empty()
    }
}

// By hand: derive would require `H: Clone`, but clones share the handler.
impl<P: GattPeripheral, H: SessionHandler> Clone for GattLink<P, H> {
    fn clone(&self) -> Self {
        GattLink {
            peripheral: self.peripheral.clone(),
            handler: self.handler.clone(),
            logger_target: self.logger_target,
            connecting: self.connecting.clone(),
            state: self.state.clone(),
            link: self.link.clone(),
            link_up: self.link_up.clone(),
            closed: self.closed.clone(),
        }
    }
}

#[async_trait]
impl<P: GattPeripheral, H: SessionHandler> Link for GattLink<P, H> {
    async fn is_connected(&self) -> bool {
        GattLink::is_connected(self).await
    }

    async fn connect(&self) -> Result<(), ConnectionError> {
        GattLink::connect(self).await
    }

    /**
     * Starts a session on a link that has none: one that came up without `connect` (restored
     * by the OS), whose stream ended, or whose subscribe failed.
     */
    async fn on_connected(&self) {
        if let Err(e) = self.ensure_session().await {
            log::warn!(target: self.logger_target, "Could not start the session: {e}");
        }
    }

    async fn on_disconnected(&self) {
        self.on_link_down().await;
    }

    async fn on_link_lost(&self) {
        self.on_reported_loss().await;
    }
}
