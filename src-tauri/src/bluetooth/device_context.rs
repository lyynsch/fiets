use async_trait::async_trait;
use btleplug::api::{
    BDAddr, Central, CentralEvent, CentralState, Manager as _, Peripheral as ApiPeripheral,
    ScanFilter, Service,
};
use btleplug::platform::{Adapter, Manager, Peripheral, PeripheralId};
use futures::StreamExt;
use std::collections::{BTreeSet, HashMap};
use std::fmt::{self, Display};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::Sender;
use tokio::sync::{watch, Mutex, RwLock};
use tokio::time;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use fliets_ftms::connectivity::{ConnectionError, CONNECT_TIMEOUT};
use fliets_ftms::gatt::{discover_services, GattPeripheral};

use super::adapter_state::{follow_adapter_state, status_of, BluetoothStatus};
use super::error::BluetoothError;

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
/** Bounds `disconnect_best_effort`. */
const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/** How long `get_devices` scans before listing what it found. */
const GET_DEVICES_SCAN_TIME: Duration = Duration::from_secs(8);

/**
 * Try creating a device context with a bluetooth manager and the first central adapter.
 * Gives up after `CREATE_TIMEOUT`.
 */
pub async fn try_create_context() -> Result<DeviceContext, BluetoothError> {
    log::debug!(target: &CONTEXT_LOGGER_TARGET, "Creating bluetooth context.");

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
 * The device info for a discovery event, None for other events.
 */
async fn discovered_device(central: &Adapter, event: CentralEvent) -> Option<DeviceInfo> {
    let (CentralEvent::DeviceDiscovered(id) | CentralEvent::ServicesAdvertisement { id, .. }) =
        event
    else {
        return None;
    };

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
 * Clones share the adapter and the scan state.
 */
#[derive(Debug, Clone)]
pub struct DeviceContext {
    // Never read, but kept alive with the adapter: dropping the btleplug Manager might end the
    // platform session, and that isn't verified.
    _manager: Manager,
    // Not locked: btleplug's adapter is a cheap handle and every method takes &self.
    pub central: Adapter,

    scan: Arc<ScanState>,
    service_data_subs: Arc<Mutex<HashMap<String, Sender<DeviceInfo>>>>,
    event_token: Arc<RwLock<CancellationToken>>,
    // Cancels the task `watch_adapter_state` started.
    state_token: Arc<RwLock<CancellationToken>>,
}

impl DeviceContext {
    fn new(manager: Manager, central: Adapter) -> DeviceContext {
        DeviceContext {
            _manager: manager,
            central,
            scan: Arc::new(ScanState::default()),
            service_data_subs: Arc::new(Mutex::new(HashMap::new())),
            event_token: Arc::new(RwLock::new(CancellationToken::new())),
            state_token: Arc::new(RwLock::new(CancellationToken::new())),
        }
    }

    /**
     * Start scanning for devices. Each successful call needs one `stop_scan`: the adapter
     * scans until the last caller stopped (see `ScanState`).
     */
    pub async fn start_scan(&self) -> Result<(), BluetoothError> {
        self.scan
            .start(|| self.central.start_scan(ScanFilter::default()))
            .await
    }

    /**
     * Ends one `start_scan`.
     */
    pub async fn stop_scan(&self) -> Result<(), BluetoothError> {
        self.scan.stop(|| self.central.stop_scan()).await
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
     * Connects to the device whose `PeripheralId` reads `device_id` (`BluetoothDevice::id`).
     * Gives up after `CONNECT_TIMEOUT` and then disconnects, since dropping the connect doesn't
     * cancel the OS connect on every platform.
     */
    pub async fn try_connect_to_device(
        &self,
        device_id: &str,
    ) -> Result<Peripheral, BluetoothError> {
        let devices = self.central.peripherals().await.map_err(|e| {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Getting peripherals failed: {e}");
            BluetoothError::GettingPeripheralsFailed
        })?;
        let Some(p) = devices
            .into_iter()
            .find(|p| ApiPeripheral::id(p).to_string() == device_id)
        else {
            return Err(BluetoothError::DeviceNotFound);
        };

        // GattPeripheral has a connect too.
        match time::timeout(CONNECT_TIMEOUT, ApiPeripheral::connect(&p)).await {
            Ok(Ok(_)) => {
                log::info!(target: &CONTEXT_LOGGER_TARGET, "Connected to device {device_id}");
                Ok(p)
            }
            Ok(Err(e)) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Failed to connect to device {device_id}, reason: {:?}", e);
                Err(BluetoothError::DeviceConnectionFailed(e.to_string()))
            }
            Err(_) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Connecting to device {device_id} timed out");
                disconnect_best_effort(&p).await;
                Err(BluetoothError::ConnectTimeout)
            }
        }
    }

    /**
     * Add a listener for the events received by the DeviceContext
     */
    pub async fn add_event_listener(&self, source: String, listener: Sender<DeviceInfo>) {
        let mut subs = self.service_data_subs.lock().await;
        subs.insert(source, listener);
    }

    /**
     * Starts a thread listening to the CentralEvents of the Adapter
     */
    pub async fn start_event_listener(&self) -> Result<(), BluetoothError> {
        log::debug!(target: &CONTEXT_LOGGER_TARGET, "Start listening to events");

        let token = CancellationToken::new();
        // A listener that is still running would send every event twice.
        let previous = std::mem::replace(&mut *self.event_token.write().await, token.clone());
        previous.cancel();

        let subs = self.service_data_subs.lock().await;
        let consumers: Vec<Sender<DeviceInfo>> = subs.clone().into_values().collect();
        drop(subs);

        let mut events = time::timeout(SCAN_TIMEOUT, self.central.events())
            .await
            .map_err(|_| BluetoothError::Timeout)?
            .map_err(|e| BluetoothError::Unknown(e.to_string()))?;

        if let Err(e) = self.start_scan().await {
            log::error!(target: &CONTEXT_LOGGER_TARGET, "Could not start scanning {:?}", e);
            return Err(e);
        }

        let central = self.central.clone();
        let subs = self.service_data_subs.clone();
        tokio::spawn(async move {
            loop {
                let event = tokio::select! {
                    _ = token.cancelled() => break,
                    event = events.next() => event,
                };
                let Some(event) = event else {
                    // The adapter's stream ended (bluetoothd restarted, say). Its listeners
                    // get nothing more, so their channels close, and discovery stops.
                    log::warn!(target: &CONTEXT_LOGGER_TARGET, "The adapter's events ended");
                    remove_listeners(&mut *subs.lock().await, &consumers);
                    break;
                };

                let Some(info) = discovered_device(&central, event).await else {
                    continue;
                };
                // Never waits for a slow consumer: that would stall all central events.
                for c in consumers.iter() {
                    if let Err(e) = c.try_send(info.clone()) {
                        log::debug!(target: &CONTEXT_LOGGER_TARGET, "Dropping device info: {e}");
                    }
                }
            }
            log::debug!(target: &CONTEXT_LOGGER_TARGET, "Stopped listening for events");
        });

        Ok(())
    }

    pub async fn stop_event_listener(&self) {
        let token = self.event_token.write().await;
        token.cancel();
        drop(token);

        if let Err(e) = self.stop_scan().await {
            log::warn!(target: &CONTEXT_LOGGER_TARGET, "Could not stop scanning: {e}");
        }
    }

    /**
     * Sets `status` to the adapter's state, and starts a task that keeps it up to date until
     * the next call: from the adapter's events, and by reading it again every
     * `REFRESH_INTERVAL` for changes without one (an unplugged adapter). The adapter stops scanning when Bluetooth is switched off, so when it
     * comes back on, the task starts the scan again if discovery or `get_devices` still
     * scans. Without the adapter's event stream the state would go stale, and a stale `Off`
     * would block every command, so the status is `Unknown` then.
     */
    pub async fn watch_adapter_state(&self, status: watch::Sender<BluetoothStatus>) {
        let token = CancellationToken::new();
        let previous = std::mem::replace(&mut *self.state_token.write().await, token.clone());
        previous.cancel();

        // Subscribe before reading the state, so a change in between isn't lost.
        let events = match time::timeout(SCAN_TIMEOUT, self.central.events()).await {
            Ok(Ok(events)) => events,
            Ok(Err(e)) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Can't follow the adapter's state: {e}");
                status.send_replace(BluetoothStatus::Unknown);
                return;
            }
            Err(_) => {
                log::warn!(target: &CONTEXT_LOGGER_TARGET, "Can't follow the adapter's state: getting its events timed out");
                status.send_replace(BluetoothStatus::Unknown);
                return;
            }
        };
        let current = self.current_status().await;
        log::info!(target: &CONTEXT_LOGGER_TARGET, "Bluetooth is {current:?}");
        status.send_replace(current);

        let states = events.filter_map(|event| async move {
            match event {
                CentralEvent::StateUpdate(state) => Some(state),
                _ => None,
            }
        });
        let central = self.central.clone();
        let scan = self.scan.clone();
        let context = self.clone();
        tokio::spawn(async move {
            let refresh = || {
                let context = context.clone();
                async move { context.current_status().await }
            };
            follow_adapter_state(states, &status, &token, refresh, || {
                let central = central.clone();
                let scan = scan.clone();
                async move {
                    let restarted = scan
                        .restart(|| central.start_scan(ScanFilter::default()))
                        .await;
                    if let Err(e) = restarted {
                        log::warn!(target: &CONTEXT_LOGGER_TARGET, "Could not scan again after Bluetooth came on: {e}");
                    }
                }
            })
            .await;
        });
    }

    /**
     * The adapter's state now, `Unknown` if asking fails or takes longer than `SCAN_TIMEOUT`.
     * BlueZ reports a failed query as off, so an off is checked with `adapter_info`, which
     * makes the same query but returns its error.
     */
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
}

