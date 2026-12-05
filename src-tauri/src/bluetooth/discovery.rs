use std::fmt;
use std::sync::Arc;

use btleplug::platform::PeripheralId;
use fliets_ftms::advertisement::{advertises_heart_rate_service, advertises_indoor_bike};
use tokio::sync::mpsc::{channel, Sender};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::bluetooth::device_context::{DeviceContext, DeviceEventSource, DeviceInfo};
use crate::bluetooth::error::BluetoothError;

static LOGGER_TARGET: &str = "Discovery";

/**
 * Discovery: passes on the devices Fliets can use among those `events` reports, FTMS indoor bikes
 * and heart rate monitors (see `DiscoveredDevice::classify`).
 */
#[derive(Debug)]
pub struct DeviceDiscovery<E: DeviceEventSource = DeviceContext> {
    events: E,
    // Set while discovery runs. Held for the whole start and stop, so a stop waits for a start
    // in progress instead of finding no token and leaving the scan on.
    token: Arc<Mutex<Option<CancellationToken>>>,
    // The running discovery's handler, told when it stops. Locked after `token`.
    handler: Arc<Mutex<Option<Sender<DiscoveryEvent<E::Id>>>>>,
}

/**
 * What Fliets can use a discovered device as, by what it advertises.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    /** An FTMS indoor bike */
    Trainer,
    /** A device with the Heart Rate Service */
    HeartRateMonitor,
}

/** For messages: "trainer", "heart rate monitor". */
impl fmt::Display for DeviceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DeviceKind::Trainer => "trainer",
            DeviceKind::HeartRateMonitor => "heart rate monitor",
        })
    }
}

// By hand: derive would require `E::Id: Clone`, but clones share the state.
impl<E: DeviceEventSource> Clone for DeviceDiscovery<E> {
    fn clone(&self) -> Self {
        DeviceDiscovery {
            events: self.events.clone(),
            token: self.token.clone(),
            handler: self.handler.clone(),
        }
    }
}

/**
 * What discovery tells its handler.
 */
#[derive(Debug, Clone, PartialEq)]
pub enum DiscoveryEvent<Id = PeripheralId> {
    /** A device Fliets can use was seen advertising, for the first time or again */
    Seen(DiscoveredDevice<Id>),
    /**
     * Discovery stopped: devices in range aren't seen any more until it starts again, which
     * the next `Seen` shows
     */
    Stopped,
}

