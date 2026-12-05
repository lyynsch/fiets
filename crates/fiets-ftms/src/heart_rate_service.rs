use async_trait::async_trait;
use btleplug::api::{CharPropFlags, Characteristic, Service, ValueNotification};
use btleplug::platform::Peripheral;
use tokio::sync::{broadcast, watch};

use uuid::Uuid;

use crate::connectivity::{ConnectionError, SubscriptionError};

// Bounds name the trait by path, like `FitnessMachineService` does.
use super::gatt::{self, GattService, ServiceKind};
use super::gatt_link::{GattLink, SessionHandler};
use super::heart_rate::{parse_heart_rate_measurement, HeartRateMeasurement};
use super::link_supervisor::Link;
use super::uuids::{HEART_RATE_SERVICE_UUID, HRC_MEASUREMENT_UUID};

static LOGGER_TARGET: &str = "HRS";

/**
 * Measurements buffered for each receiver of `measurements` (about 1 a second).
 */
const MEASUREMENT_BUFFER: usize = 16;

/**
 * The Heart Rate Service of a heart rate monitor: btleplug's `Peripheral` in the app,
 * `FakePeripheral` in tests. Every link gets a session that subscribes to Heart Rate
 * Measurement and publishes each measurement (`measurements`). Reconnecting is the link
 * supervisor's job: the service is a `Link`. Clones share the link.
 */
#[derive(Debug, Clone)]
pub struct HeartRateService<P: gatt::GattPeripheral = Peripheral> {
    link: GattLink<P, MeasurementPublisher>,
}

/**
 * The service's `SessionHandler`: subscribes to Heart Rate Measurement on every link and
 * publishes what it notifies.
 */
#[derive(Debug)]
struct MeasurementPublisher {
    measurement: Characteristic,
    measurements: broadcast::Sender<HeartRateMeasurement>,
}

impl<P: gatt::GattPeripheral> HeartRateService<P> {
    /**
     * Returns None if the service has no Heart Rate Measurement that notifies.
     */
    pub fn new(peripheral: P, service: Service) -> Option<HeartRateService<P>> {
        let Some(measurement) = service
            .characteristics
            .into_iter()
            .find(|c| c.uuid == HRC_MEASUREMENT_UUID)
        else {
            log::info!(target: &LOGGER_TARGET, "Heart rate service has no measurement characteristic");
            return None;
        };
        if !measurement.properties.contains(CharPropFlags::NOTIFY) {
            log::info!(target: &LOGGER_TARGET, "Heart rate measurement doesn't notify");
            return None;
        }

        let publisher = MeasurementPublisher {
            measurement,
            measurements: broadcast::channel(MEASUREMENT_BUFFER).0,
        };
        Some(HeartRateService {
            link: GattLink::new(peripheral, publisher, LOGGER_TARGET),
        })
    }

    /**
     * Connects unless connected, and starts the link's session (see `GattLink::connect`).
     */
    pub async fn connect(&self) -> Result<(), ConnectionError> {
        self.link.connect().await
    }

    /**
     * Starts the link's session unless it has one: subscribes to Heart Rate Measurement.
     */
    pub async fn ensure_session(&self) -> Result<(), SubscriptionError> {
        self.link.ensure_session().await
    }

    /**
     * Every measurement of every link from now on, until the service is closed.
     */
    pub fn measurements(&self) -> broadcast::Receiver<HeartRateMeasurement> {
        self.link.handler().measurements.subscribe()
    }

    pub fn peripheral_id(&self) -> P::Id {
        self.link.peripheral().id()
    }

    /**
     * The peripheral the service is on, connected or not.
     */
    pub fn peripheral(&self) -> &P {
        self.link.peripheral()
    }

    /**
     * Whether the link has a session (see `GattLink::is_link_up`). Cheap, but it notices a
     * lost link late. Use `is_connected` to be sure.
     */
    pub fn is_link_up(&self) -> bool {
        self.link.is_link_up()
    }

    /**
     * `is_link_up`, and its changes: when a session starts or ends.
     */
    pub fn link_up_changes(&self) -> watch::Receiver<bool> {
        self.link.link_up_changes()
    }

    /**
     * False if the state can't be read within `IS_CONNECTED_TIMEOUT`.
     */
    pub async fn is_connected(&self) -> bool {
        self.link.is_connected().await
    }