/**
 * Connects to a device by its id (`BluetoothDevice::id`) and discovers its services:
 * `DeviceContext` in the app, a fake in tests. Which service the device is used for is the
 * caller's choice (`fliets_ftms::gatt::GattService::find`).
 */
#[async_trait]
pub trait DeviceConnector: Send + Sync {
    type Peripheral: GattPeripheral;

    async fn connect(&self, device_id: &str) -> Result<Self::Peripheral, BluetoothError>;

    /**
     * The services of a connected device. An error if they couldn't be read, which says nothing
     * about the device.
     */
    async fn discover_services(
        &self,
        peripheral: &Self::Peripheral,
    ) -> Result<BTreeSet<Service>, ConnectionError>;
}

#[async_trait]
impl DeviceConnector for DeviceContext {
    type Peripheral = Peripheral;

    async fn connect(&self, device_id: &str) -> Result<Peripheral, BluetoothError> {
        self.try_connect_to_device(device_id).await
    }

    async fn discover_services(
        &self,
        peripheral: &Peripheral,
    ) -> Result<BTreeSet<Service>, ConnectionError> {
        discover_services(peripheral).await
    }
}

/**
 * Removes the listeners in `served` from `subs`, so their channels close once `served` is
 * dropped too. A listener added since (a new channel for the same source) stays.
 */
