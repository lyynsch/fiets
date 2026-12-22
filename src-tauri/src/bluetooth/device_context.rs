use std::collections::{BTreeSet, HashMap};
use std::fmt::{self, Display};
use std::future::Future;
use std::hash::Hash;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use btleplug::api::{
    BDAddr, Central, CentralEvent, Manager as _, Peripheral as ApiPeripheral, ScanFilter,
    Service,
};
#[cfg(not(target_os = "android"))]
use btleplug::api::CentralState;
use btleplug::platform::{Adapter, Manager, Peripheral, PeripheralId};
use futures::channel::mpsc::{unbounded, UnboundedSender};
use futures::stream::BoxStream;
use futures::{Stream, StreamExt};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::mpsc::Sender;
use tokio::sync::{watch, Mutex, RwLock};
use tokio::time::{self, Instant};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use fiets_ftms::connectivity::{ConnectionError, CONNECT_TIMEOUT};
use fiets_ftms::gatt::{discover_services, GattPeripheral};
use fiets_ftms::link_supervisor::LinkDrops;

#[cfg(not(target_os = "android"))]
use super::adapter_state::status_of;
use super::adapter_state::{follow_adapter_state, BluetoothStatus};
use super::error::BluetoothError;
use super::peripheral::BlePeripheral;

static CONTEXT_LOGGER_TARGET: &str = "DeviceContext";

/**
 * Bounds creating the manager and finding the adapter. Both talk to the platform's Bluetooth
 * service (D-Bus on Linux), and the context's slot is locked while they run.
 */
const CREATE_TIMEOUT: Duration = Duration::from_secs(5);
/**
 * Bounds starting and stopping a scan, getting the adapter's event stream and reading its
 * state.
 */
const SCAN_TIMEOUT: Duration = Duration::from_secs(5);
/**
 * Bounds the rider's connect (`try_connect_to_device`), which includes BlueZ's discovery of the
 * services. Longer than the link supervisor's `fiets_ftms::connectivity::CONNECT_TIMEOUT`: a
 * Garmin HRM-Pro+ asks for a 2 s connection interval when idle, BlueZ starts the next
 * connection with it, and discovering its services took 37 s then.
 */
const DEVICE_CONNECT_TIMEOUT: Duration = Duration::from_secs(60);
/** How long `try_connect_to_device` waits before asking again for a link that is up */
const CONNECT_RETRY_INTERVAL: Duration = Duration::from_millis(500);
/** Bounds asking whether a link is up */
const IS_CONNECTED_TIMEOUT: Duration = Duration::from_secs(2);
/** Bounds `disconnect_best_effort`. */
const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/** How long `get_devices` scans before listing what it found. */
const GET_DEVICES_SCAN_TIME: Duration = Duration::from_secs(8);
/** How long after the adapter's events ended, or couldn't be had, they are asked for again. */
const EVENTS_RETRY_INTERVAL: Duration = Duration::from_secs(15);
/**
 * How often a device's info is looked up for discovery at most. Its advertisements come many
 * times a second, each an event, and on BlueZ each lookup is a D-Bus call. A sighting within
 * this time of the last lookup is dropped: discovery only needs to know it's still there.
 */
const SIGHTING_INTERVAL: Duration = Duration::from_secs(2);
/**
 * How recently a device must have advertised for `advertised_lately`: a few of
 * `SIGHTING_INTERVAL`, so a missed event or two doesn't count it gone.
 */
const ADVERTISED_LATELY: Duration = Duration::from_secs(10);
/** Disconnect events kept for link supervisors that haven't read them yet */
const LINK_DROP_BUFFER: usize = 16;

type CentralEvents = Pin<Box<dyn Stream<Item = CentralEvent> + Send>>;

/**
 * Try creating a device context with a bluetooth manager and the first central adapter.
 * Gives up after `CREATE_TIMEOUT`.
 */
pub async fn try_create_context() -> Result<DeviceContext, BluetoothError> {
    log::debug!(target: &CONTEXT_LOGGER_TARGET, "Creating bluetooth context.");
    // Android asks the rider for the permissions first, which takes as long as they take.
    #[cfg(target_os = "android")]
    super::android::ensure_access().await?;

    time::timeout(CREATE_TIMEOUT, create_context())
        .await
        .unwrap_or_else(|_| {
            log::error!(target: &CONTEXT_LOGGER_TARGET, "Creating the bluetooth context timed out.");
            Err(BluetoothError::ManagerUnavailable(String::from(
                "the Bluetooth service did not respond in time",
            )))
        })
}

async fn create_context() -> Result<DeviceContext, BluetoothError> {
    #[cfg(target_os = "android")]
    super::android::btleplug_started()?;

    let manager = Manager::new().await.map_err(|e| {
        log::error!(target: &CONTEXT_LOGGER_TARGET, "Could not create bluetooth manager: {e}");
        BluetoothError::ManagerUnavailable(e.to_string())
    })?;

    let central = get_central(&manager).await?;

    Ok(DeviceContext::new(manager, central))
}

async fn get_central(manager: &Manager) -> Result<Adapter, BluetoothError> {
    // CoreBluetooth checks the app's permission here.
    let adapters = manager.adapters().await.map_err(|e| {
        log::error!(target: &CONTEXT_LOGGER_TARGET, "Could not list bluetooth adapters: {e}");
        match e {
            btleplug::Error::PermissionDenied => BluetoothError::PermissionDenied,
            e => BluetoothError::ManagerUnavailable(e.to_string()),
        }
    })?;

    adapters.into_iter().next().ok_or_else(|| {
        log::error!(target: &CONTEXT_LOGGER_TARGET, "No bluetooth adapter found.");
        BluetoothError::NoAdapter
    })
}

/**
 * Disconnects a peripheral nothing else owns: after a connect timed out, or one that turned
 * out not to be a usable trainer or heart rate monitor. Failures are only logged, and it gives up after
 * `DISCONNECT_TIMEOUT`.
 */
