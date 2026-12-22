use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};

use fiets_ftms::{
    connectivity::SubscriptionError,
    gatt::GattPeripheral,
    heart_rate::HeartRateMeasurement,
    heart_rate_service::HeartRateService,
    link_supervisor::{supervise_link, LinkDrops},
};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::bluetooth::peripheral::BlePeripheral;
use super::{
    connected_devices::ConnectedDevice,
    measurement::{heart_rate_measurement, Measurements},
    tasks::stop_tasks,
};

const LOGGER_TARGET: &str = "HeartRateMonitor";

/**
 * The heart rate monitor in use, beside the trainer and independent of it: connecting,
 * replacing or disconnecting the trainer, and starting or stopping a workout, leave it
 * connected. It is set up and replaced as a whole (in a `Slot<HeartRateMonitor>`).
 */
#[derive(Debug, Clone)]
pub struct HeartRateMonitor<P: GattPeripheral = BlePeripheral> {
    hrs: HeartRateService<P>,
    // Stops the monitor's tasks.
    token: CancellationToken,
    // None once `shutdown` took them.
    tasks: Arc<StdMutex<Option<MonitorTasks>>>,
}

/**
 * The handles of the monitor's tasks, which `shutdown` takes and awaits.
 */
#[derive(Debug)]
struct MonitorTasks {
    /** Reconnects whenever the link drops */
    supervisor: JoinHandle<()>,
    /** Publishes each measurement */
    forwarder: JoinHandle<()>,
}

impl<P: GattPeripheral> HeartRateMonitor<P> {
    /**
     * Connects if needed, subscribes to the heart rate, publishes every measurement to
     * `measurements`,
     * and starts reconnecting automatically whenever the link drops, which a check finds or
     * `drops` reports (until `shutdown`). If the
     * first connect or subscribe fails, the HRS is closed and the error returned.
     * Disconnecting is the caller's job then.
     */
    pub async fn setup(
        hrs: HeartRateService<P>,
        drops: LinkDrops,
        measurements: Measurements,
    ) -> Result<HeartRateMonitor<P>, SubscriptionError> {
        // Taken before subscribing, so the first measurement isn't missed.
        let received = hrs.measurements();
        let subscribed = async {
            hrs.connect().await?;
            hrs.ensure_session().await
        };
        if let Err(e) = subscribed.await {
            log::warn!(target: &LOGGER_TARGET, "Could not subscribe to the heart rate: {e}");
            hrs.close();
            return Err(e);
        }

        let token = CancellationToken::new();
        let supervisor = tokio::spawn(supervise_link(hrs.clone(), drops, token.child_token()));
        let forwarder = tokio::spawn(forward_measurements(
            received,
            measurements,
            token.child_token(),
        ));

        log::debug!(target: &LOGGER_TARGET, "Heart rate monitor set up.");
        Ok(HeartRateMonitor {
            hrs,
            token,
            tasks: Arc::new(StdMutex::new(Some(MonitorTasks {
                supervisor,
                forwarder,
            }))),
        })
    }

    pub fn peripheral_id(&self) -> P::Id {
        self.hrs.peripheral_id()
    }

    /**
     * The monitor's peripheral, connected or not (`ConnectedDevice::is_link_up` tells).
     */
    pub fn peripheral(&self) -> &P {
        self.hrs.peripheral()
    }

    /**
     * Stops the monitor's tasks, waits for them (at most `TASK_STOP_TIMEOUT`), closes the HRS
     * and disconnects unless `disconnect` is false (another monitor uses the peripheral now).
     * Afterwards nothing connects through this monitor, also through clones taken earlier.
     */
    pub async fn shutdown(&self, disconnect: bool) {
        // Stopped first, or the supervisor would reconnect right after the disconnect.
        self.token.cancel();
        let tasks = self.tasks().take().map(MonitorTasks::into_handles);
        stop_tasks(tasks.into_iter().flatten()).await;

        self.hrs.close();
        if disconnect {
            if let Err(e) = self.hrs.disconnect().await {
                log::warn!(target: &LOGGER_TARGET, "Could not disconnect the heart rate monitor: {e}");
            }
        }
        log::debug!(target: &LOGGER_TARGET, "Heart rate monitor shut down.");
    }

    fn tasks(&self) -> MutexGuard<'_, Option<MonitorTasks>> {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<P: GattPeripheral> ConnectedDevice for HeartRateMonitor<P> {
    type Id = P::Id;

    fn is_connected_to(&self, id: &P::Id) -> bool {
        self.hrs.peripheral_id() == *id && self.hrs.is_link_up()
    }

    fn link_up_changes(&self) -> watch::Receiver<bool> {
        self.hrs.link_up_changes()
    }
}