    /**
     * Ends the session without disconnecting, and refuses every later connect, also through
     * clones. For a monitor that is shut down. Disconnecting still works.
     */
    pub fn close(&self) {
        self.link.close();
    }

    pub async fn disconnect(&self) -> Result<(), ConnectionError> {
        self.link.disconnect().await
    }
}

impl SessionHandler for MeasurementPublisher {
    fn subscriptions(&self) -> &[Characteristic] {
        std::slice::from_ref(&self.measurement)
    }

    fn on_notification(&self, _session: u64, notification: ValueNotification) {
        if notification.uuid != HRC_MEASUREMENT_UUID {
            return;
        }
        match parse_heart_rate_measurement(&notification.value) {
            Ok(measurement) => {
                // Fails only without receivers, which then don't miss anything.
                let _ = self.measurements.send(measurement);
            }
            Err(e) => {
                log::warn!(target: &LOGGER_TARGET, "Skipping heart rate measurement: {e}")
            }
        }
    }
}

impl<P: gatt::GattPeripheral> GattService<P> for HeartRateService<P> {
    const UUID: Uuid = HEART_RATE_SERVICE_UUID;
    const KIND: ServiceKind = ServiceKind::HeartRate;

    fn from_service(peripheral: P, service: Service) -> Option<Self> {
        HeartRateService::new(peripheral, service)
    }
}

#[async_trait]
impl<P: gatt::GattPeripheral> Link for HeartRateService<P> {
    async fn is_connected(&self) -> bool {
        Link::is_connected(&self.link).await
    }

    async fn connect(&self) -> Result<(), ConnectionError> {
        Link::connect(&self.link).await
    }

    async fn on_connected(&self) {
        self.link.on_connected().await;
    }

    async fn on_disconnected(&self) {
        self.link.on_disconnected().await;
    }