pub async fn disconnect_best_effort<P: GattPeripheral>(peripheral: &P) {
    match time::timeout(DISCONNECT_TIMEOUT, peripheral.disconnect()).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            log::debug!(target: &CONTEXT_LOGGER_TARGET, "Disconnecting {} failed: {e}", peripheral.id());
        }
        Err(_) => {
            log::debug!(target: &CONTEXT_LOGGER_TARGET, "Disconnecting {} timed out", peripheral.id());
        }
    }
}

/**
 * What the adapter knows about a peripheral. Its properties collect everything it advertised so
 * far, and are empty if it reported none yet.
 */
pub async fn device_info(peripheral: &Peripheral) -> Result<DeviceInfo, BluetoothError> {
    let properties = peripheral
        .properties()
        .await
        .map_err(|e| BluetoothError::Unknown(e.to_string()))?
        .unwrap_or_default();

    Ok(DeviceInfo {
        id: ApiPeripheral::id(peripheral),
        name: properties.local_name,
        address: peripheral.address(),
        services: properties.services,
        service_data: properties.service_data,
    })
}

/**
 * The device an event says was seen advertising: discovered, or seen again (an RSSI change or
 * an advertisement's data). None for other events.
 */
fn sighting(event: CentralEvent) -> Option<PeripheralId> {
    match event {
        CentralEvent::DeviceDiscovered(id)
        | CentralEvent::DeviceUpdated(id)
        | CentralEvent::ManufacturerDataAdvertisement { id, .. }
        | CentralEvent::ServiceDataAdvertisement { id, .. }
        | CentralEvent::ServicesAdvertisement { id, .. } => Some(id),
        CentralEvent::DeviceConnected(_)
        | CentralEvent::DeviceDisconnected(_)
        | CentralEvent::StateUpdate(_) => None,
    }
}

/**
 * What the adapter knows about the device `id`, None if it can't tell.
 */
async fn sighted_device(central: &Adapter, id: PeripheralId) -> Option<DeviceInfo> {
    let peripheral = match central.peripheral(&id).await {
        Ok(peripheral) => peripheral,
        Err(e) => {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Unable to retrieve peripheral data for discovered device: {e}");
            return None;
        }
    };

    device_info(&peripheral)
        .await
        .inspect_err(|e| {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Unable to get properties of peripheral {id:?}: {e}");
        })
        .ok()
}

/**
 * What the adapter reported about a device. `Id` is btleplug's `PeripheralId` in the app.
 * Tests use their own, since a `PeripheralId` can't be built there.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInfo<Id = PeripheralId> {
    pub id: Id,
    pub name: Option<String>,
    pub address: BDAddr,
    pub services: Vec<Uuid>,
    pub service_data: HashMap<Uuid, Vec<u8>>,
}

/**
 * The Bluetooth adapter: scanning, its events and its state, and connecting to a device.
 * One task reads the adapter's events for as long as the context lives (`follow_events`):
 * the state for the Bluetooth status, sightings for discovery while it listens, and
 * disconnects for the link supervisors (`link_drops`). Clones share all of it.
 */
#[derive(Debug, Clone)]
pub struct DeviceContext {
    // Never read, but kept alive with the adapter: dropping the btleplug Manager might end the
    // platform session, and that isn't verified.
    _manager: Manager,
    // Not locked: btleplug's adapter is a cheap handle and every method takes &self.
    pub central: Adapter,

    scan: Arc<ScanState>,
    listeners: Arc<Mutex<HashMap<String, Sender<DeviceInfo>>>>,
    // Whether sightings go to the listeners: from `start_event_listener` to `stop_event_listener`.
    forwarding: Arc<AtomicBool>,
    // Every peripheral the adapter reported disconnected.
    link_drops: broadcast::Sender<PeripheralId>,
    // When each device was last seen advertising, whether discovery listens or not.
    advertised: Arc<StdMutex<Advertised<PeripheralId>>>,
    // Cancels the task `follow_events` started.
    events_token: Arc<RwLock<CancellationToken>>,
}

impl DeviceContext {
    fn new(manager: Manager, central: Adapter) -> DeviceContext {
        DeviceContext {
            _manager: manager,
            central,
            scan: Arc::new(ScanState::default()),
            listeners: Arc::new(Mutex::new(HashMap::new())),
            forwarding: Arc::new(AtomicBool::new(false)),
            link_drops: broadcast::channel(LINK_DROP_BUFFER).0,
            advertised: Arc::new(StdMutex::new(Advertised::default())),
            events_token: Arc::new(RwLock::new(CancellationToken::new())),
        }
    }

    /**
     * Start scanning for devices. Each successful call needs one `stop_scan`: the adapter
     * scans until the last caller stopped (see `ScanState`).
     */
    pub async fn start_scan(&self) -> Result<(), BluetoothError> {
        // btleplug's scan throws on Android while it can't scan: say why instead.
        #[cfg(target_os = "android")]
        super::android::ensure_scannable().await?;
        self.scan.start(|| self.start_adapter_scan()).await
    }

    /**
     * Ends one `start_scan`.
     */
    pub async fn stop_scan(&self) -> Result<(), BluetoothError> {
        self.scan
            .stop(|| async { cleared(self.central.stop_scan().await) })
            .await
    }

    /**
     * The devices the adapter knows about. Scans for `GET_DEVICES_SCAN_TIME` first, then ends
     * its scan. A device whose properties can't be read is skipped.
     * TODO: dont sleep
     */
    pub async fn find_devices(&self) -> Result<Vec<DeviceInfo>, BluetoothError> {
        self.start_scan().await?;
        time::sleep(GET_DEVICES_SCAN_TIME).await;
        let peripherals = self.central.peripherals().await;
        if let Err(e) = self.stop_scan().await {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Could not stop scanning: {e}");
        }

        let peripherals = peripherals.map_err(|e| {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Getting peripherals failed: {e}");
            BluetoothError::GettingPeripheralsFailed
        })?;
        log::info!(target: &CONTEXT_LOGGER_TARGET, "Found peripherals: {}", peripherals.len());

        let mut devices = vec![];
        for peripheral in peripherals {
            match device_info(&peripheral).await {
                Ok(info) => devices.push(info),
                Err(e) => {
                    log::warn!(target: &CONTEXT_LOGGER_TARGET, "Skipping peripheral {}: {e}", peripheral.address());
                }
            }
        }
        Ok(devices)
    }

