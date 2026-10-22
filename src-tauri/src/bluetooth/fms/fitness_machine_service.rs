use async_trait::async_trait;
use btleplug::api::Central;
use btleplug::api::{CharPropFlags, Characteristic, Peripheral as _, Service, WriteType};
use btleplug::platform::Peripheral;
use futures::StreamExt;
use serde::Serialize;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc::Sender, watch, Mutex};
use tokio::task::JoinHandle;
use tokio::time;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::bluetooth::connectivity::{ConnectionError, ReadError, SubscriptionError};
use crate::bluetooth::device_context::DeviceContext;
use crate::bluetooth::fms::control_point::ControlPointError;
use crate::bluetooth::utils::get_peripheral_name;

use super::advertisement::advertises_indoor_bike;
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
 * Bounds a connect. Connecting to a trainer that is switched off can hang (CoreBluetooth never
 * times out), and `connect` blocks every other connect and disconnect while it runs.
 */
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DISCOVER_TIMEOUT: Duration = Duration::from_secs(10);
/** Bounds subscribe, read, write, disconnect and getting the notification stream. */
const GATT_TIMEOUT: Duration = Duration::from_secs(5);
/** `is_connected` counts as false after this. */
const IS_CONNECTED_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Serialize, Debug)]
pub enum TrainingSessionStatus {
    Rfu = 0,
    Ready,
    Running,
    Paused,
    Stopped,
}

pub async fn find_fms_in_peripheral(peripheral: &Peripheral) -> Option<FitnessMachineService> {
    let Ok(Ok(_)) = time::timeout(DISCOVER_TIMEOUT, peripheral.discover_services()).await else {
        let device_name = match get_peripheral_name(peripheral).await {
            Some(name) => name,
            None => String::from("unknown"),
        };

        log::debug!(target: &FMS_LOGGER_TARGET, "Could not discover services for peripheral '{device_name}'.");
        return None;
    };

    let service = peripheral
        .services()
        .into_iter()
        .find(|s| s.uuid == FITNESS_MACHINE_SERVICE_UUID)?;

    log::debug!(target: &FMS_LOGGER_TARGET, "Found FMS service");
    FitnessMachineService::new(peripheral.to_owned(), service)
}

/**
 * Connects to the first known peripheral that advertises an FTMS indoor bike (§3.1).
 * Peripherals that don't advertise one are skipped without connecting.
 */
pub async fn find_fitness_machine_service(
    device_context: &DeviceContext,
) -> Result<FitnessMachineService, ConnectionError> {
    log::debug!(target: &FMS_LOGGER_TARGET, "Looking for fms...");
    let peripherals = device_context.central.peripherals().await.map_err(|e| {
        log::error!(target: &FMS_LOGGER_TARGET, "Could not list peripherals. Error: {e}");
        ConnectionError::GettingPeripheralsFailed
    })?;

    for p in peripherals {
        if !is_indoor_bike(&p).await {
            log::debug!(target: &FMS_LOGGER_TARGET, "Peripheral {} is no indoor bike. Skipping...", p.id());
            continue;
        }

        log::debug!(target: &FMS_LOGGER_TARGET, "Connecting to peripheral...");
        let Ok(_) = p.connect().await else {
            log::error!(target: &FMS_LOGGER_TARGET, "Could not connect to peripheral {}. Skipping...", p.id());
            continue;
        };

        match find_fms_in_peripheral(&p).await {
            Some(fms) => return Ok(fms),
            None => {
                if let Err(e) = p.disconnect().await {
                    log::warn!(target: &FMS_LOGGER_TARGET, "Could not disconnect from peripheral {}. Error: {e}", p.id());
                }
            }
        }
    }

    Err(ConnectionError::DeviceNotFound)
}