fn remove_listeners<T>(subs: &mut HashMap<String, Sender<T>>, served: &[Sender<T>]) {
    subs.retain(|_, sub| !served.iter().any(|s| s.same_channel(sub)));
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
 * Counts the callers that need the adapter to scan. Discovery and `get_devices` can overlap,
 * and one must not stop the other's scan, so the adapter scans from the first `start` until
 * the last `stop`. The lock is held across the adapter call, so starts and stops can't
 * interleave with it, and the call is bounded by `SCAN_TIMEOUT`.
 */
#[derive(Debug, Default)]
struct ScanState {
    users: Mutex<usize>,
}

impl ScanState {
    /**
     * Adds a user, and starts the scan with `start_scan` if it is the first. A failed start
     * adds no user.
     */
    async fn start<Fut, E>(&self, start_scan: impl FnOnce() -> Fut) -> Result<(), BluetoothError>
    where
        Fut: Future<Output = Result<(), E>>,
        E: Display,
    {
        let mut users = self.users.lock().await;
        if *users == 0 {
            start_adapter_scan(start_scan).await?;
        }
        *users += 1;
        Ok(())
    }

    /**
     * Starts the scan again with `start_scan` if it has users, for an adapter that stopped
     * scanning on its own. The users stay, even if the start fails.
     */
    async fn restart<Fut, E>(&self, start_scan: impl FnOnce() -> Fut) -> Result<(), BluetoothError>
    where
        Fut: Future<Output = Result<(), E>>,
        E: Display,
    {
        let users = self.users.lock().await;
        if *users == 0 {
            return Ok(());
        }
        start_adapter_scan(start_scan).await
    }

    /**
     * Removes a user, and stops the scan with `stop_scan` if it was the last. The user is
     * removed even if stopping fails, so the next `start` starts the scan again. Does nothing
     * without users.
     */
    async fn stop<Fut, E>(&self, stop_scan: impl FnOnce() -> Fut) -> Result<(), BluetoothError>
    where
        Fut: Future<Output = Result<(), E>>,
        E: Display,
    {
        let mut users = self.users.lock().await;
        if *users == 0 {
            return Ok(());
        }
        *users -= 1;
        if *users > 0 {
            return Ok(());
        }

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
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::sync::mpsc;
    use tokio::time::Instant;

    use super::*;

    #[test]
    fn ended_events_remove_the_listeners_they_served_and_close_their_channels() {
        let (served, served_rx) = mpsc::channel::<u8>(1);
        let (newer, newer_rx) = mpsc::channel::<u8>(1);
        let mut subs = HashMap::from([
            ("discovery".to_string(), served.clone()),
            ("other".to_string(), newer),
        ]);

        remove_listeners(&mut subs, std::slice::from_ref(&served));
        drop(served);

        assert_eq!(subs.keys().collect::<Vec<_>>(), ["other"]);
        assert!(served_rx.is_closed());
        assert!(!newer_rx.is_closed());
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