    /**
     * Connects to the device whose `PeripheralId` reads `device_id` (`BluetoothDevice::id`),
     * with the scan paused meanwhile (see `ScanState`). Each attempt is bounded by
     * `CONNECT_TIMEOUT`. BlueZ's connect also waits for the device's services, but only 5 s
     * (bluez-async), while a device at a slow connection interval needs far longer: when an
     * attempt fails only for that and the link is up, the connect is asked again, until
     * `DEVICE_CONNECT_TIMEOUT`. Any other failure, or a timed-out attempt, gives up at once.
     * Giving up disconnects, since dropping the connect doesn't cancel the OS connect on every
     * platform and a link may be up.
     */
    pub async fn try_connect_to_device(
        &self,
        device_id: &str,
    ) -> Result<BlePeripheral, BluetoothError> {
        let devices = cleared(self.central.peripherals().await).map_err(|e| {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Getting peripherals failed: {e}");
            BluetoothError::GettingPeripheralsFailed
        })?;
        let Some(p) = devices
            .into_iter()
            .find(|p| ApiPeripheral::id(p).to_string() == device_id)
        else {
            return Err(BluetoothError::DeviceNotFound);
        };

        let _paused = self.pause_scan().await;
        let deadline = Instant::now() + DEVICE_CONNECT_TIMEOUT;
        loop {
            // GattPeripheral has a connect too.
            let connect = async { cleared(ApiPeripheral::connect(&p).await) };
            let attempt_deadline = (Instant::now() + CONNECT_TIMEOUT).min(deadline);
            match time::timeout_at(attempt_deadline, connect).await {
                Ok(Ok(())) => {
                    log::info!(target: &CONTEXT_LOGGER_TARGET, "Connected to device {device_id}");
                    return Ok(BlePeripheral::new(p, self.clone()));
                }
                Ok(Err(e))
                    if services_still_loading(&e)
                        && Instant::now() < deadline
                        && link_is_up(&p).await =>
                {
                    log::info!(target: &CONTEXT_LOGGER_TARGET, "The link to {device_id} is up, its services aren't known yet: waiting. {e}");
                    time::sleep(CONNECT_RETRY_INTERVAL).await;
                }
                Ok(Err(e)) => {
                    log::warn!(target: &CONTEXT_LOGGER_TARGET, "Failed to connect to device {device_id}, reason: {:?}", e);
                    disconnect_best_effort(&p).await;
                    return Err(BluetoothError::DeviceConnectionFailed(e.to_string()));
                }
                Err(_) => {
                    log::warn!(target: &CONTEXT_LOGGER_TARGET, "Connecting to device {device_id} timed out");
                    disconnect_best_effort(&p).await;
                    return Err(BluetoothError::ConnectTimeout);
                }
            }
        }
    }

    /**
     * Adds a listener for the devices seen while discovery listens. Replaces the one with the
     * same `source`.
     */
    pub async fn add_event_listener(&self, source: String, listener: Sender<DeviceInfo>) {
        self.listeners.lock().await.insert(source, listener);
    }

    /**
     * Starts scanning, and passes every device seen to the listeners until
     * `stop_event_listener`. The event loop of `follow_events` sees them.
     */
    pub async fn start_event_listener(&self) -> Result<(), BluetoothError> {
        log::debug!(target: &CONTEXT_LOGGER_TARGET, "Start listening to events");
        if let Err(e) = self.start_scan().await {
            log::error!(target: &CONTEXT_LOGGER_TARGET, "Could not start scanning {:?}", e);
            return Err(e);
        }
        self.forwarding.store(true, Ordering::SeqCst);
        Ok(())
    }

    pub async fn stop_event_listener(&self) {
        self.forwarding.store(false, Ordering::SeqCst);
        if let Err(e) = self.stop_scan().await {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Could not stop scanning: {e}");
        }
    }

    /**
     * The adapter's reports that the peripheral `id` disconnected, for its link supervisor.
     * Reports missed because the reader fell behind count as one.
     */
    pub fn link_drops(&self, id: PeripheralId) -> LinkDrops {
        drops_of(self.link_drops.subscribe(), id)
    }

    /**
     * Sets `status` to the adapter's state, and starts the task that reads the adapter's
     * events until the next call. It keeps `status` up to date: from the adapter's events, and
     * by reading the state again every `REFRESH_INTERVAL` for changes without one (an
     * unplugged adapter). The adapter stops scanning when Bluetooth is switched off, so when it
     * comes back on, the task starts the scan again if discovery or `get_devices` still scans.
     * Without the adapter's event stream the state would go stale, and a stale `Off` would
     * block every command, so the status is `Unknown` then, and the listeners' channels close
     * (discovery stops) until the task gets the events again, `EVENTS_RETRY_INTERVAL` later.
     */
    pub async fn follow_events(&self, status: watch::Sender<BluetoothStatus>) {
        let token = CancellationToken::new();
        let previous = std::mem::replace(&mut *self.events_token.write().await, token.clone());
        previous.cancel();

        let events = self.subscribe(&status).await;
        tokio::spawn(self.clone().run_events(events, status, token));
    }