async fn is_indoor_bike(peripheral: &Peripheral) -> bool {
    match peripheral.properties().await {
        Ok(Some(props)) => advertises_indoor_bike(&props.service_data, &props.services),
        Ok(None) => false,
        Err(e) => {
            log::debug!(target: &FMS_LOGGER_TARGET, "No properties for peripheral {}: {e}", peripheral.id());
            false
        }
    }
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
 * What doesn't survive the link. Reset on every connect and disconnect.
 */
#[derive(Debug, Default)]
struct LinkState {
    // Bumped on every reset, so a subscribe that finishes after one doesn't record a
    // subscription for the new link.
    generation: u64,
    subscriptions: HashSet<Uuid>,
    // The running control point listener: its id and the token that cancels it.
    control_point_listener: Option<(u64, CancellationToken)>,
    next_listener_id: u64,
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
            return Ok(());
        }

        // Control and subscriptions don't survive the link.
        self.reset_link_state();

        match time::timeout(CONNECT_TIMEOUT, self.peripheral.connect()).await {
            Ok(Ok(())) => {
                self.link
                    .send_modify(|count| *count = count.wrapping_add(1));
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
     * Stops routing control point responses and status to this service, without
     * disconnecting, and refuses every later connect and command, also through clones. For a
     * trainer that is shut down. Disconnecting still works.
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
     * Changes on every successful connect. Control and subscriptions don't survive the link,
     * so whatever was set on the trainer has to be set again.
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
     * until `token` is cancelled. Subscribes again after every reconnect, since subscriptions
     * and the notification stream don't survive the link. Reconnecting is the link
     * supervisor's job (`link_supervisor.rs`, started by `Trainer::setup`) or a control point
     * command's. Returns the task, which ends soon after `token` is cancelled.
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
        // Taken before the first subscription, so the task sees every later connect.
        let mut link = self.link.subscribe();
        let first_stream = self.indoor_bike_data_stream().await?;

        let fms = self.clone();
        let tx = sender.clone();
        let task = tokio::spawn(async move {
            let mut stream = Some(first_stream);
            loop {
                let mut reconnected = false;
                if let Some(current) = stream.take() {
                    tokio::select! {
                        _ = token.cancelled() => break,
                        _ = forward_indoor_bike_data(current, &mapper, &tx) => {
                            log::info!(target: &FMS_LOGGER_TARGET, "Indoor bike data stream ended");
                        }
                        changed = link.changed() => match changed {
                            Ok(()) => reconnected = true,
                            Err(_) => break,
                        },
                    }
                }

                // Waits for a reconnect, or retries after a delay if the link stayed up.
                if !reconnected {
                    tokio::select! {
                        _ = token.cancelled() => break,
                        changed = link.changed() => if changed.is_err() { break },
                        _ = time::sleep(RESUBSCRIBE_DELAY) => {}
                    }
                }
                if !fms.is_connected().await {
                    continue;
                }

                log::info!(target: &FMS_LOGGER_TARGET, "Subscribing to indoor bike data again");
                let result = tokio::select! {
                    _ = token.cancelled() => break,
                    result = fms.indoor_bike_data_stream() => result,
                };
                match result {
                    Ok(new_stream) => stream = Some(new_stream),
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
     * Subscribes to Indoor Bike Data unless already subscribed on this link, and returns the
     * peripheral's notification stream.
     */
    async fn indoor_bike_data_stream(&self) -> Result<NotificationStream, SubscriptionError> {
        // Taken before subscribing, so no notification is missed.
        let stream = match time::timeout(GATT_TIMEOUT, self.peripheral.notifications()).await {
            Ok(Ok(stream)) => stream,
            Ok(Err(e)) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not get IBD notifications. Error: {e}");
                return Err(SubscriptionError::Unknown(e.to_string()));
            }
            Err(_) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Getting IBD notifications timed out");
                return Err(SubscriptionError::Timeout);
            }
        };

        // `subscribe` returns early if already subscribed.
        self.subscribe(FMC_INDOOR_BIKE_DATA_UUID)
            .await
            .inspect_err(|e| {
                log::error!(target: &FMS_LOGGER_TARGET, "Failed to subscribe to IBD characteristic. Error: {e}");
            })?;

        Ok(stream)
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

        let is_subscribed = self
            .link_state()
            .subscriptions
            .contains(&FMC_CONTROL_POINT_UUID);
        if !is_subscribed {
            self.start_control_point_listener().await?;
        }
        Ok(())
    }

    /**
     * Subscribes to control point indications (without them the trainer rejects every write,
     * §4.16.3) and Fitness Machine Status, and routes both to the control point client.
     */
    async fn start_control_point_listener(&self) -> Result<(), ControlPointError> {
        // Taken before subscribing, so no indication is missed.
        let mut notifications =
            match time::timeout(GATT_TIMEOUT, self.peripheral.notifications()).await {
                Ok(Ok(notifications)) => notifications,
                Ok(Err(e)) => return Err(ControlPointError::IndicationsUnavailable(e.to_string())),
                Err(_) => {
                    return Err(ControlPointError::IndicationsUnavailable(String::from(
                        "getting notifications timed out",
                    )))
                }
            };

        self.subscribe(FMC_CONTROL_POINT_UUID)
            .await
            .map_err(|e| ControlPointError::IndicationsUnavailable(e.to_string()))?;
        if let Err(e) = self.subscribe(FMC_STATUS_UUID).await {
            log::warn!(target: &FMS_LOGGER_TARGET, "No fitness machine status, losing control won't be noticed: {e}");
        }

        let token = CancellationToken::new();
        let (id, previous) = {
            let mut state = self.link_state();
            let id = state.next_listener_id;
            state.next_listener_id = id.wrapping_add(1);
            (
                id,
                state.control_point_listener.replace((id, token.clone())),
            )
        };
        if let Some((_, previous)) = previous {
            previous.cancel();
        }

        let fms = self.clone();
        tokio::spawn(async move {
            loop {
                let notification = tokio::select! {
                    _ = token.cancelled() => break,
                    notification = notifications.next() => notification,
                };
                let Some(notification) = notification else {
                    log::info!(target: &FMS_LOGGER_TARGET, "Notification stream ended, treating control as lost");
                    fms.on_listener_end(id);
                    break;
                };

                if notification.uuid == FMC_CONTROL_POINT_UUID {
                    fms.control_point.on_indication(&notification.value);
                } else if notification.uuid == FMC_STATUS_UUID {
                    fms.control_point.on_status(&notification.value);
                }
            }
        });

        Ok(())
    }

    /**
     * The listener's notification stream ended. Unless a newer listener replaced it, forgets
     * the control point and status subscriptions, so the next command subscribes again and
     * starts a new listener.
     */
    fn on_listener_end(&self, id: u64) {
        {
            let mut state = self.link_state();
            if !matches!(state.control_point_listener, Some((current, _)) if current == id) {
                return;
            }
            state.control_point_listener = None;
            state.subscriptions.remove(&FMC_CONTROL_POINT_UUID);
            state.subscriptions.remove(&FMC_STATUS_UUID);
        }
        self.control_point.on_disconnect();
    }

    fn reset_link_state(&self) {
        self.control_point.on_disconnect();
        let mut state = self.link_state();
        state.generation = state.generation.wrapping_add(1);
        state.subscriptions.clear();
        if let Some((_, listener)) = state.control_point_listener.take() {
            listener.cancel();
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
 * Sends the Indoor Bike Data records of `stream` until it ends. A new stream starts with an
 * empty assembler, so a split record isn't merged across a link loss (§4.18).
 */
async fn forward_indoor_bike_data<T, F: Fn(IndoorBikeData) -> T>(
    mut stream: NotificationStream,
    mapper: &F,
    tx: &Sender<T>,
) {
    let mut assembler = IndoorBikeDataAssembler::new();
    while let Some(notification) = stream.next().await {
        // The stream carries every subscribed characteristic of the peripheral.
        if notification.uuid != FMC_INDOOR_BIKE_DATA_UUID {
            continue;
        }

        let parsed = match parse_indoor_bike_data(&notification.value) {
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
}

#[cfg(test)]
mod tests {
    use futures::future::join_all;
    use tokio::sync::mpsc;
    use tokio::time::{sleep, timeout, Instant};

    use super::*;
    use crate::bluetooth::fms::testing::{
        fitness_machine_service, Call, ConnectBehaviour, FakePeripheral,
    };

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
    async fn an_old_listener_ending_does_not_clear_a_newer_one() {
        guard(async {
            let (fms, trainer) = service();
            fms.request_control().await.unwrap();
            let old = listener_id(&fms);
            fms.start_control_point_listener().await.unwrap();
            let new = listener_id(&fms);

            fms.on_listener_end(old);
            fms.send_command(&ControlPointCommand::SetTargetPower(200))
                .await
                .unwrap();

            assert_ne!(old, new);
            assert_eq!(listener_id(&fms), new);
            // Control was kept, and no third listener started.
            assert_eq!(trainer.count(&request_control()), 1);
            assert_eq!(trainer.count(&Call::Notifications), 2);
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

    fn listener_id(fms: &FitnessMachineService<FakePeripheral>) -> u64 {
        fms.link_state()
            .control_point_listener
            .as_ref()
            .map(|(id, _)| *id)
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
