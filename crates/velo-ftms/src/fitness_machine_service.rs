use async_trait::async_trait;
use btleplug::api::{CharPropFlags, Characteristic, Peripheral as _, Service, WriteType};
use btleplug::platform::Peripheral;
use futures::StreamExt;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::mpsc::{self, error::TrySendError, Sender};
use tokio::sync::{broadcast, watch, Mutex};
use tokio::task::JoinHandle;
use tokio::time;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::connectivity::{ConnectionError, ReadError, SubscriptionError, CONNECT_TIMEOUT};
use crate::control_point::ControlPointError;
use crate::utils::get_peripheral_name;

use super::control_point::ControlPointCommand;
use super::control_point_client::{ControlPointClient, ControlPointTransport};
use super::feature::{
    parse_features, parse_supported_power_range, FitnessMachineFeatures, SupportedPowerRange,
};
// Bounds name the trait by path: importing it would make btleplug's methods on `Peripheral`
// ambiguous in the discovery functions above the service.
use super::gatt::{self, NotificationStream};
use super::indoor_bike_data::{parse_indoor_bike_data, IndoorBikeData, IndoorBikeDataAssembler};
use super::link_supervisor::Link;
use super::machine_status::FitnessMachineStatus;
use super::uuids::{
    FITNESS_MACHINE_SERVICE_UUID, FMC_CONTROL_POINT_UUID, FMC_FEATURES_UUID,
    FMC_INDOOR_BIKE_DATA_UUID, FMC_STATUS_UUID, FMC_SUPPORTED_POWER_RANGE_UUID,
};

/**
 * Characteristics Velo subscribes to: Indoor Bike Data and Fitness Machine Status notify,
 * the control point indicates.
 */
const SUBSCRIBABLE_CHARACTERISTICS: [Uuid; 3] = [
    FMC_INDOOR_BIKE_DATA_UUID,
    FMC_STATUS_UUID,
    FMC_CONTROL_POINT_UUID,
];

/**
 * How long the Indoor Bike Data task waits before subscribing again when its stream ended or a
 * subscribe failed without a reconnect in between.
 */
const RESUBSCRIBE_DELAY: Duration = Duration::from_secs(2);

/**
 * Indoor Bike Data a session buffers for the Indoor Bike Data task (about 1 record a second).
 */
const INDOOR_BIKE_DATA_BUFFER: usize = 32;

const DISCOVER_TIMEOUT: Duration = Duration::from_secs(10);
/** Bounds subscribe, read, write, disconnect and getting the notification stream. */
const GATT_TIMEOUT: Duration = Duration::from_secs(5);
/** `is_connected` counts as false after this. */
const IS_CONNECTED_TIMEOUT: Duration = Duration::from_secs(2);

/**
 * Discovers the peripheral's services and returns its FMS. Ok(None) if it has none that Velo can
 * control, an error if discovering the services failed or took longer than `DISCOVER_TIMEOUT`.
 */
pub async fn find_fms_in_peripheral(
    peripheral: &Peripheral,
) -> Result<Option<FitnessMachineService>, ConnectionError> {
    let discovered = time::timeout(DISCOVER_TIMEOUT, peripheral.discover_services()).await;
    let error = match discovered {
        Ok(Ok(())) => None,
        Ok(Err(e)) => Some(ConnectionError::ServiceDiscoveryFailed(e.to_string())),
        Err(_) => Some(ConnectionError::Timeout),
    };
    if let Some(error) = error {
        let device_name = get_peripheral_name(peripheral)
            .await
            .unwrap_or_else(|| String::from("unknown"));
        log::warn!(target: &FMS_LOGGER_TARGET, "Could not discover services for peripheral '{device_name}': {error}");
        return Err(error);
    }

    let Some(service) = peripheral
        .services()
        .into_iter()
        .find(|s| s.uuid == FITNESS_MACHINE_SERVICE_UUID)
    else {
        return Ok(None);
    };

    log::debug!(target: &FMS_LOGGER_TARGET, "Found FMS service");
    Ok(FitnessMachineService::new(peripheral.to_owned(), service))
}

static FMS_LOGGER_TARGET: &str = "FMS";

/**
 * The FTMS of a peripheral: btleplug's `Peripheral` in the app, `FakePeripheral` in tests.
 * Clones share the link state, the control point client and the connect lock.
 */
#[derive(Debug, Clone)]
pub struct FitnessMachineService<P: gatt::GattPeripheral = Peripheral> {
    // A cheap handle whose methods take &self, so it needs no lock.
    peripheral: P,
    characteristics: Arc<Characteristics>,
    control_point: Arc<ControlPointClient<BleControlPoint<P>>>,
    // Lock order: `connecting`, then `link_state`. `link_state` is never held across an await.
    // Serializes connect and disconnect, and is held across their BLE calls.
    connecting: Arc<Mutex<()>>,
    link_state: Arc<StdMutex<LinkState>>,
    // Counts successful connects, so streams know when to subscribe again.
    link: Arc<watch::Sender<u64>>,
    // `is_link_up`, published while `link_state` is held, so it changes in the same order.
    link_up: Arc<watch::Sender<bool>>,
    // Set by `close`. Then nothing connects through this service or its clones again.
    closed: Arc<AtomicBool>,
}