    /**
     * The adapter's events, and `status` set to its state. None, and `Unknown`, if the events
     * can't be had.
     */
    async fn subscribe(&self, status: &watch::Sender<BluetoothStatus>) -> Option<CentralEvents> {
        // Subscribe before reading the state, so a change in between isn't lost.
        let events = match time::timeout(SCAN_TIMEOUT, self.central.events()).await {
            Ok(Ok(events)) => events,
            Ok(Err(e)) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Can't follow the adapter's events: {e}");
                status.send_replace(BluetoothStatus::Unknown);
                return None;
            }
            Err(_) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Can't follow the adapter's events: getting them timed out");
                status.send_replace(BluetoothStatus::Unknown);
                return None;
            }
        };
        let current = self.current_status().await;
        log::info!(target: &CONTEXT_LOGGER_TARGET, "Bluetooth is {current:?}");
        status.send_replace(current);
        Some(events)
    }

    /**
     * Reads `events` until they end, then gets them again after `EVENTS_RETRY_INTERVAL`, until
     * `token` is cancelled.
     */
    async fn run_events(
        self,
        mut events: Option<CentralEvents>,
        status: watch::Sender<BluetoothStatus>,
        token: CancellationToken,
    ) {
        loop {
            if let Some(events) = events.take() {
                let (states, state_updates) = unbounded();
                let follow = follow_adapter_state(
                    state_updates,
                    &status,
                    &token,
                    || self.current_status(),
                    || self.scan_again(),
                );
                tokio::join!(follow, self.dispatch(events, states, &token));
                if token.is_cancelled() {
                    return;
                }
                // Discovery gets nothing more: its channel closes, and it stops.
                self.listeners.lock().await.clear();
            }
            tokio::select! {
                _ = token.cancelled() => return,
                _ = time::sleep(EVENTS_RETRY_INTERVAL) => {}
            }
            events = self.subscribe(&status).await;
        }
    }

    /**
     * Hands each event to whoever needs it, until the events end or `token` is cancelled: the
     * state (on Android the platform's, which btleplug doesn't report there) to `states`, a
     * disconnect to `link_drops`, and a sighting, while discovery listens,
     * to the listeners. Dropping `states` at the end tells the state's follower.
     */
    async fn dispatch(
        &self,
        mut events: CentralEvents,
        states: UnboundedSender<BluetoothStatus>,
        token: &CancellationToken,
    ) {
        let mut sightings = Sightings::default();
        let mut platform_statuses = platform_status_changes();
        loop {
            let event = tokio::select! {
                _ = token.cancelled() => return,
                Some(status) = platform_statuses.next() => {
                    let _ = states.unbounded_send(status);
                    continue;
                }
                event = events.next() => event,
            };
            let Some(event) = event else {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "The adapter's events ended");
                return;
            };
            match event {
                #[cfg(not(target_os = "android"))]
                CentralEvent::StateUpdate(state) => {
                    // Only fails once the follower is gone, which ends this too.
                    let _ = states.unbounded_send(status_of(state));
                }
                CentralEvent::DeviceDisconnected(id) => {
                    log::debug!(target: &CONTEXT_LOGGER_TARGET, "{id} disconnected");
                    // Nobody listening is fine.
                    let _ = self.link_drops.send(id);
                }
                event => {
                    if let Some(id) = sighting(event) {
                        self.advertised
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .seen(&id, Instant::now());
                        self.forward_sighting(id, &mut sightings).await;
                    }
                }
            }
        }
    }

    /**
     * Passes the device seen to the listeners while discovery listens, unless it was looked
     * up within `SIGHTING_INTERVAL`. Never waits for a slow listener: that would stall every
     * event, the disconnects among them.
     */
    async fn forward_sighting(&self, id: PeripheralId, sightings: &mut Sightings<PeripheralId>) {
        if !self.forwarding.load(Ordering::SeqCst) || !sightings.look_up(&id, Instant::now()) {
            return;
        }
        let Some(info) = sighted_device(&self.central, id).await else {
            return;
        };
        let listeners: Vec<Sender<DeviceInfo>> =
            self.listeners.lock().await.values().cloned().collect();
        for listener in listeners {
            if let Err(e) = listener.try_send(info.clone()) {
                log::debug!(target: &CONTEXT_LOGGER_TARGET, "Dropping device info: {e}");
            }
        }
    }

    /** The adapter's scan, for `ScanState`. */
    async fn start_adapter_scan(&self) -> Result<(), btleplug::Error> {
        cleared(self.central.start_scan(ScanFilter::default()).await)
    }

    /**
     * Pauses the scan until the `ScanPause` is dropped, on Linux only: BlueZ makes no
     * connection while its discovery runs, and connects to a device it knows without it. On the
     * other platforms a connect needs no pause, and some connect only to a device they see
     * advertising, which the startup's reconnect scans for.
     */
    pub(super) async fn pause_scan(&self) -> ScanPause {
        let mut pause = ScanPause {
            context: self.clone(),
            counted: false,
        };
        if !cfg!(target_os = "linux") {
            return pause;
        }
        self.scan
            .pause(&mut pause.counted, || async {
                cleared(self.central.stop_scan().await)
            })
            .await;
        pause
    }

    /**
     * Starts the scan again if it has users, after Bluetooth came back on.
     */
    async fn scan_again(&self) {
        let restarted = self.scan.restart(|| self.start_adapter_scan()).await;
        if let Err(e) = restarted {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Could not scan again after Bluetooth came on: {e}");
        }
    }

    /**
     * The adapter's state now, `Unknown` if asking fails or takes longer than `SCAN_TIMEOUT`.
     * BlueZ reports a failed query as off, so an off is checked with `adapter_info`, which
     * makes the same query but returns its error.
     */
    #[cfg(not(target_os = "android"))]
    async fn current_status(&self) -> BluetoothStatus {
        let state = time::timeout(SCAN_TIMEOUT, async {
            let state = self.central.adapter_state().await?;
            if state == CentralState::PoweredOff {
                self.central.adapter_info().await?;
            }
            Ok::<_, btleplug::Error>(state)
        })
        .await;

        match state {
            Ok(Ok(state)) => status_of(state),
            Ok(Err(e)) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Could not read the adapter's state: {e}");
                BluetoothStatus::Unknown
            }
            Err(_) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Reading the adapter's state timed out");
                BluetoothStatus::Unknown
            }
        }
    }

    /**
     * Android's Bluetooth status now, which btleplug always reports as unknown there.
     */
    #[cfg(target_os = "android")]
    async fn current_status(&self) -> BluetoothStatus {
        match super::android::platform() {
            Ok(platform) => platform.status().await,
            Err(_) => BluetoothStatus::Unknown,
        }
    }
}

/**
 * `result`, with nothing left behind by its failure. On Android btleplug calls Java and returns
 * an exception it throws as an error, but leaves it pending on the thread, and the thread's next
 * call into Java would end the app.
 */
fn cleared<T, E>(result: Result<T, E>) -> Result<T, E> {
    #[cfg(target_os = "android")]
    if result.is_err() {
        super::android::clear_java_exception();
    }
    result
}

