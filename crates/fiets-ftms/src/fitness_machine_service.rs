use async_trait::async_trait;
use btleplug::api::{CharPropFlags, Characteristic, Service, ValueNotification, WriteType};
use btleplug::platform::Peripheral;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::mpsc::{self, error::TrySendError};
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;
use tokio::time;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::connectivity::{ConnectionError, ReadError, SubscriptionError, GATT_TIMEOUT};
use crate::control_point::ControlPointError;

use super::control_point::ControlPointCommand;
use super::control_point_client::{ControlPointClient, ControlPointTransport};
use super::feature::{
    parse_features, parse_supported_power_range, parse_supported_resistance_range,
    FitnessMachineFeatures, SupportedPowerRange, SupportedResistanceRange,
};
// Bounds name the trait by path, so btleplug's methods on `Peripheral` can't become ambiguous.
use super::gatt::{self, GattService, ServiceKind};
use super::gatt_link::{GattLink, SessionHandler};
use super::indoor_bike_data::{parse_indoor_bike_data, IndoorBikeData, IndoorBikeDataAssembler};
use super::link_supervisor::Link;
use super::machine_status::FitnessMachineStatus;
use super::uuids::{
    FITNESS_MACHINE_SERVICE_UUID, FMC_CONTROL_POINT_UUID, FMC_FEATURES_UUID,
    FMC_INDOOR_BIKE_DATA_UUID, FMC_STATUS_UUID, FMC_SUPPORTED_POWER_RANGE_UUID,
    FMC_SUPPORTED_RESISTANCE_RANGE_UUID,
};

/**
 * Characteristics Fiets subscribes to: Indoor Bike Data and Fitness Machine Status notify,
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

static FMS_LOGGER_TARGET: &str = "FMS";

/**
 * The FTMS of a peripheral: btleplug's `Peripheral` in the app, `FakePeripheral` in tests.
 * Clones share the link and the control point client.
 */
#[derive(Debug, Clone)]
pub struct FitnessMachineService<P: gatt::GattPeripheral = Peripheral> {
    characteristics: Arc<Characteristics>,
    control_point: Arc<ControlPointClient<BleControlPoint<P>>>,
    link: GattLink<P, NotificationRouter<P>>,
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
    resistance_range: Option<Characteristic>,
}

/**
 * The service's `SessionHandler`: routes every notification by characteristic, control point
 * indications and status to the control point client, Indoor Bike Data to the Indoor Bike Data
 * task's channel.
 */
#[derive(Debug)]
struct NotificationRouter<P> {
    control_point: Arc<ControlPointClient<BleControlPoint<P>>>,
    // The Indoor Bike Data task's channel, once it asked for one. Dropped when the link is
    // lost, which ends that task's receiver.
    indoor_bike_data: StdMutex<Option<IndoorBikeDataRoute>>,
}

/**
 * Where the Indoor Bike Data of one session goes.
 */
#[derive(Debug)]
struct IndoorBikeDataRoute {
    session: u64,
    sender: mpsc::Sender<Vec<u8>>,
}

impl<P: gatt::GattPeripheral> FitnessMachineService<P> {
    /**
     * Returns None if the service has no control point, since Fiets can't control such a device.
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
            resistance_range: find(FMC_SUPPORTED_RESISTANCE_RANGE_UUID),
        };

        let transport = BleControlPoint {
            peripheral: peripheral.clone(),
            characteristic: control_point,
        };
        let control_point = Arc::new(ControlPointClient::new(transport));
        let router = NotificationRouter {
            control_point: control_point.clone(),
            indoor_bike_data: StdMutex::new(None),
        };

        Some(FitnessMachineService {
            characteristics: Arc::new(characteristics),
            control_point,
            link: GattLink::new(peripheral, router, FMS_LOGGER_TARGET),
        })
    }

    /**
     * Connects unless connected (see `GattLink::connect`).
     */
    pub async fn connect(&self) -> Result<(), ConnectionError> {
        self.link.connect().await
    }

    pub fn peripheral_id(&self) -> P::Id {
        self.link.peripheral().id()
    }

    /**
     * Ends the notification session without disconnecting, and refuses every later connect and
     * command, also through clones. For a trainer that is shut down. Disconnecting still works.
     */
    pub fn close(&self) {
        self.link.close();
    }

    /**
     * The peripheral the service is on, connected or not.
     */
    pub fn peripheral(&self) -> &P {
        self.link.peripheral()
    }