impl MonitorTasks {
    fn into_handles(self) -> [JoinHandle<()>; 2] {
        [self.supervisor, self.forwarder]
    }
}

/**
 * Publishes every measurement to `measurements` until `token` is cancelled.
 */
async fn forward_measurements(
    mut received: broadcast::Receiver<HeartRateMeasurement>,
    measurements: Measurements,
    token: CancellationToken,
) {
    loop {
        let measurement = tokio::select! {
            _ = token.cancelled() => break,
            measurement = received.recv() => measurement,
        };
        match measurement {
            // Nobody listening is fine.
            Ok(measurement) => {
                let _ = measurements.send(heart_rate_measurement(&measurement));
            }
            Err(RecvError::Lagged(missed)) => {
                log::warn!(target: &LOGGER_TARGET, "Missed {missed} heart rate measurements");
            }
            Err(RecvError::Closed) => break,
        }
    }
    log::debug!(target: &LOGGER_TARGET, "Stopped forwarding the heart rate");
}

#[cfg(test)]
mod tests {
    use fiets_ftms::link_supervisor::no_link_drops;
    use std::time::Duration;

    use fiets_ftms::connectivity::ConnectionError;
    use fiets_ftms::testing::{heart_rate_service, Call, ConnectBehaviour, FakePeripheral};
    use fiets_ftms::uuids::HRC_MEASUREMENT_UUID;
    use fiets_workout::record::Measurement;
    use tokio::time::{sleep, timeout};

    use super::*;

    /** Flags 0 (u8 heart rate), 72 bpm */
    const HEART_RATE_72: [u8; 2] = [0x00, 0x48];

    #[tokio::test(start_paused = true)]
    async fn measurements_are_published_also_after_a_link_loss() {
        guard(async {
            let peripheral = FakePeripheral::new().with_id("fake-hrm");
            let (measurements, mut received) = broadcast::channel(8);
            let monitor = monitor_on(&peripheral, measurements).await.unwrap();

            peripheral.notify(HRC_MEASUREMENT_UUID, &HEART_RATE_72);
            assert_eq!(
                received.recv().await.unwrap(),
                Measurement::HeartRate(Some(72))
            );

            // After the supervisor's first check, which would reconnect right away.
            sleep(Duration::from_millis(10)).await;
            peripheral.drop_link();
            until(|| !monitor.is_connected_to(&"fake-hrm")).await;
            until(|| monitor.is_connected_to(&"fake-hrm")).await;
            peripheral.notify(HRC_MEASUREMENT_UUID, &HEART_RATE_72);

            assert_eq!(
                received.recv().await.unwrap(),
                Measurement::HeartRate(Some(72))
            );
            assert_eq!(peripheral.count(&Call::Connect), 2);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_first_connect_closes_the_service() {
        guard(async {
            let peripheral = FakePeripheral::new().with_id("fake-hrm");
            peripheral.set_connect(ConnectBehaviour::Fail);

            let result = monitor_on(&peripheral, broadcast::channel(8).0).await;

            assert!(
                matches!(
                    result,
                    Err(SubscriptionError::Connection(ConnectionError::Unknown(_)))
                ),
                "{result:?}"
            );
            peripheral.set_connect(ConnectBehaviour::Succeed);
            sleep(Duration::from_secs(10)).await;
            assert_eq!(peripheral.count(&Call::Connect), 1);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_disconnects_and_stops_reconnecting() {
        guard(async {
            let peripheral = FakePeripheral::new().with_id("fake-hrm");
            let monitor = monitor_on(&peripheral, broadcast::channel(8).0)
                .await
                .unwrap();

            monitor.shutdown(true).await;
            sleep(Duration::from_secs(10)).await;

            assert_eq!(peripheral.count(&Call::Disconnect), 1);
            assert_eq!(peripheral.count(&Call::Connect), 1);
            assert!(!monitor.is_connected_to(&"fake-hrm"));
            assert_eq!(peripheral.open_notification_streams(), 0);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_without_disconnect_keeps_the_link() {
        guard(async {
            let peripheral = FakePeripheral::new().with_id("fake-hrm");
            let monitor = monitor_on(&peripheral, broadcast::channel(8).0)
                .await
                .unwrap();

            monitor.shutdown(false).await;

            assert_eq!(peripheral.count(&Call::Disconnect), 0);
            assert!(peripheral.is_connected().await.unwrap());
        })
        .await;
    }

    async fn monitor_on(
        peripheral: &FakePeripheral,
        measurements: Measurements,
    ) -> Result<HeartRateMonitor<FakePeripheral>, SubscriptionError> {
        let hrs = HeartRateService::new(peripheral.clone(), heart_rate_service()).unwrap();
        HeartRateMonitor::setup(hrs, no_link_drops(), measurements).await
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