/**
 * Android's Bluetooth status each time it changes, which btleplug doesn't report there. Never
 * ends, and elsewhere sends nothing: btleplug's events carry the state.
 */
#[cfg(target_os = "android")]
fn platform_status_changes() -> BoxStream<'static, BluetoothStatus> {
    match super::android::platform() {
        Ok(platform) => platform.changes().chain(futures::stream::pending()).boxed(),
        Err(e) => {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Can't follow the adapter's state: {e}");
            futures::stream::pending().boxed()
        }
    }
}

#[cfg(not(target_os = "android"))]
fn platform_status_changes() -> BoxStream<'static, BluetoothStatus> {
    futures::stream::pending().boxed()
}

/**
 * Connects to a device by its id (`BluetoothDevice::id`) and discovers its services:
 * `DeviceContext` in the app, a fake in tests. Which service the device is used for is the
 * caller's choice (`fiets_ftms::gatt::GattService::find`).
 */
#[async_trait]
pub trait DeviceConnector: Send + Sync {
    type Peripheral: GattPeripheral;

    async fn connect(&self, device_id: &str) -> Result<Self::Peripheral, BluetoothError>;

    /**
     * The adapter's reports that `peripheral` disconnected, for its link supervisor.
     */
    fn link_drops(&self, peripheral: &Self::Peripheral) -> LinkDrops;

    /**
     * The services of a connected device. An error if they couldn't be read, which says nothing
     * about the device.
     */
    async fn discover_services(
        &self,
        peripheral: &Self::Peripheral,
    ) -> Result<BTreeSet<Service>, ConnectionError>;

    /**
     * Whether `device_id` was seen advertising lately, where a connect to a device that isn't
     * there would hold up the scan: the startup's reconnect waits for it then.
     */
    fn advertised_lately(&self, _device_id: &str) -> bool {
        true
    }
}

#[async_trait]
impl DeviceConnector for DeviceContext {
    type Peripheral = BlePeripheral;

    async fn connect(&self, device_id: &str) -> Result<BlePeripheral, BluetoothError> {
        self.try_connect_to_device(device_id).await
    }

    /**
     * On Linux, whether the device advertised within `ADVERTISED_LATELY`: BlueZ connects to a
     * device it knows whether it is there or not, and the scan is paused meanwhile. True
     * elsewhere, where a connect needs no pause.
     */
    fn advertised_lately(&self, device_id: &str) -> bool {
        if !cfg!(target_os = "linux") {
            return true;
        }
        self.advertised
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .lately(|id| id.to_string() == device_id, Instant::now())
    }

    fn link_drops(&self, peripheral: &BlePeripheral) -> LinkDrops {
        DeviceContext::link_drops(self, ApiPeripheral::id(peripheral.inner()))
    }

    async fn discover_services(
        &self,
        peripheral: &BlePeripheral,
    ) -> Result<BTreeSet<Service>, ConnectionError> {
        discover_services(peripheral.inner()).await
    }
}

/**
 * Whether a connect failed only because the device's services weren't known in time: BlueZ's
 * connect (bluez-async's `ServiceDiscoveryTimedOut`, which btleplug passes on as `Other`). The
 * other platforms' connects don't wait for the services.
 */
fn services_still_loading(error: &btleplug::Error) -> bool {
    cfg!(target_os = "linux")
        && matches!(error, btleplug::Error::Other(inner) if inner.to_string() == "Service discovery timed out")
}

/**
 * Whether `peripheral`'s link is up, false if that can't be told within
 * `IS_CONNECTED_TIMEOUT`.
 */
async fn link_is_up(peripheral: &Peripheral) -> bool {
    let connected = async { cleared(ApiPeripheral::is_connected(peripheral).await) };
    matches!(
        time::timeout(IS_CONNECTED_TIMEOUT, connected).await,
        Ok(Ok(true))
    )
}

/**
 * The reports in `drops` about the peripheral `id`. Reports missed because the reader fell
 * behind count as one: this peripheral's may have been among them.
 */
fn drops_of<Id>(drops: broadcast::Receiver<Id>, id: Id) -> LinkDrops
where
    Id: PartialEq + Clone + Send + 'static,
{
    Box::pin(futures::stream::unfold(
        (drops, id),
        |(mut drops, id)| async move {
            loop {
                match drops.recv().await {
                    Ok(dropped) if dropped == id => return Some(((), (drops, id))),
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => return Some(((), (drops, id))),
                    Err(RecvError::Closed) => return None,
                }
            }
        },
    ))
}

/**
 * When each device was last looked up for discovery, so a device is looked up at most once
 * per `SIGHTING_INTERVAL`, however often it advertises.
 */
#[derive(Debug)]
struct Sightings<Id> {
    looked_up: HashMap<Id, Instant>,
}

impl<Id> Default for Sightings<Id> {
    fn default() -> Sightings<Id> {
        Sightings {
            looked_up: HashMap::new(),
        }
    }
}

impl<Id: Eq + Hash + Clone> Sightings<Id> {
    /** Devices remembered at most; then those past their interval are forgotten. */
    const LIMIT: usize = 1024;

    /**
     * Whether to look the device `id` seen at `now` up, and if so, remembers it.
     */
    fn look_up(&mut self, id: &Id, now: Instant) -> bool {
        let recent = |at: &Instant| now.saturating_duration_since(*at) < SIGHTING_INTERVAL;
        if self.looked_up.get(id).is_some_and(recent) {
            return false;
        }
        if self.looked_up.len() >= Self::LIMIT {
            self.looked_up.retain(|_, at| recent(at));
        }
        self.looked_up.insert(id.clone(), now);
        true
    }
}

/**
 * When each device was last seen advertising, for `DeviceConnector::advertised_lately`.
 */
#[derive(Debug)]
struct Advertised<Id> {
    seen: HashMap<Id, Instant>,
}

impl<Id> Default for Advertised<Id> {
    fn default() -> Advertised<Id> {
        Advertised {
            seen: HashMap::new(),
        }
    }
}

impl<Id: Eq + Hash + Clone> Advertised<Id> {
    /** Devices remembered at most; then those not seen lately are forgotten. */
    const LIMIT: usize = 1024;