    /**
     * Whether the link has a notification session (see `GattLink::is_link_up`). Cheap, but it
     * notices a lost link late. Use `is_connected` to be sure.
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

    pub async fn disconnect(&self) -> Result<(), ConnectionError> {
        self.link.disconnect().await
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

        self.link.subscribe(characteristic).await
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
     * Reads the Supported Resistance Level Range characteristic. Only present if the trainer
     * supports resistance targets.
     */
    pub async fn read_supported_resistance_range(
        &self,
    ) -> Result<SupportedResistanceRange, ReadError> {
        let data = self.read(FMC_SUPPORTED_RESISTANCE_RANGE_UUID).await?;
        parse_supported_resistance_range(&data).ok_or(ReadError::Malformed(data))
    }

    /**
     * Changes on every new link: a connect, or a link adopted without one (restored by the OS,
     * or a new notification session after the old stream ended). Control and subscriptions
     * don't survive the link, so whatever was set on the trainer has to be set again.
     */
    pub fn link_changes(&self) -> watch::Receiver<u64> {
        self.link.link_changes()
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
     * Whether Fiets has control over the trainer. It is lost on disconnect, after Reset and when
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
     * Subscribes to Indoor Bike Data and passes every complete record to `on_record` until
     * `token` is cancelled. Subscribes again on every new link, since subscriptions and the
     * session don't survive it. Reconnecting is the link supervisor's job
     * (`link_supervisor.rs`, started by `Trainer::setup`) or a control point command's.
     * Returns the task, which ends soon after `token` is cancelled.
     */
    pub async fn get_indoor_bike_data<F: Fn(IndoorBikeData) + Send + Sync + 'static>(
        &self,
        on_record: F,
        token: CancellationToken,
    ) -> Result<JoinHandle<()>, SubscriptionError> {
        // Taken before the first subscription, so the task sees every later link.
        let mut link = self.link_changes();
        let first = self.indoor_bike_data_channel().await?;

        let fms = self.clone();
        let task = tokio::spawn(async move {
            let mut current = Some(first);
            loop {
                if let Some(records) = current.as_mut() {
                    tokio::select! {
                        _ = token.cancelled() => break,
                        _ = forward_indoor_bike_data(records, &on_record) => {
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
        self.link.ensure_session().await?;
        let router = self.link.handler();
        let Some(records) = self
            .link
            .with_session(|session| router.open_indoor_bike_data(session))
        else {
            // Ended in between. The caller tries again after the next link change.
            return Err(ConnectionError::Unknown(String::from("the link was lost")).into());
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

        match time::timeout(GATT_TIMEOUT, self.link.peripheral().read(characteristic)).await {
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
        if self.link.is_closed() {
            return Err(ConnectionError::Closed.into());
        }
        if !self.is_connected().await {
            log::info!(target: &FMS_LOGGER_TARGET, "Reconnecting...");
            self.connect().await.inspect_err(|e| {
                log::error!(target: &FMS_LOGGER_TARGET, "Failed to connect, cannot use the control point: {e}");
            })?;
        }
        self.link.ensure_session().await.map_err(|e| match e {
            SubscriptionError::Connection(e) => ControlPointError::Connection(e),
            e => ControlPointError::IndicationsUnavailable(e.to_string()),
        })?;

        if !self.link.is_subscribed(FMC_CONTROL_POINT_UUID) {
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
}

impl Characteristics {
    fn get(&self, uuid: Uuid) -> Option<&Characteristic> {
        match uuid {
            FMC_CONTROL_POINT_UUID => Some(&self.control_point),
            FMC_INDOOR_BIKE_DATA_UUID => self.indoor_bike_data.as_ref(),
            FMC_STATUS_UUID => self.status.as_ref(),
            FMC_FEATURES_UUID => self.features.as_ref(),
            FMC_SUPPORTED_POWER_RANGE_UUID => self.power_range.as_ref(),
            FMC_SUPPORTED_RESISTANCE_RANGE_UUID => self.resistance_range.as_ref(),
            _ => None,
        }
    }
}

impl<P> NotificationRouter<P> {
    /**
     * A channel for the Indoor Bike Data of `session`, replacing an earlier one. It ends when
     * the link is lost.
     */
    fn open_indoor_bike_data(&self, session: u64) -> mpsc::Receiver<Vec<u8>> {
        let (sender, records) = mpsc::channel(INDOOR_BIKE_DATA_BUFFER);
        *self.indoor_bike_data() = Some(IndoorBikeDataRoute { session, sender });
        records
    }

    fn route_indoor_bike_data(&self, session: u64, value: Vec<u8>) {
        let route = self.indoor_bike_data();
        let Some(route) = route.as_ref().filter(|route| route.session == session) else {
            return;
        };
        if let Err(TrySendError::Full(_)) = route.sender.try_send(value) {
            log::warn!(target: &FMS_LOGGER_TARGET, "Dropping indoor bike data, the consumer is behind");
        }
    }

    fn indoor_bike_data(&self) -> MutexGuard<'_, Option<IndoorBikeDataRoute>> {
        self.indoor_bike_data
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl<P: gatt::GattPeripheral> SessionHandler for NotificationRouter<P> {
    fn on_notification(&self, session: u64, notification: ValueNotification) {
        match notification.uuid {
            FMC_CONTROL_POINT_UUID => self.control_point.on_indication(&notification.value),
            FMC_STATUS_UUID => self.control_point.on_status(&notification.value),
            FMC_INDOOR_BIKE_DATA_UUID => self.route_indoor_bike_data(session, notification.value),
            _ => {}
        }
    }

    /**
     * Control doesn't survive the link, and the Indoor Bike Data task subscribes again.
     */
    fn on_link_lost(&self) {
        self.control_point.on_disconnect();
        *self.indoor_bike_data() = None;
    }
}

/**
 * Sends the Indoor Bike Data records of one session until it ends. Each session starts with an
 * empty assembler, so a split record isn't merged across a link loss (§4.18).
 */
async fn forward_indoor_bike_data<F: Fn(IndoorBikeData)>(
    records: &mut mpsc::Receiver<Vec<u8>>,
    on_record: &F,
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
        if let Some(record) = assembler.push(parsed) {
            on_record(record);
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

impl<P: gatt::GattPeripheral> GattService<P> for FitnessMachineService<P> {
    const UUID: Uuid = FITNESS_MACHINE_SERVICE_UUID;
    const KIND: ServiceKind = ServiceKind::FitnessMachine;

    fn from_service(peripheral: P, service: Service) -> Option<Self> {
        FitnessMachineService::new(peripheral, service)
    }
}

#[async_trait]
impl<P: gatt::GattPeripheral> Link for FitnessMachineService<P> {
    async fn is_connected(&self) -> bool {
        Link::is_connected(&self.link).await
    }

    async fn connect(&self) -> Result<(), ConnectionError> {
        Link::connect(&self.link).await
    }

    /**
     * Adopts a link that came up without `connect`, e.g. restored by the OS (A6).
     */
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
    use futures::future::join_all;
    use tokio::sync::mpsc;
    use tokio::time::{sleep, timeout, Instant};

    use super::*;
    use crate::connectivity::CONNECT_TIMEOUT;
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
            fms.get_indoor_bike_data(into(tx), CancellationToken::new())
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
            fms.get_indoor_bike_data(into(tx), CancellationToken::new())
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
    async fn a_connect_that_times_out_with_the_link_up_keeps_it_for_the_next_one() {
        guard(async {
            let (fms, trainer) = service();
            trainer.set_connect(ConnectBehaviour::HangLinkUp);

            let result = fms.connect().await;

            assert!(matches!(result, Err(ConnectionError::Timeout)));
            assert!(!trainer.calls().contains(&Call::Disconnect));
            assert_eq!(*fms.link_changes().borrow(), 0);

            // The services are known by the next try: it adopts the link without connecting.
            trainer.release_connect();
            fms.connect().await.unwrap();
            assert_eq!(trainer.count(&Call::Connect), 1);
            assert!(fms.is_connected().await);
            assert_eq!(*fms.link_changes().borrow(), 1);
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

            fms.link.on_session_end(old);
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
            fms.get_indoor_bike_data(into(tx), CancellationToken::new())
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
            fms.get_indoor_bike_data(into(tx), CancellationToken::new())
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
            assert!(!fms.link.has_subscriptions());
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
        fms.link.session_id().unwrap()
    }

    async fn until(condition: impl Fn() -> bool) {
        while !condition() {
            sleep(Duration::from_millis(10)).await;
        }
    }

    /**
     * Sends each record to `tx`, which must have room for it.
     */
    fn into(tx: mpsc::Sender<IndoorBikeData>) -> impl Fn(IndoorBikeData) + Send + Sync {
        move |data| tx.try_send(data).unwrap()
    }

    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(60), test)
            .await
            .expect("deadlock or hang");
    }
}