/**
 * A device Fliets can use, and what as.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct DiscoveredDevice<Id = PeripheralId> {
    pub kind: DeviceKind,
    pub info: DeviceInfo<Id>,
}

impl<E: DeviceEventSource> DeviceDiscovery<E> {
    pub fn new(events: E) -> DeviceDiscovery<E> {
        DeviceDiscovery {
            events,
            token: Arc::new(Mutex::new(None)),
            handler: Arc::new(Mutex::new(None)),
        }
    }

    pub async fn start(
        &self,
        device_event_handler: Sender<DiscoveryEvent<E::Id>>,
    ) -> Result<(), BluetoothError> {
        // Held until discovery runs. Starting is short: the event stream and starting the scan,
        // each bounded by `DeviceContext`.
        let mut token_opt = self.token.lock().await;
        if token_opt.is_some() {
            log::debug!(target: &LOGGER_TARGET, "Token already set, already scanning");
            return Ok(());
        }
        log::debug!(target: &LOGGER_TARGET, "Got token");

        let token = CancellationToken::new();

        let (tx, mut rx) = channel::<DeviceInfo<E::Id>>(32);
        log::debug!(target: &LOGGER_TARGET, "Created channel");

        self.events
            .add_listener(String::from("discovery"), tx)
            .await;
        log::debug!(target: &LOGGER_TARGET, "Added sender");

        if let Err(e) = self.events.start_listening().await {
            log::debug!(target: &LOGGER_TARGET, "Failed to start discovery. {:?}", e);
            return Err(e);
        }
        *token_opt = Some(token.clone());
        *self.handler.lock().await = Some(device_event_handler.clone());

        let t = token.child_token();
        let (running, events, handler) = (
            self.token.clone(),
            self.events.clone(),
            self.handler.clone(),
        );
        tokio::spawn(async move {
            loop {
                let device_info = tokio::select! {
                    _ = t.cancelled() => break,
                    device_info = rx.recv() => device_info,
                };
                let Some(device_info) = device_info else {
                    // The events ended without a stop: stop, so the next start begins anew
                    // instead of finding the token and doing nothing.
                    log::warn!(target: &LOGGER_TARGET, "The device events ended, stopping discovery");
                    stop_ended(&running, &token, &events, &handler).await;
                    break;
                };
                log::debug!(target: &LOGGER_TARGET, "Got device info {:?}", device_info);

                if let Some(device) = DiscoveredDevice::classify(device_info) {
                    log::info!(target: &LOGGER_TARGET, "Found {:?} {:?}", device.kind, device.info.id);
                    if let Err(e) = device_event_handler.try_send(DiscoveryEvent::Seen(device)) {
                        log::warn!(target: &LOGGER_TARGET, "Dropping device info: {e}");
                    }
                }
            }
            log::debug!(target: &LOGGER_TARGET, "Scanning was cancelled");
        });

        Ok(())
    }

    pub async fn stop(&self) {
        log::debug!(target: &LOGGER_TARGET, "Cancelling discovery");

        // Waits for a start in progress.
        let mut token_opt = self.token.lock().await;
        let Some(token) = token_opt.take() else {
            log::debug!(target: &LOGGER_TARGET, "Cannot cancel, no token is set");
            return;
        };
        token.cancel();

        self.events.stop_listening().await;
        tell_stopped(&self.handler).await;
    }
}

/**
 * Tells the handler of the last start that discovery stopped. Never waits for it.
 */
async fn tell_stopped<Id>(handler: &Mutex<Option<Sender<DiscoveryEvent<Id>>>>) {
    let Some(handler) = handler.lock().await.take() else {
        return;
    };
    if let Err(e) = handler.try_send(DiscoveryEvent::Stopped) {
        log::warn!(target: &LOGGER_TARGET, "Could not tell that discovery stopped: {e}");
    }
}

/**
 * Stops the discovery `token` belongs to, after its events ended, unless a `stop` did already.
 */
async fn stop_ended<E: DeviceEventSource>(
    running: &Mutex<Option<CancellationToken>>,
    token: &CancellationToken,
    events: &E,
    handler: &Mutex<Option<Sender<DiscoveryEvent<E::Id>>>>,
) {
    let mut running = running.lock().await;
    // Not cancelled: still the running discovery's token, since a start never replaces it.
    if token.is_cancelled() {
        return;
    }
    token.cancel();
    running.take();
    events.stop_listening().await;
    tell_stopped(handler).await;
}

/**
 * The indoor bikes and heart rate monitors among the devices `device_context` finds in a short
 * scan, by the same rule as discovery.
 */
pub async fn find_usable_devices(
    device_context: &DeviceContext,
) -> Result<Vec<DiscoveredDevice>, BluetoothError> {
    let devices = device_context.find_devices().await?;
    Ok(devices
        .into_iter()
        .filter_map(DiscoveredDevice::classify)
        .collect())
}