/**
 * The service's characteristics, found once in `new`. Only the control point is required.
 */
#[derive(Debug)]
struct Characteristics {
    control_point: Characteristic,
    indoor_bike_data: Option<Characteristic>,
    status: Option<Characteristic>,
    features: Option<Characteristic>,
    power_range: Option<Characteristic>,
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
 * The one task per link that reads the peripheral's notification stream and routes it by
 * characteristic: control point indications and status to the control point client, Indoor
 * Bike Data to `indoor_bike_data`.
 */
#[derive(Debug)]
struct Session {
    id: u64,
    // Ends the session task.
    token: CancellationToken,
    // The Indoor Bike Data task's channel, once it asked for one. Dropped with the session,
    // which ends that task's receiver.
    indoor_bike_data: Option<mpsc::Sender<Vec<u8>>>,
}

impl<P: gatt::GattPeripheral> FitnessMachineService<P> {
    /**
     * Returns None if the service has no control point, since Velo can't control such a device.
     */
    pub fn new(peripheral: P, service: Service) -> Option<FitnessMachineService<P>> {
        let find = |uuid| {
            service
                .characteristics
                .iter()
                .find(|c| c.uuid == uuid)
                .cloned()
        };
        let Some(control_point) = find(FMC_CONTROL_POINT_UUID) else {
            log::info!(target: &FMS_LOGGER_TARGET, "FMS has no control point characteristic");
            return None;
        };
        let characteristics = Characteristics {
            control_point: control_point.clone(),
            indoor_bike_data: find(FMC_INDOOR_BIKE_DATA_UUID),
            status: find(FMC_STATUS_UUID),
            features: find(FMC_FEATURES_UUID),
            power_range: find(FMC_SUPPORTED_POWER_RANGE_UUID),
        };

        let transport = BleControlPoint {
            peripheral: peripheral.clone(),
            characteristic: control_point,
        };

        Some(FitnessMachineService {
            peripheral,
            characteristics: Arc::new(characteristics),
            control_point: Arc::new(ControlPointClient::new(transport)),
            connecting: Arc::new(Mutex::new(())),
            link_state: Arc::new(StdMutex::new(LinkState::default())),
            link: Arc::new(watch::channel(0).0),
            link_up: Arc::new(watch::channel(false).0),
            closed: Arc::new(AtomicBool::new(false)),
        })
    }