    /** The device `id` advertised at `now`. */
    fn seen(&mut self, id: &Id, now: Instant) {
        if self.seen.len() >= Self::LIMIT && !self.seen.contains_key(id) {
            self.seen
                .retain(|_, at| now.saturating_duration_since(*at) < ADVERTISED_LATELY);
        }
        self.seen.insert(id.clone(), now);
    }

    /** Whether a device that `is` picks out advertised within `ADVERTISED_LATELY` of `now`. */
    fn lately(&self, is: impl Fn(&Id) -> bool, now: Instant) -> bool {
        self.seen
            .iter()
            .any(|(id, at)| is(id) && now.saturating_duration_since(*at) < ADVERTISED_LATELY)
    }
}

/**
 * The adapter's discovery events, for `DeviceDiscovery`: `DeviceContext` in the app, a fake in
 * tests.
 */
#[async_trait]
pub trait DeviceEventSource: Clone + Send + Sync + 'static {
    type Id: fmt::Debug + Send + 'static;

    /**
     * Gets every device info while listening. Replaces the listener with the same `source`.
     */
    async fn add_listener(&self, source: String, listener: Sender<DeviceInfo<Self::Id>>);
    async fn start_listening(&self) -> Result<(), BluetoothError>;
    async fn stop_listening(&self);
}

#[async_trait]
impl DeviceEventSource for DeviceContext {
    type Id = PeripheralId;

    async fn add_listener(&self, source: String, listener: Sender<DeviceInfo>) {
        self.add_event_listener(source, listener).await;
    }

    async fn start_listening(&self) -> Result<(), BluetoothError> {
        self.start_event_listener().await
    }

    async fn stop_listening(&self) {
        self.stop_event_listener().await;
    }
}

/**
 * A `DeviceContext::pause_scan`, which ends when dropped: also when the connect it is for is
 * cancelled, so the scan can't stay paused. It exists before the pause is counted, so a
 * `pause_scan` cancelled while it stops the scan resumes too. The scan starts again on a task
 * of its own, as drop can't wait.
 */
pub(super) struct ScanPause {
    context: DeviceContext,
    /** Whether `ScanState::pause` counted this pause, which then needs its resume */
    counted: bool,
}

impl Drop for ScanPause {
    fn drop(&mut self) {
        if !self.counted {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let context = self.context.clone();
        runtime.spawn(async move {
            context.scan.resume(|| context.start_adapter_scan()).await;
        });
    }
}

/**
 * Counts the callers that need the adapter to scan, and the connects that need it not to.
 * Discovery and `get_devices` can overlap, and one must not stop the other's scan, so the
 * adapter scans from the first `start` until the last `stop`. A connect pauses it meanwhile
 * (`pause` to `resume`): BlueZ starts a connection only between its discovery's cycles, about
 * every 10 s, which ate most of the connect's time. The lock is held across the adapter call,
 * so starts, stops and pauses can't interleave with it, and the call is bounded by
 * `SCAN_TIMEOUT`.
 */
#[derive(Debug, Default)]
struct ScanState {
    counts: Mutex<ScanCounts>,
}

#[derive(Debug, Default)]
struct ScanCounts {
    users: usize,
    pauses: usize,
}

impl ScanCounts {
    /** Whether the adapter should be scanning. */
    fn scanning(&self) -> bool {
        self.users > 0 && self.pauses == 0
    }
}

impl ScanState {
    /**
     * Adds a user, and starts the scan with `start_scan` if it is the first and no connect has
     * it paused. A failed start adds no user.
     */
    async fn start<Fut, E>(&self, start_scan: impl FnOnce() -> Fut) -> Result<(), BluetoothError>
    where
        Fut: Future<Output = Result<(), E>>,
        E: Display,
    {
        let mut counts = self.counts.lock().await;
        if counts.users == 0 && counts.pauses == 0 {
            start_adapter_scan(start_scan).await?;
        }
        counts.users += 1;
        Ok(())
    }

    /**
     * Starts the scan again with `start_scan` if it has users and isn't paused, for an adapter
     * that stopped scanning on its own. The users stay, even if the start fails.
     */
    async fn restart<Fut, E>(&self, start_scan: impl FnOnce() -> Fut) -> Result<(), BluetoothError>
    where
        Fut: Future<Output = Result<(), E>>,
        E: Display,
    {
        let counts = self.counts.lock().await;
        if !counts.scanning() {
            return Ok(());
        }
        start_adapter_scan(start_scan).await
    }

    /**
     * Removes a user, and stops the scan with `stop_scan` if it was the last and the scan
     * isn't paused (then it is stopped already). The user is removed even if stopping fails,
     * so the next `start` starts the scan again. Does nothing without users.
     */
    async fn stop<Fut, E>(&self, stop_scan: impl FnOnce() -> Fut) -> Result<(), BluetoothError>
    where
        Fut: Future<Output = Result<(), E>>,
        E: Display,
    {
        let mut counts = self.counts.lock().await;
        if counts.users == 0 {
            return Ok(());
        }
        counts.users -= 1;
        if counts.users > 0 || counts.pauses > 0 {
            return Ok(());
        }
        stop_adapter_scan(stop_scan).await
    }

    /**
     * Pauses the scan for a connect: stops it with `stop_scan` if it runs. Counted even if
     * stopping fails, which is only logged: the connect is tried anyway. Each counted `pause`
     * needs one `resume`: `counted` is set as soon as it is counted, before the scan is
     * stopped, so a caller cancelled meanwhile still knows to resume.
     */
    async fn pause<Fut, E>(&self, counted: &mut bool, stop_scan: impl FnOnce() -> Fut)
    where
        Fut: Future<Output = Result<(), E>>,
        E: Display,
    {
        let mut counts = self.counts.lock().await;
        let was_scanning = counts.scanning();
        counts.pauses += 1;
        *counted = true;
        if was_scanning {
            log::debug!(target: &CONTEXT_LOGGER_TARGET, "Pausing the scan for a connect");
            // Logged inside
            let _ = stop_adapter_scan(stop_scan).await;
        }
    }