impl<Id> DiscoveredDevice<Id> {
    /**
     * The device with what it can be used as, None if neither. A device advertising the FTMS as
     * an indoor bike (see `advertises_indoor_bike`) is a trainer, also if it has the Heart Rate
     * Service too.
     */
    pub fn classify(info: DeviceInfo<Id>) -> Option<DiscoveredDevice<Id>> {
        let kind = if advertises_indoor_bike(&info.service_data, &info.services) {
            DeviceKind::Trainer
        } else if advertises_heart_rate_service(&info.services) {
            DeviceKind::HeartRateMonitor
        } else {
            return None;
        };
        Some(DiscoveredDevice { kind, info })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::Duration;

    use btleplug::api::BDAddr;
    use fliets_ftms::uuids::{FITNESS_MACHINE_SERVICE_UUID, HEART_RATE_SERVICE_UUID};
    use tokio::sync::mpsc;
    use tokio::time::{sleep, timeout};

    use super::*;
    use crate::bluetooth::testing::{FakeDeviceEvents, StartBehaviour};

    /** FTMS service data (§3.1): available, and the machine type bit. */
    const INDOOR_BIKE: [u8; 3] = [0x01, 0x20, 0x00];
    const TREADMILL: [u8; 3] = [0x01, 0x01, 0x00];

    #[tokio::test(start_paused = true)]
    async fn only_indoor_bikes_reach_the_handler() {
        guard(async {
            let (discovery, events) = discovery();
            let (handler, mut found) = mpsc::channel(8);
            discovery.start(handler).await.unwrap();

            events.advertise(advertising(1, TREADMILL));
            events.advertise(advertising(2, INDOOR_BIKE));

            // The treadmill came first.
            assert_eq!(seen(&mut found).await, 2);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn heart_rate_monitors_reach_the_handler_too() {
        guard(async {
            let (discovery, events) = discovery();
            let (handler, mut found) = mpsc::channel(8);
            discovery.start(handler).await.unwrap();

            events.advertise(advertising_services(1, vec![]));
            events.advertise(advertising_services(2, vec![HEART_RATE_SERVICE_UUID]));

            assert_eq!(seen(&mut found).await, 2);
        })
        .await;
    }

    #[test]
    fn an_indoor_bike_with_a_heart_rate_service_is_a_trainer() {
        let mut bike = advertising(1, INDOOR_BIKE);
        bike.services.push(HEART_RATE_SERVICE_UUID);

        let kind = |info| DiscoveredDevice::classify(info).map(|device| device.kind);
        assert_eq!(kind(bike), Some(DeviceKind::Trainer));
        assert_eq!(kind(advertising(2, TREADMILL)), None);
        assert_eq!(
            kind(advertising_services(3, vec![HEART_RATE_SERVICE_UUID])),
            Some(DeviceKind::HeartRateMonitor)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_handler_drops_infos_without_blocking() {
        guard(async {
            let (discovery, events) = discovery();
            let (handler, mut found) = mpsc::channel(1);
            discovery.start(handler).await.unwrap();

            events.advertise(advertising(1, INDOOR_BIKE));
            events.advertise(advertising(2, INDOOR_BIKE));
            sleep(Duration::from_millis(10)).await;
            assert_eq!(seen(&mut found).await, 1);
            events.advertise(advertising(3, INDOOR_BIKE));

            assert_eq!(seen(&mut found).await, 3);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_second_start_keeps_the_running_discovery() {
        guard(async {
            let (discovery, events) = discovery();
            discovery.start(mpsc::channel(8).0).await.unwrap();

            let second = discovery.start(mpsc::channel(8).0).await;

            assert_eq!(second, Ok(()));
            assert_eq!(events.starts(), 1);
            assert!(!events.listener_closed());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_start_returns_the_error_and_the_next_start_tries_again() {
        guard(async {
            let (discovery, events) = discovery();
            events.set_start(StartBehaviour::Fail);
            let first = discovery.start(mpsc::channel(8).0).await;
            events.set_start(StartBehaviour::Succeed);

            let second = discovery.start(mpsc::channel(8).0).await;

            assert_eq!(first, Err(BluetoothError::Timeout));
            assert_eq!(second, Ok(()));
            assert_eq!(events.starts(), 2);
            assert!(events.is_listening());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_ends_forwarding_and_stops_listening_once() {
        guard(async {
            let (discovery, events) = discovery();
            discovery.start(mpsc::channel(8).0).await.unwrap();

            discovery.stop().await;
            discovery.stop().await;

            until(|| events.listener_closed()).await;
            assert_eq!(events.stops(), 1);
            assert!(!events.is_listening());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_handler_is_told_when_discovery_stops_or_its_events_end() {
        guard(async {
            let (discovery, events) = discovery();
            let (handler, mut found) = mpsc::channel(8);
            discovery.start(handler.clone()).await.unwrap();
            discovery.stop().await;
            assert_eq!(found.recv().await, Some(DiscoveryEvent::Stopped));

            discovery.start(handler).await.unwrap();
            events.end_events();

            assert_eq!(found.recv().await, Some(DiscoveryEvent::Stopped));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_without_running_discovery_does_nothing() {
        guard(async {
            let (discovery, events) = discovery();
            discovery.stop().await;
            events.set_start(StartBehaviour::Fail);
            let _ = discovery.start(mpsc::channel(8).0).await;

            discovery.stop().await;

            assert_eq!(events.stops(), 0);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_during_a_start_waits_for_it_and_then_stops() {
        guard(async {
            let (discovery, events) = discovery();
            events.set_start(StartBehaviour::Hang);
            let start = discovery.start(mpsc::channel(8).0);
            let stop_while_starting = async {
                until(|| events.starts() == 1).await;
                let release = async {
                    sleep(Duration::from_millis(10)).await;
                    events.release_start();
                };
                tokio::join!(discovery.stop(), release);
            };

            let (started, ()) = tokio::join!(start, stop_while_starting);

            assert_eq!(started, Ok(()));
            assert_eq!(events.stops(), 1);
            assert!(!events.is_listening());
            until(|| events.listener_closed()).await;
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn discovery_whose_events_ended_stops_and_starts_again() {
        guard(async {
            let (discovery, events) = discovery();
            let (handler, mut found) = mpsc::channel(8);
            discovery.start(handler.clone()).await.unwrap();

            events.end_events();
            until(|| events.stops() == 1).await;
            discovery.start(handler).await.unwrap();
            events.advertise(advertising(1, INDOOR_BIKE));

            assert_eq!(seen(&mut found).await, 1);
            assert_eq!(events.starts(), 2);
            discovery.stop().await;
            assert_eq!(events.stops(), 2, "one stop for each start");
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn discovery_starts_again_after_a_stop() {
        guard(async {
            let (discovery, events) = discovery();
            let (handler, mut found) = mpsc::channel(8);
            discovery.start(handler.clone()).await.unwrap();
            discovery.stop().await;

            discovery.start(handler).await.unwrap();
            events.advertise(advertising(1, INDOOR_BIKE));

            assert_eq!(seen(&mut found).await, 1);
            assert_eq!(events.starts(), 2);
        })
        .await;
    }

    fn discovery() -> (DeviceDiscovery<FakeDeviceEvents>, FakeDeviceEvents) {
        let events = FakeDeviceEvents::new();
        (DeviceDiscovery::new(events.clone()), events)
    }

    fn advertising(id: u32, fms_service_data: [u8; 3]) -> DeviceInfo<u32> {
        DeviceInfo {
            id,
            name: Some(format!("Device {id}")),
            address: BDAddr::default(),
            services: vec![FITNESS_MACHINE_SERVICE_UUID],
            service_data: HashMap::from([(
                FITNESS_MACHINE_SERVICE_UUID,
                fms_service_data.to_vec(),
            )]),
        }
    }

    /**
     * A device that advertises `services` and no service data.
     */
    fn advertising_services(id: u32, services: Vec<uuid::Uuid>) -> DeviceInfo<u32> {
        DeviceInfo {
            id,
            name: Some(format!("Device {id}")),
            address: BDAddr::default(),
            services,
            service_data: HashMap::new(),
        }
    }

    /**
     * The id of the next device seen, skipping that discovery stopped.
     */
    async fn seen(found: &mut mpsc::Receiver<DiscoveryEvent<u32>>) -> u32 {
        loop {
            match found.recv().await.unwrap() {
                DiscoveryEvent::Seen(device) => return device.info.id,
                DiscoveryEvent::Stopped => {}
            }
        }
    }

    async fn until(condition: impl Fn() -> bool) {
        while !condition() {
            sleep(Duration::from_millis(10)).await;
        }
    }

    /**
     * Fails a test that deadlocks instead of hanging the suite.
     */
    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(60), test)
            .await
            .expect("deadlock or hang");
    }
}