    /**
     * Connects unless connected. Gives up after `CONNECT_TIMEOUT` and then disconnects, since
     * dropping the connect doesn't cancel the OS connect on every platform.
     */
    pub async fn connect(&self) -> Result<(), ConnectionError> {
        let _connecting = self.connecting.lock().await;
        // Checked under the lock, so a connect that waited for it sees a `close` in between.
        if self.is_closed() {
            return Err(ConnectionError::Closed);
        }
        // If the state can't be read, try connecting anyway.
        if self.is_connected().await {
            log::info!(target: &FMS_LOGGER_TARGET, "Device already connected.");
            // Connected another way (by discovery, or by the OS), so the link may be new to it.
            if !self.is_link_up() {
                self.adopt_link().await?;
            }
            return Ok(());
        }

        // Control and subscriptions don't survive the link.
        self.reset_link_state();

        match time::timeout(CONNECT_TIMEOUT, self.peripheral.connect()).await {
            Ok(Ok(())) => {
                // Without a session the link still works. The next command, the Indoor Bike
                // Data task or the supervisor try again.
                if let Err(e) = self.adopt_link().await {
                    log::warn!(target: &FMS_LOGGER_TARGET, "Connected, but could not read notifications yet: {e}");
                }
                Ok(())
            }
            Ok(Err(e)) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not connect to peripheral {}. Error: {e}", self.peripheral.id());
                Err(ConnectionError::Unknown(e.to_string()))
            }
            Err(_) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Connecting to peripheral {} timed out", self.peripheral.id());
                match time::timeout(GATT_TIMEOUT, self.peripheral.disconnect()).await {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => {
                        log::warn!(target: &FMS_LOGGER_TARGET, "Could not cancel the connect: {e}")
                    }
                    Err(_) => {
                        log::warn!(target: &FMS_LOGGER_TARGET, "Cancelling the connect timed out")
                    }
                }
                Err(ConnectionError::Timeout)
            }
        }
    }

    pub fn peripheral_id(&self) -> P::Id {
        self.peripheral.id()
    }

    /**
     * Ends the notification session without disconnecting, and refuses every later connect and
     * command, also through clones. For a trainer that is shut down. Disconnecting still works.
     */
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.reset_link_state();
    }

    pub async fn get_connected_device(&self) -> Option<P> {
        if !self.is_connected().await {
            return None;
        }
        Some(self.peripheral.clone())
    }

    /**
     * Whether the link is up as far as the service knows: it has a notification session.
     * Doesn't ask the peripheral, so it's cheap, but it notices a lost link only when the
     * session's stream ends or the link supervisor checks. Use `is_connected` to be sure.
     */
    pub fn is_link_up(&self) -> bool {
        self.link_state().session.is_some()
    }

    /**
     * `is_link_up`, and its changes: when a session starts or ends.
     */
    pub fn link_up_changes(&self) -> watch::Receiver<bool> {
        self.link_up.subscribe()
    }

    /**
     * False if the state can't be read within `IS_CONNECTED_TIMEOUT`.
     */
    pub async fn is_connected(&self) -> bool {
        matches!(
            time::timeout(IS_CONNECTED_TIMEOUT, self.peripheral.is_connected()).await,
            Ok(Ok(true))
        )
    }

    pub async fn disconnect(&self) -> Result<(), ConnectionError> {
        let _connecting = self.connecting.lock().await;

        // If the state can't be read, try disconnecting anyway.
        if let Ok(Ok(false)) =
            time::timeout(IS_CONNECTED_TIMEOUT, self.peripheral.is_connected()).await
        {
            log::info!(target: &FMS_LOGGER_TARGET, "Device not connected.");
            return Ok(());
        }

        let result = time::timeout(GATT_TIMEOUT, self.peripheral.disconnect()).await;
        self.reset_link_state();

        match result {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not disconnect from peripheral. Error: {e}");
                Err(ConnectionError::Unknown(e.to_string()))
            }
            Err(_) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Disconnecting from peripheral timed out");
                Err(ConnectionError::Timeout)
            }
        }
    }

    /**
     * Enables notifications or indications, whichever the characteristic supports, unless
     * already subscribed on this link.
     */
    pub async fn subscribe(&self, uuid: Uuid) -> Result<(), SubscriptionError> {
        if !SUBSCRIBABLE_CHARACTERISTICS.contains(&uuid) {
            log::info!(
                target: &FMS_LOGGER_TARGET,
                "Subscribing to unsupported characteristic {} not allowed.", uuid
            );

            return Err(SubscriptionError::UnsupportedCharacteristic);
        }

        let Some(characteristic) = self.characteristics.get(uuid) else {
            log::info!(target: &FMS_LOGGER_TARGET, "Characteristic {} not found", uuid);
            return Err(SubscriptionError::CharacteristicNotFound);
        };

        if !characteristic
            .properties
            .intersects(CharPropFlags::NOTIFY | CharPropFlags::INDICATE)
        {
            log::info!(
                target: &FMS_LOGGER_TARGET, "Characteristic {} supports neither notify nor indicate", uuid
            );
            return Err(SubscriptionError::NotifyPropMissing);
        }

        let generation = {
            let state = self.link_state();
            if state.subscriptions.contains(&uuid) {
                return Ok(());
            }
            state.generation
        };

        match time::timeout(GATT_TIMEOUT, self.peripheral.subscribe(characteristic)).await {
            Ok(Ok(())) => {
                let mut state = self.link_state();
                if state.generation == generation {
                    state.subscriptions.insert(uuid);
                }
                Ok(())
            }
            Ok(Err(e)) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not subscribe to {uuid}. Error: {e}");
                Err(SubscriptionError::Unknown(e.to_string()))
            }
            Err(_) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Subscribing to {uuid} timed out");
                Err(SubscriptionError::Timeout)
            }
        }
    }

    /**
     * Reads the Fitness Machine Feature characteristic (§4.3).
     */
    pub async fn read_features(&self) -> Result<FitnessMachineFeatures, ReadError> {
        let data = self.read(FMC_FEATURES_UUID).await?;
        parse_features(&data).ok_or(ReadError::Malformed(data))
    }

    /**
     * Reads the Supported Power Range characteristic (§4.14). Only present if the trainer
     * supports power targets.
     */
    pub async fn read_supported_power_range(&self) -> Result<SupportedPowerRange, ReadError> {
        let data = self.read(FMC_SUPPORTED_POWER_RANGE_UUID).await?;
        parse_supported_power_range(&data).ok_or(ReadError::Malformed(data))
    }

    /**
     * Changes on every new link: a connect, or a link adopted without one (restored by the OS,
     * or a new notification session after the old stream ended). Control and subscriptions
     * don't survive the link, so whatever was set on the trainer has to be set again.
     */
    pub fn link_changes(&self) -> watch::Receiver<u64> {
        self.link.subscribe()
    }

    /**
     * Changes whenever a Fitness Machine Status revokes control (see `ControlPointClient`).
     */
    pub fn control_revocations(&self) -> watch::Receiver<u64> {
        self.control_point.revocations()
    }

    /**
     * Every Fitness Machine Status the trainer notifies (see `ControlPointClient`).
     */
    pub fn statuses(&self) -> broadcast::Receiver<FitnessMachineStatus> {
        self.control_point.statuses()
    }

    /**
     * Whether Velo has control over the trainer. It is lost on disconnect, after Reset and when
     * a status revokes it.
     */
    pub fn has_control(&self) -> bool {
        self.control_point.has_control()
    }

    /**
     * Requests control over the trainer and waits until it is granted.
     */
    pub async fn request_control(&self) -> Result<(), ControlPointError> {
        self.ensure_control_point_ready().await?;
        self.control_point.request_control().await
    }

    /**
     * Runs a control point procedure (requesting control first if needed) and waits for the
     * trainer's response. Returns the response parameter.
     */
    pub async fn send_command(
        &self,
        command: &ControlPointCommand,
    ) -> Result<Vec<u8>, ControlPointError> {
        self.ensure_control_point_ready().await?;
        self.control_point.send(command).await
    }

    /**
     * Subscribes to Indoor Bike Data and sends every complete record, mapped, to `sender`
     * until `token` is cancelled. Subscribes again on every new link, since subscriptions and
     * the session don't survive it. Reconnecting is the link supervisor's job
     * (`link_supervisor.rs`, started by `Trainer::setup`) or a control point command's.
     * Returns the task, which ends soon after `token` is cancelled.
     */
    // TODO use trait instead of generic fn?
    pub async fn get_indoor_bike_data<
        T: std::marker::Send + 'static,
        F: Fn(IndoorBikeData) -> T + Send + Sync + 'static,
    >(
        &self,
        mapper: F,
        sender: &Sender<T>,
        token: CancellationToken,
    ) -> Result<JoinHandle<()>, SubscriptionError> {
        // Taken before the first subscription, so the task sees every later link.
        let mut link = self.link.subscribe();
        let first = self.indoor_bike_data_channel().await?;

        let fms = self.clone();
        let tx = sender.clone();
        let task = tokio::spawn(async move {
            let mut current = Some(first);
            loop {
                if let Some(records) = current.as_mut() {
                    tokio::select! {
                        _ = token.cancelled() => break,
                        _ = forward_indoor_bike_data(records, &mapper, &tx) => {
                            log::info!(target: &FMS_LOGGER_TARGET, "Indoor bike data session ended");
                        }
                    }
                    current = None;
                }

                // Waits for a new link, or retries after a delay if the link stayed up.
                tokio::select! {
                    _ = token.cancelled() => break,
                    changed = link.changed() => if changed.is_err() { break },
                    _ = time::sleep(RESUBSCRIBE_DELAY) => {}
                }
                if !fms.is_connected().await {
                    continue;
                }

                log::info!(target: &FMS_LOGGER_TARGET, "Subscribing to indoor bike data again");
                let result = tokio::select! {
                    _ = token.cancelled() => break,
                    result = fms.indoor_bike_data_channel() => result,
                };
                match result {
                    Ok(records) => current = Some(records),
                    Err(e) => {
                        log::warn!(target: &FMS_LOGGER_TARGET, "Could not subscribe to indoor bike data again: {e}");
                    }
                }
            }
            log::debug!(target: &FMS_LOGGER_TARGET, "Stopped the indoor bike data stream");
        });

        Ok(task)
    }

    /**
     * Asks the session for the Indoor Bike Data it receives (replacing an earlier channel),
     * then subscribes unless already subscribed on this link. The channel ends with the
     * session.
     */
    async fn indoor_bike_data_channel(&self) -> Result<mpsc::Receiver<Vec<u8>>, SubscriptionError> {
        self.ensure_session().await?;
        let records = {
            let mut state = self.link_state();
            let Some(session) = state.session.as_mut() else {
                // Ended in between. The caller tries again after the next link change.
                return Err(ConnectionError::Unknown(String::from("the link was lost")).into());
            };
            let (sender, records) = mpsc::channel(INDOOR_BIKE_DATA_BUFFER);
            session.indoor_bike_data = Some(sender);
            records
        };

        // Asked for first, so no notification is missed.
        self.subscribe(FMC_INDOOR_BIKE_DATA_UUID)
            .await
            .inspect_err(|e| {
                log::error!(target: &FMS_LOGGER_TARGET, "Failed to subscribe to IBD characteristic. Error: {e}");
            })?;

        Ok(records)
    }

    async fn read(&self, uuid: Uuid) -> Result<Vec<u8>, ReadError> {
        let characteristic = self
            .characteristics
            .get(uuid)
            .ok_or(ReadError::CharacteristicNotFound)?;

        match time::timeout(GATT_TIMEOUT, self.peripheral.read(characteristic)).await {
            Ok(Ok(data)) => Ok(data),
            Ok(Err(e)) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not read {uuid}. Error: {e}");
                Err(ReadError::Unknown(e.to_string()))
            }
            Err(_) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Reading {uuid} timed out");
                Err(ReadError::Timeout)
            }
        }
    }

    /**
     * Connects if needed and makes sure control point responses and status notifications
     * reach the control point client.
     */
    async fn ensure_control_point_ready(&self) -> Result<(), ControlPointError> {
        if self.is_closed() {
            return Err(ConnectionError::Closed.into());
        }
        if !self.is_connected().await {
            log::info!(target: &FMS_LOGGER_TARGET, "Reconnecting...");
            self.connect().await.inspect_err(|e| {
                log::error!(target: &FMS_LOGGER_TARGET, "Failed to connect, cannot use the control point: {e}");
            })?;
        }
        self.ensure_session().await?;

        let is_subscribed = self
            .link_state()
            .subscriptions
            .contains(&FMC_CONTROL_POINT_UUID);
        if !is_subscribed {
            // Without indications the trainer rejects every write (§4.16.3).
            self.subscribe(FMC_CONTROL_POINT_UUID)
                .await
                .map_err(|e| ControlPointError::IndicationsUnavailable(e.to_string()))?;
            if let Err(e) = self.subscribe(FMC_STATUS_UUID).await {
                log::warn!(target: &FMS_LOGGER_TARGET, "No fitness machine status, losing control won't be noticed: {e}");
            }
        }
        Ok(())
    }

    /**
     * Adopts the link unless it already has a session: after the session's stream ended, or
     * when the link came up without `connect` (restored by the OS).
     */
    async fn ensure_session(&self) -> Result<(), ConnectionError> {
        let _connecting = self.connecting.lock().await;
        if self.is_closed() {
            return Err(ConnectionError::Closed);
        }
        if self.is_link_up() {
            return Ok(());
        }
        self.adopt_link().await
    }

    /**
     * Treats the link as new: resets the link state, starts its notification session and
     * bumps `link`, so the Indoor Bike Data task subscribes again and the target writer applies
     * the target again. The caller holds `connecting`.
     */
    async fn adopt_link(&self) -> Result<(), ConnectionError> {
        let notifications = match time::timeout(GATT_TIMEOUT, self.peripheral.notifications()).await
        {
            Ok(Ok(notifications)) => notifications,
            Ok(Err(e)) => return Err(ConnectionError::Unknown(e.to_string())),
            Err(_) => return Err(ConnectionError::Timeout),
        };

        let token = CancellationToken::new();
        let id = {
            let mut state = self.link_state();
            Self::reset(&mut state);
            let id = state.next_session_id;
            state.next_session_id = id.wrapping_add(1);
            state.session = Some(Session {
                id,
                token: token.clone(),
                indoor_bike_data: None,
            });
            self.publish_link_up(&state);
            id
        };
        self.control_point.on_disconnect();
        tokio::spawn(self.clone().run_session(id, token, notifications));

        self.link
            .send_modify(|count| *count = count.wrapping_add(1));
        log::debug!(target: &FMS_LOGGER_TARGET, "Notification session {id} started");
        Ok(())
    }

    /**
     * The session task: routes every notification until the stream ends or the session is
     * reset.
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
                log::info!(target: &FMS_LOGGER_TARGET, "Notification stream ended, treating control as lost");
                self.on_session_end(id);
                break;
            };

            match notification.uuid {
                FMC_CONTROL_POINT_UUID => self.control_point.on_indication(&notification.value),
                FMC_STATUS_UUID => self.control_point.on_status(&notification.value),
                FMC_INDOOR_BIKE_DATA_UUID => self.route_indoor_bike_data(id, notification.value),
                _ => {}
            }
        }
        log::debug!(target: &FMS_LOGGER_TARGET, "Notification session {id} ended");
    }

    fn route_indoor_bike_data(&self, id: u64, value: Vec<u8>) {
        let state = self.link_state();
        let Some(sender) = state
            .session
            .as_ref()
            .filter(|session| session.id == id)
            .and_then(|session| session.indoor_bike_data.as_ref())
        else {
            return;
        };
        if let Err(TrySendError::Full(_)) = sender.try_send(value) {
            log::warn!(target: &FMS_LOGGER_TARGET, "Dropping indoor bike data, the consumer is behind");
        }
    }

    /**
     * The session's stream ended. Unless a newer session replaced it, forgets the session and
     * the subscriptions, so the next command or the Indoor Bike Data task adopts the link again.
     */
    fn on_session_end(&self, id: u64) {
        {
            let mut state = self.link_state();
            if state.session.as_ref().map(|session| session.id) != Some(id) {
                return;
            }
            state.session = None;
            state.subscriptions.clear();
            self.publish_link_up(&state);
        }
        self.control_point.on_disconnect();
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

    fn reset_link_state(&self) {
        self.control_point.on_disconnect();
        let mut state = self.link_state();
        Self::reset(&mut state);
        self.publish_link_up(&state);
    }

    /**
     * Publishes whether `state` has a session. The caller holds `link_state`.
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
     * Ends the session (and with it the Indoor Bike Data channel) and forgets the subscriptions.
     */
    fn reset(state: &mut LinkState) {
        state.generation = state.generation.wrapping_add(1);
        state.subscriptions.clear();
        if let Some(session) = state.session.take() {
            session.token.cancel();
        }
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn link_state(&self) -> MutexGuard<'_, LinkState> {
        // The state stays consistent if a holder panicked: every update is a single step.
        self.link_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Characteristics {
    fn get(&self, uuid: Uuid) -> Option<&Characteristic> {
        match uuid {
            FMC_CONTROL_POINT_UUID => Some(&self.control_point),
            FMC_INDOOR_BIKE_DATA_UUID => self.indoor_bike_data.as_ref(),
            FMC_STATUS_UUID => self.status.as_ref(),
            FMC_FEATURES_UUID => self.features.as_ref(),
            FMC_SUPPORTED_POWER_RANGE_UUID => self.power_range.as_ref(),
            _ => None,
        }
    }
}

/**
 * Sends the Indoor Bike Data records of one session until it ends. Each session starts with an
 * empty assembler, so a split record isn't merged across a link loss (§4.18).
 */
async fn forward_indoor_bike_data<T, F: Fn(IndoorBikeData) -> T>(
    records: &mut mpsc::Receiver<Vec<u8>>,
    mapper: &F,
    tx: &Sender<T>,
) {
    let mut assembler = IndoorBikeDataAssembler::new();
    while let Some(value) = records.recv().await {
        let parsed = match parse_indoor_bike_data(&value) {
            Ok(parsed) => parsed,
            Err(e) => {
                log::warn!(target: &FMS_LOGGER_TARGET, "Skipping indoor bike data: {e}");
                continue;
            }
        };
        let Some(record) = assembler.push(parsed) else {
            continue;
        };

        if let Err(err) = tx.send(mapper(record)).await {
            log::error!(target: &FMS_LOGGER_TARGET, "Error trying to send IBD. Error: {:?}", err);
        }
    }
}

/**
 * Writes to the control point characteristic over BLE.
 */
#[derive(Debug)]
struct BleControlPoint<P> {
    peripheral: P,
    characteristic: Characteristic,
}

#[async_trait]
impl<P: gatt::GattPeripheral> ControlPointTransport for BleControlPoint<P> {
    async fn write(&self, payload: &[u8]) -> Result<(), ControlPointError> {
        let write = self
            .peripheral
            .write(&self.characteristic, payload, WriteType::WithResponse);
        match time::timeout(GATT_TIMEOUT, write).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Writing to the control point failed. Error: {e}");
                Err(ControlPointError::WriteFailed(e.to_string()))
            }
            Err(_) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Writing to the control point timed out");
                Err(ControlPointError::WriteFailed(String::from("timed out")))
            }
        }
    }
}