    /**
     * Ends one `pause`, and starts the scan again with `start_scan` if it was the last and the
     * scan has users. The users stay, even if the start fails, which is only logged. Does
     * nothing without a pause.
     */
    async fn resume<Fut, E>(&self, start_scan: impl FnOnce() -> Fut)
    where
        Fut: Future<Output = Result<(), E>>,
        E: Display,
    {
        let mut counts = self.counts.lock().await;
        if counts.pauses == 0 {
            return;
        }
        counts.pauses -= 1;
        if counts.scanning() {
            // Logged inside
            let _ = start_adapter_scan(start_scan).await;
        }
    }
}

/**
 * Stops the adapter's scan with `stop_scan`, bounded by `SCAN_TIMEOUT`.
 */
async fn stop_adapter_scan<Fut, E>(stop_scan: impl FnOnce() -> Fut) -> Result<(), BluetoothError>
where
    Fut: Future<Output = Result<(), E>>,
    E: Display,
{
    match time::timeout(SCAN_TIMEOUT, stop_scan()).await {
        Ok(Ok(())) => {
            log::debug!(target: &CONTEXT_LOGGER_TARGET, "Central adapter stopped scanning.");
            Ok(())
        }
        Ok(Err(e)) => {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Stopping the scan failed: {e}");
            Err(BluetoothError::StopScanFailed)
        }
        Err(_) => {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Stopping the scan timed out");
            Err(BluetoothError::Timeout)
        }
    }
}

/**
 * Starts the adapter's scan with `start_scan`, bounded by `SCAN_TIMEOUT`.
 */
async fn start_adapter_scan<Fut, E>(start_scan: impl FnOnce() -> Fut) -> Result<(), BluetoothError>
where
    Fut: Future<Output = Result<(), E>>,
    E: Display,
{
    match time::timeout(SCAN_TIMEOUT, start_scan()).await {
        Ok(Ok(())) => {
            log::debug!(target: &CONTEXT_LOGGER_TARGET, "Central adapter started scanning");
            Ok(())
        }
        Ok(Err(e)) => {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Starting the scan failed: {e}");
            Err(BluetoothError::StartScanFailed)
        }
        Err(_) => {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Starting the scan timed out");
            Err(BluetoothError::Timeout)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    #[tokio::test]
    async fn a_peripheral_gets_its_own_drops_only() {
        let (sender, _) = broadcast::channel(8);
        let mut drops = drops_of(sender.subscribe(), 1_u32);

        sender.send(2).unwrap();
        sender.send(1).unwrap();
        drop(sender);

        assert_eq!(drops.next().await, Some(()));
        assert_eq!(
            drops.next().await,
            None,
            "the other's drop and then the end"
        );
    }

    #[tokio::test]
    async fn missed_drops_count_as_one() {
        let (sender, _) = broadcast::channel(2);
        let mut drops = drops_of(sender.subscribe(), 1_u32);

        for other in 2..6 {
            sender.send(other).unwrap();
        }
        drop(sender);

        assert_eq!(drops.next().await, Some(()));
        assert_eq!(drops.next().await, None);
    }

    #[test]
    fn a_device_is_looked_up_once_per_interval() {
        let mut sightings = Sightings::default();
        let start = Instant::now();

        assert!(sightings.look_up(&1, start));
        assert!(!sightings.look_up(&1, start + SIGHTING_INTERVAL / 2));
        assert!(sightings.look_up(&2, start + SIGHTING_INTERVAL / 2));
        assert!(sightings.look_up(&1, start + SIGHTING_INTERVAL));
    }

    #[test]
    fn devices_past_their_interval_are_forgotten_at_the_limit() {
        let mut sightings = Sightings::default();
        let start = Instant::now();
        for id in 0..Sightings::<usize>::LIMIT {
            sightings.look_up(&id, start);
        }

        assert!(sightings.look_up(&usize::MAX, start + SIGHTING_INTERVAL));

        assert_eq!(sightings.looked_up.len(), 1);
    }

    #[tokio::test]
    async fn the_scan_runs_from_the_first_start_to_the_last_stop() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();

        scan.start(|| adapter.start()).await.unwrap();
        scan.start(|| adapter.start()).await.unwrap();
        scan.stop(|| adapter.stop()).await.unwrap();
        assert_eq!(adapter.calls(), (1, 0));

        scan.stop(|| adapter.stop()).await.unwrap();
        assert_eq!(adapter.calls(), (1, 1));
    }

    #[tokio::test]
    async fn a_stop_without_users_does_nothing() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();

        scan.stop(|| adapter.stop()).await.unwrap();

        assert_eq!(adapter.calls(), (0, 0));
    }

    #[tokio::test]
    async fn a_failed_start_adds_no_user() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();

        let failed = scan.start(|| async { Err("adapter off") }).await;
        scan.start(|| adapter.start()).await.unwrap();
        scan.stop(|| adapter.stop()).await.unwrap();

        assert_eq!(failed, Err(BluetoothError::StartScanFailed));
        assert_eq!(adapter.calls(), (1, 1));
    }

    #[tokio::test]
    async fn a_failed_stop_still_removes_the_user() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();
        scan.start(|| adapter.start()).await.unwrap();

        let failed = scan.stop(|| async { Err("adapter off") }).await;
        scan.start(|| adapter.start()).await.unwrap();