    async fn on_link_lost(&self) {
        self.link.on_link_lost().await;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::{sleep, timeout};
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::gatt::GattPeripheral as _;
    use crate::link_supervisor::{no_link_drops, supervise_link};
    use crate::testing::{heart_rate_service, Call, ConnectBehaviour, FakePeripheral};

    /** Flags 0 (u8 heart rate), 72 bpm */
    const HEART_RATE_72: [u8; 2] = [0x00, 0x48];

    #[tokio::test(start_paused = true)]
    async fn connecting_subscribes_and_publishes_measurements() {
        guard(async {
            let (hrs, monitor) = service();
            let mut measurements = hrs.measurements();

            hrs.connect().await.unwrap();
            monitor.notify(HRC_MEASUREMENT_UUID, &HEART_RATE_72);

            assert_eq!(
                monitor.calls(),
                vec![
                    Call::Connect,
                    Call::Notifications,
                    Call::Subscribe(HRC_MEASUREMENT_UUID),
                ]
            );
            assert_eq!(measurements.recv().await.unwrap().heart_rate, 72);
            assert!(hrs.is_link_up());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_already_connected_device_is_only_subscribed() {
        guard(async {
            let (hrs, monitor) = service();
            monitor.connect().await.unwrap();

            hrs.connect().await.unwrap();

            assert_eq!(monitor.count(&Call::Connect), 1);
            assert_eq!(monitor.count(&Call::Subscribe(HRC_MEASUREMENT_UUID)), 1);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn malformed_measurements_and_other_characteristics_are_skipped() {
        guard(async {
            let (hrs, monitor) = service();
            let mut measurements = hrs.measurements();
            hrs.connect().await.unwrap();

            monitor.notify(HRC_MEASUREMENT_UUID, &[0x01, 0x48]);
            monitor.notify(HEART_RATE_SERVICE_UUID, &HEART_RATE_72);
            monitor.notify(HRC_MEASUREMENT_UUID, &[0x00, 0x50]);

            assert_eq!(measurements.recv().await.unwrap().heart_rate, 80);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_supervisor_reconnects_and_measurements_flow_again() {
        guard(async {
            let (hrs, monitor) = service();
            let mut measurements = hrs.measurements();
            hrs.connect().await.unwrap();
            let token = CancellationToken::new();
            tokio::spawn(supervise_link(hrs.clone(), no_link_drops(), token.clone()));
            // After the supervisor's first check, which would reconnect right away.
            sleep(Duration::from_millis(10)).await;

            monitor.drop_link();
            until(|| !hrs.is_link_up()).await;
            until(|| monitor.count(&Call::Subscribe(HRC_MEASUREMENT_UUID)) == 2).await;
            monitor.notify(HRC_MEASUREMENT_UUID, &HEART_RATE_72);

            assert_eq!(measurements.recv().await.unwrap().heart_rate, 72);
            assert_eq!(monitor.count(&Call::Connect), 2);
            assert!(hrs.is_link_up());
            token.cancel();
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_supervisor_subscribes_again_when_the_stream_ends_on_a_live_link() {
        guard(async {
            let (hrs, monitor) = service();
            hrs.connect().await.unwrap();
            let token = CancellationToken::new();
            tokio::spawn(supervise_link(hrs.clone(), no_link_drops(), token.clone()));

            monitor.end_streams();

            until(|| monitor.count(&Call::Subscribe(HRC_MEASUREMENT_UUID)) == 2).await;
            assert_eq!(monitor.count(&Call::Connect), 1);
            until(|| hrs.is_link_up()).await;
            token.cancel();
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_reported_drop_subscribes_again_on_a_link_that_came_back_between_checks() {
        guard(async {
            let (hrs, monitor) = service();
            let mut measurements = hrs.measurements();
            hrs.connect().await.unwrap();
            let mut links = hrs.link.link_changes();
            links.borrow_and_update();
            let (drops, reports) = futures::channel::mpsc::unbounded();
            let token = CancellationToken::new();
            tokio::spawn(supervise_link(
                hrs.clone(),
                Box::pin(reports),
                token.clone(),
            ));
            sleep(Duration::from_millis(10)).await;

            monitor.blip_link();
            drops.unbounded_send(()).unwrap();

            until(|| monitor.count(&Call::Subscribe(HRC_MEASUREMENT_UUID)) == 2).await;
            assert!(links.has_changed().unwrap(), "a new link");
            assert_eq!(monitor.count(&Call::Connect), 1, "it was back already");
            until(|| hrs.is_link_up()).await;
            monitor.notify(HRC_MEASUREMENT_UUID, &HEART_RATE_72);
            assert_eq!(measurements.recv().await.unwrap().heart_rate, 72);
            token.cancel();
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_connect_is_returned_without_a_session() {
        guard(async {
            let (hrs, monitor) = service();
            monitor.set_connect(ConnectBehaviour::Fail);

            let result = hrs.connect().await;

            assert!(
                matches!(result, Err(ConnectionError::Unknown(_))),
                "{result:?}"
            );
            assert!(!hrs.is_link_up());
            assert_eq!(monitor.count(&Call::Notifications), 0);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_closed_service_refuses_to_connect_and_ends_its_session() {
        guard(async {
            let (hrs, monitor) = service();
            hrs.connect().await.unwrap();

            hrs.close();

            assert!(!hrs.is_link_up());
            assert!(matches!(hrs.connect().await, Err(ConnectionError::Closed)));
            assert!(matches!(
                hrs.ensure_session().await,
                Err(SubscriptionError::Connection(ConnectionError::Closed))
            ));
            until(|| monitor.open_notification_streams() == 0).await;
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn link_up_changes_follow_the_session() {
        guard(async {
            let (hrs, monitor) = service();
            let mut link_up = hrs.link_up_changes();

            hrs.connect().await.unwrap();
            link_up.changed().await.unwrap();
            assert!(*link_up.borrow_and_update());

            monitor.end_streams();
            link_up.changed().await.unwrap();
            assert!(!*link_up.borrow_and_update());
        })
        .await;
    }

    #[test]
    fn a_service_without_a_notifying_measurement_is_none() {
        let mut service = heart_rate_service();
        service.characteristics = service
            .characteristics
            .into_iter()
            .map(|mut c| {
                c.properties = CharPropFlags::READ;
                c
            })
            .collect();

        assert!(HeartRateService::new(FakePeripheral::new(), service).is_none());
    }

    /**
     * A disconnected heart rate monitor.
     */
    fn service() -> (HeartRateService<FakePeripheral>, FakePeripheral) {
        let monitor = FakePeripheral::new().with_id("fake-hrm");
        let hrs = HeartRateService::new(monitor.clone(), heart_rate_service()).unwrap();
        (hrs, monitor)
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