#[async_trait]
impl<P: gatt::GattPeripheral> Link for FitnessMachineService<P> {
    async fn is_connected(&self) -> bool {
        FitnessMachineService::is_connected(self).await
    }

    async fn connect(&self) -> Result<(), ConnectionError> {
        FitnessMachineService::connect(self).await
    }

    /**
     * Adopts a link that came up without `connect`, e.g. restored by the OS (A6).
     */
    async fn on_connected(&self) {
        if let Err(e) = self.ensure_session().await {
            log::warn!(target: &FMS_LOGGER_TARGET, "Could not adopt the link: {e}");
        }
    }

    async fn on_disconnected(&self) {
        self.on_link_down().await;
    }
}

#[cfg(test)]
mod tests {
    use futures::future::join_all;
    use tokio::sync::mpsc;
    use tokio::time::{sleep, timeout, Instant};

    use super::*;
    use crate::control_point::StopOrPause;
    use crate::testing::{fitness_machine_service, Call, ConnectBehaviour, FakePeripheral};

    /** More Data 0, speed 10 km/h, power 200 W */
    const FULL_RECORD: [u8; 6] = [0x40, 0x00, 0xE8, 0x03, 0xC8, 0x00];
    /** More Data 1 (no speed), power 200 W: the first part of a split record */
    const FIRST_PART: [u8; 4] = [0x41, 0x00, 0xC8, 0x00];
    /** More Data 0, speed 10 km/h */
    const SPEED_ONLY: [u8; 4] = [0x00, 0x00, 0xE8, 0x03];