        assert_eq!(failed, Err(BluetoothError::StopScanFailed));
        assert_eq!(adapter.calls(), (2, 0));
    }

    #[tokio::test]
    async fn a_restart_without_users_does_nothing() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();

        scan.restart(|| adapter.start()).await.unwrap();

        assert_eq!(adapter.calls(), (0, 0));
    }

    #[tokio::test]
    async fn a_restart_starts_the_scan_again_and_keeps_the_users() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();
        scan.start(|| adapter.start()).await.unwrap();

        scan.restart(|| adapter.start()).await.unwrap();
        scan.stop(|| adapter.stop()).await.unwrap();

        assert_eq!(adapter.calls(), (2, 1));
    }

    #[tokio::test]
    async fn a_failed_restart_keeps_the_users() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();
        scan.start(|| adapter.start()).await.unwrap();

        let failed = scan.restart(|| async { Err("adapter off") }).await;
        scan.stop(|| adapter.stop()).await.unwrap();

        assert_eq!(failed, Err(BluetoothError::StartScanFailed));
        assert_eq!(adapter.calls(), (1, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn a_hanging_start_times_out_and_adds_no_user() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();
        let start = Instant::now();

        let result = scan.start(std::future::pending::<Result<(), &str>>).await;

        assert_eq!(result, Err(BluetoothError::Timeout));
        assert_eq!(start.elapsed(), SCAN_TIMEOUT);
        scan.start(|| adapter.start()).await.unwrap();
        assert_eq!(adapter.calls(), (1, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_waits_for_a_start_in_progress() {
        let scan = Arc::new(ScanState::default());
        let adapter = Arc::new(FakeAdapter::default());
        let starting = tokio::spawn({
            let (scan, adapter) = (scan.clone(), adapter.clone());
            async move {
                scan.start(|| async move {
                    time::sleep(Duration::from_secs(1)).await;
                    adapter.start().await
                })
                .await
            }
        });
        tokio::task::yield_now().await;

        scan.stop(|| adapter.stop()).await.unwrap();

        starting.await.unwrap().unwrap();
        // The stop came after the start, so the scan is off again.
        assert_eq!(adapter.calls(), (1, 1));
    }

    #[tokio::test]
    async fn a_pause_stops_the_scan_until_the_resume() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();
        scan.start(|| adapter.start()).await.unwrap();

        scan.pause(&mut false, || adapter.stop()).await;
        assert_eq!(adapter.calls(), (1, 1));

        scan.resume(|| adapter.start()).await;
        assert_eq!(adapter.calls(), (2, 1));
    }

    #[tokio::test]
    async fn a_pause_without_users_touches_nothing() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();

        scan.pause(&mut false, || adapter.stop()).await;
        scan.resume(|| adapter.start()).await;

        assert_eq!(adapter.calls(), (0, 0));
    }

    #[tokio::test]
    async fn the_scan_stays_paused_until_the_last_resume() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();
        scan.start(|| adapter.start()).await.unwrap();

        scan.pause(&mut false, || adapter.stop()).await;
        scan.pause(&mut false, || adapter.stop()).await;
        scan.resume(|| adapter.start()).await;
        assert_eq!(adapter.calls(), (1, 1));

        scan.resume(|| adapter.start()).await;
        assert_eq!(adapter.calls(), (2, 1));
    }

    #[tokio::test]
    async fn a_start_while_paused_scans_from_the_resume() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();

        scan.pause(&mut false, || adapter.stop()).await;
        scan.start(|| adapter.start()).await.unwrap();
        scan.restart(|| adapter.start()).await.unwrap();
        assert_eq!(adapter.calls(), (0, 0));

        scan.resume(|| adapter.start()).await;
        assert_eq!(adapter.calls(), (1, 0));
    }

    #[tokio::test]
    async fn the_last_stop_while_paused_leaves_it_stopped() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();
        scan.start(|| adapter.start()).await.unwrap();
        scan.pause(&mut false, || adapter.stop()).await;

        scan.stop(|| adapter.stop()).await.unwrap();
        scan.resume(|| adapter.start()).await;

        // Stopped once, by the pause
        assert_eq!(adapter.calls(), (1, 1));
    }

    #[tokio::test]
    async fn a_failed_pause_still_counts() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();
        scan.start(|| adapter.start()).await.unwrap();

        scan.pause(&mut false, || async { Err("adapter off") }).await;
        scan.start(|| adapter.start()).await.unwrap();
        assert_eq!(adapter.calls(), (1, 0));

        scan.resume(|| adapter.start()).await;
        assert_eq!(adapter.calls(), (2, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_cancelled_while_it_stops_the_scan_is_counted() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();
        scan.start(|| adapter.start()).await.unwrap();

        let mut counted = false;
        let pause = scan.pause(&mut counted, || {
            std::future::pending::<Result<(), &'static str>>()
        });
        let cancelled = time::timeout(SCAN_TIMEOUT / 2, pause).await;
        assert!(cancelled.is_err());

        assert!(counted, "the caller knows to resume");
        scan.resume(|| adapter.start()).await;
        assert_eq!(adapter.calls(), (2, 0));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_bluez_s_service_discovery_timeout_is_worth_asking_again() {
        let other = |message: &str| {
            btleplug::Error::Other(Box::new(std::io::Error::other(message.to_owned())))
        };

        assert!(services_still_loading(&other("Service discovery timed out")));
        assert!(!services_still_loading(&other(
            "org.bluez.Error.AuthenticationFailed"
        )));
        assert!(!services_still_loading(&btleplug::Error::NotConnected));
    }

    #[test]
    fn a_device_counts_as_advertising_for_a_while_after_it_was_seen() {
        let mut advertised = Advertised::default();
        let start = Instant::now();

        assert!(!advertised.lately(|id| *id == 1, start));
        advertised.seen(&1, start);
        assert!(advertised.lately(|id| *id == 1, start + ADVERTISED_LATELY / 2));
        assert!(!advertised.lately(|id| *id == 2, start));
        assert!(!advertised.lately(|id| *id == 1, start + ADVERTISED_LATELY));
    }

    #[tokio::test]
    async fn a_resume_without_a_pause_does_nothing() {
        let scan = ScanState::default();
        let adapter = FakeAdapter::default();
        scan.start(|| adapter.start()).await.unwrap();

        scan.resume(|| adapter.start()).await;

        assert_eq!(adapter.calls(), (1, 0));
    }

    /**
     * Counts scan starts and stops, which always succeed.
     */
    #[derive(Debug, Default)]
    struct FakeAdapter {
        starts: AtomicUsize,
        stops: AtomicUsize,
    }

    impl FakeAdapter {
        async fn start(&self) -> Result<(), &'static str> {
            self.starts.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        async fn stop(&self) -> Result<(), &'static str> {
            self.stops.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn calls(&self) -> (usize, usize) {
            (
                self.starts.load(Ordering::SeqCst),
                self.stops.load(Ordering::SeqCst),
            )
        }
    }
}