    #[tokio::test(start_paused = true)]
    async fn request_control_connects_subscribes_and_writes_request_control() {
        guard(async {
            let (fms, trainer) = service();

            fms.request_control().await.unwrap();

            assert_eq!(
                trainer.calls(),
                vec![
                    Call::Connect,
                    Call::Notifications,
                    Call::Subscribe(FMC_CONTROL_POINT_UUID),
                    Call::Subscribe(FMC_STATUS_UUID),
                    Call::Write(FMC_CONTROL_POINT_UUID, vec![0x00]),
                ]
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn indoor_bike_data_flows_again_after_a_reconnect() {
        guard(async {
            let (fms, trainer) = service();
            fms.connect().await.unwrap();
            let (tx, mut rx) = mpsc::channel(8);
            fms.get_indoor_bike_data(|data| data, &tx, CancellationToken::new())
                .await
                .unwrap();

            trainer.notify(FMC_INDOOR_BIKE_DATA_UUID, &FULL_RECORD);
            assert_eq!(rx.recv().await.unwrap().power, Some(200));

            trainer.drop_link();
            fms.connect().await.unwrap();
            until(|| trainer.count(&Call::Subscribe(FMC_INDOOR_BIKE_DATA_UUID)) == 2).await;

            trainer.notify(FMC_INDOOR_BIKE_DATA_UUID, &FULL_RECORD);
            assert_eq!(rx.recv().await.unwrap().power, Some(200));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_split_record_is_not_merged_across_a_link_loss() {
        guard(async {
            let (fms, trainer) = service();
            fms.connect().await.unwrap();
            let (tx, mut rx) = mpsc::channel(8);
            fms.get_indoor_bike_data(|data| data, &tx, CancellationToken::new())
                .await
                .unwrap();

            trainer.notify(FMC_INDOOR_BIKE_DATA_UUID, &FIRST_PART);
            trainer.drop_link();
            fms.connect().await.unwrap();
            until(|| trainer.count(&Call::Subscribe(FMC_INDOOR_BIKE_DATA_UUID)) == 2).await;
            trainer.notify(FMC_INDOOR_BIKE_DATA_UUID, &SPEED_ONLY);

            let record = rx.recv().await.unwrap();
            assert_eq!(record.speed, Some(10.0));
            assert_eq!(record.power, None);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn commands_work_after_the_notification_stream_ends_on_a_live_link() {
        guard(async {
            let (fms, trainer) = service();
            fms.request_control().await.unwrap();

            trainer.end_streams();
            sleep(Duration::from_millis(10)).await;
            let result = fms
                .send_command(&ControlPointCommand::SetTargetPower(200))
                .await;

            assert_eq!(result, Ok(vec![]));
            // A new listener, and control requested again.
            assert_eq!(trainer.count(&Call::Notifications), 2);
            assert_eq!(trainer.count(&request_control()), 2);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn other_calls_return_while_connect_hangs() {
        guard(async {
            let (fms, trainer) = service();
            trainer.set_connect(ConnectBehaviour::Hang);
            let connecting = tokio::spawn({
                let fms = fms.clone();
                async move { fms.connect().await }
            });
            until(|| trainer.count(&Call::Connect) == 1).await;
            let start = Instant::now();

            assert!(!fms.is_connected().await);
            assert_eq!(fms.peripheral_id(), "fake-trainer");
            // Fails, since the link is down, but doesn't wait for the connect.
            assert!(fms.subscribe(FMC_STATUS_UUID).await.is_err());
            assert!(start.elapsed() < Duration::from_secs(1));

            trainer.release_connect();
            connecting.await.unwrap().unwrap();
            assert!(fms.is_connected().await);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_hanging_connect_times_out_and_disconnects() {
        guard(async {
            let (fms, trainer) = service();
            trainer.set_connect(ConnectBehaviour::Hang);
            let start = Instant::now();

            let result = fms.connect().await;

            assert!(matches!(result, Err(ConnectionError::Timeout)));
            assert_eq!(start.elapsed(), CONNECT_TIMEOUT);
            assert_eq!(trainer.calls(), vec![Call::Connect, Call::Disconnect]);
            assert_eq!(*fms.link_changes().borrow(), 0);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn concurrent_calls_all_finish() {
        guard(async {
            let (fms, _trainer) = service();
            fms.connect().await.unwrap();

            let subscribes = join_all((0..20).map(|i| {
                let fms = fms.clone();
                let uuid = if i % 2 == 0 {
                    FMC_INDOOR_BIKE_DATA_UUID
                } else {
                    FMC_STATUS_UUID
                };
                tokio::spawn(async move { fms.subscribe(uuid).await })
            }));
            let connect = tokio::spawn({
                let fms = fms.clone();
                async move { fms.connect().await }
            });
            let is_connected = tokio::spawn({
                let fms = fms.clone();
                async move { fms.is_connected().await }
            });
            let command = tokio::spawn({
                let fms = fms.clone();
                async move {
                    fms.send_command(&ControlPointCommand::SetTargetPower(200))
                        .await
                }
            });

            for subscribed in subscribes.await {
                subscribed.unwrap().unwrap();
            }
            connect.await.unwrap().unwrap();
            assert!(is_connected.await.unwrap());
            assert_eq!(command.await.unwrap(), Ok(vec![]));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_old_session_ending_does_not_clear_a_newer_one() {
        guard(async {
            let (fms, trainer) = service();
            fms.request_control().await.unwrap();
            let old = session_id(&fms);
            trainer.drop_link();
            fms.request_control().await.unwrap();
            let new = session_id(&fms);

            fms.on_session_end(old);
            fms.send_command(&ControlPointCommand::SetTargetPower(200))
                .await
                .unwrap();

            assert_ne!(old, new);
            assert_eq!(session_id(&fms), new);
            // Control was kept, and no third session started.
            assert_eq!(trainer.count(&request_control()), 2);
            assert_eq!(trainer.count(&Call::Notifications), 2);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn notifications_are_read_once_per_link() {
        guard(async {
            let (fms, trainer) = service();
            let (tx, _rx) = mpsc::channel(8);

            fms.connect().await.unwrap();
            fms.request_control().await.unwrap();
            fms.get_indoor_bike_data(|data| data, &tx, CancellationToken::new())
                .await
                .unwrap();
            fms.send_command(&ControlPointCommand::SetTargetPower(200))
                .await
                .unwrap();
            assert_eq!(trainer.count(&Call::Notifications), 1);

            trainer.drop_link();
            fms.connect().await.unwrap();
            until(|| trainer.count(&Call::Subscribe(FMC_INDOOR_BIKE_DATA_UUID)) == 2).await;
            fms.send_command(&ControlPointCommand::SetTargetPower(200))
                .await
                .unwrap();

            assert_eq!(trainer.count(&Call::Notifications), 2);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn each_notification_reaches_its_consumer() {
        guard(async {
            let (fms, trainer) = service();
            let mut statuses = fms.statuses();
            let (tx, mut rx) = mpsc::channel(8);
            fms.connect().await.unwrap();
            fms.get_indoor_bike_data(|data| data, &tx, CancellationToken::new())
                .await
                .unwrap();

            // The control point response reaches the client, or this times out.
            fms.request_control().await.unwrap();
            trainer.notify(FMC_STATUS_UUID, &[0x02, 0x02]);
            trainer.notify(FMC_INDOOR_BIKE_DATA_UUID, &FULL_RECORD);

            assert_eq!(
                statuses.recv().await.unwrap(),
                FitnessMachineStatus::StoppedOrPausedByUser(Some(StopOrPause::Pause))
            );
            assert_eq!(rx.recv().await.unwrap().power, Some(200));
            sleep(Duration::from_millis(10)).await;
            assert!(
                rx.try_recv().is_err(),
                "only Indoor Bike Data is parsed as records"
            );
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_session_ends_when_the_link_drops() {
        guard(async {
            let (fms, trainer) = service();
            fms.request_control().await.unwrap();
            assert!(fms.is_link_up());

            trainer.drop_link();
            sleep(Duration::from_millis(10)).await;

            assert!(!fms.is_link_up());
            assert!(fms.link_state().subscriptions.is_empty());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_link_up_without_connect_is_adopted() {
        guard(async {
            let (fms, trainer) = service();
            let mut link = fms.link_changes();
            trainer.restore_link_silently();

            Link::on_connected(&fms).await;
            Link::on_connected(&fms).await;

            assert!(fms.is_link_up());
            assert_eq!(trainer.count(&Call::Connect), 0);
            assert_eq!(trainer.count(&Call::Notifications), 1);
            // Bumped once: the second call found the session.
            assert!(link.has_changed().unwrap());
            assert_eq!(*link.borrow_and_update(), 1);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn link_up_changes_follow_the_session() {
        guard(async {
            let (fms, trainer) = service();
            let mut link_up = fms.link_up_changes();
            assert!(!*link_up.borrow_and_update());

            fms.connect().await.unwrap();
            assert!(link_up.has_changed().unwrap());
            assert!(*link_up.borrow_and_update());

            trainer.drop_link();
            link_up.changed().await.unwrap();
            assert!(!*link_up.borrow_and_update());

            fms.connect().await.unwrap();
            fms.close();
            assert!(!*link_up.borrow_and_update());
            assert!(!fms.is_link_up());
        })
        .await;
    }

    /**
     * A disconnected trainer that answers every control point write with success.
     */
    fn service() -> (FitnessMachineService<FakePeripheral>, FakePeripheral) {
        let trainer = FakePeripheral::new().with_control_point_responder();
        let fms = FitnessMachineService::new(trainer.clone(), fitness_machine_service()).unwrap();
        (fms, trainer)
    }

    fn request_control() -> Call {
        Call::Write(FMC_CONTROL_POINT_UUID, vec![0x00])
    }

    fn session_id(fms: &FitnessMachineService<FakePeripheral>) -> u64 {
        fms.link_state()
            .session
            .as_ref()
            .map(|session| session.id)
            .unwrap()
    }

    async fn until(condition: impl Fn() -> bool) {
        while !condition() {
            sleep(Duration::from_millis(10)).await;
        }
    }

    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(60), test)
            .await
            .expect("deadlock or hang");
    }
}
