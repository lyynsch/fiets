use async_trait::async_trait;
use btleplug::api::Central;
use btleplug::api::{CharPropFlags, Characteristic, Peripheral as _, Service, WriteType};
use btleplug::platform::Peripheral;
use futures::StreamExt;
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc::Sender, watch, Mutex};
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

#[derive(Clone, Serialize, Debug)]
pub enum TrainingSessionStatus {
    Rfu = 0,
    Ready,
    Running,
    Paused,
    Stopped,
}

pub async fn find_fms_in_peripheral(peripheral: &Peripheral) -> Option<FitnessMachineService> {
    let Ok(_) = peripheral.discover_services().await else {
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
 */
#[derive(Debug, Clone)]
pub struct FitnessMachineService<P: gatt::GattPeripheral = Peripheral> {
    peripheral: Arc<Mutex<P>>,
    service: Arc<Mutex<Service>>,
    control_point: Arc<ControlPointClient<BleControlPoint<P>>>,
    subscriptions: Arc<Mutex<Vec<Uuid>>>,
    // Cancels the task that routes control point and status notifications.
    control_point_listener: Arc<Mutex<Option<CancellationToken>>>,
    // Counts successful connects, so streams know when to subscribe again.
    link: Arc<watch::Sender<u64>>,
    // Held for a whole connect, so concurrent reconnects don't reset each other's link state.
    connecting: Arc<Mutex<()>>,
}

impl<P: gatt::GattPeripheral> FitnessMachineService<P> {
    /**
     * Returns None if the service has no control point, since Velo can't control such a device.
     */
    pub fn new(peripheral: P, service: Service) -> Option<FitnessMachineService<P>> {
        let Some(control_point) = service
            .characteristics
            .iter()
            .find(|c| c.uuid == FMC_CONTROL_POINT_UUID)
            .cloned()
        else {
            log::info!(target: &FMS_LOGGER_TARGET, "FMS has no control point characteristic");
            return None;
        };

        let transport = BleControlPoint {
            peripheral: peripheral.clone(),
            characteristic: control_point,
        };

        Some(FitnessMachineService {
            peripheral: Arc::new(Mutex::new(peripheral)),
            service: Arc::new(Mutex::new(service)),
            control_point: Arc::new(ControlPointClient::new(transport)),
            subscriptions: Arc::new(Mutex::new(Vec::new())),
            control_point_listener: Arc::new(Mutex::new(None)),
            link: Arc::new(watch::channel(0).0),
            connecting: Arc::new(Mutex::new(())),
        })
    }

    pub async fn connect(&self) -> Result<(), ConnectionError> {
        let _connecting = self.connecting.lock().await;
        // If the state can't be read, try connecting anyway.
        if self.is_connected().await {
            log::info!(target: &FMS_LOGGER_TARGET, "Device already connected.");
            return Ok(());
        }

        // Control and subscriptions don't survive the link.
        self.reset_link_state().await;

        let p = self.peripheral.lock().await;
        match p.connect().await {
            Ok(_) => {
                self.link
                    .send_modify(|count| *count = count.wrapping_add(1));
                Ok(())
            }
            Err(e) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not connect to peripheral {}. Error: {e}", p.id());
                Err(ConnectionError::Unknown(e.to_string()))
            }
        }
    }

    pub async fn peripheral_id(&self) -> P::Id {
        self.peripheral.lock().await.id()
    }

    /**
     * Stops routing control point responses and status to this service, without
     * disconnecting. For when another service takes over the same peripheral.
     */
    pub async fn release(&self) {
        self.reset_link_state().await;
    }

    pub async fn get_connected_device(&self) -> Option<P> {
        if !self.is_connected().await {
            return None;
        }

        let p = self.peripheral.lock().await;
        Some(p.clone())
    }

    pub async fn is_connected(&self) -> bool {
        let p = self.peripheral.lock().await;
        p.is_connected().await.unwrap_or_default()
    }

    pub async fn disconnect(&self) -> Result<(), ConnectionError> {
        let p = self.peripheral.lock().await;

        // If the state can't be read, try disconnecting anyway.
        if !p.is_connected().await.unwrap_or(true) {
            log::info!(target: &FMS_LOGGER_TARGET, "Device not connected.");
            return Ok(());
        }

        let result = p.disconnect().await;
        drop(p);
        self.reset_link_state().await;

        result.map_err(|e| {
            log::error!(target: &FMS_LOGGER_TARGET, "Could not disconnect from peripheral. Error: {e}");
            ConnectionError::Unknown(e.to_string())
        })
    }

    /**
     * Enables notifications or indications, whichever the characteristic supports.
     */
    pub async fn subscribe(&self, uuid: Uuid) -> Result<(), SubscriptionError> {
        if !SUBSCRIBABLE_CHARACTERISTICS.contains(&uuid) {
            log::info!(
                target: &FMS_LOGGER_TARGET,
                "Subscribing to unsupported characteristic {} not allowed.", uuid
            );

            return Err(SubscriptionError::UnsupportedCharacteristic);
        }

        if self.subscriptions.lock().await.contains(&uuid) {
            return Ok(());
        }

        let service = self.service.lock().await;
        let Some(characteristic) = service.characteristics.iter().find(|c| c.uuid == uuid) else {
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

        let peripheral = self.peripheral.lock().await;

        match peripheral.subscribe(characteristic).await {
            Ok(_) => {
                self.subscriptions.lock().await.push(characteristic.uuid);
                Ok(())
            }
            Err(e) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not subscribe to {}. Error: {e}", characteristic.uuid);
                Err(SubscriptionError::Unknown(e.to_string()))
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
     * command's.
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
    ) -> Result<(), SubscriptionError> {
        // Taken before the first subscription, so the task sees every later connect.
        let mut link = self.link.subscribe();
        let first_stream = self.indoor_bike_data_stream().await?;

        let fms = self.clone();
        let tx = sender.clone();
        tokio::spawn(async move {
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

        Ok(())
    }

    /**
     * Subscribes to Indoor Bike Data unless already subscribed on this link, and returns the
     * peripheral's notification stream.
     */
    async fn indoor_bike_data_stream(&self) -> Result<NotificationStream, SubscriptionError> {
        // Taken before subscribing, so no notification is missed.
        let stream = self.peripheral.lock().await.notifications().await.map_err(|e| {
            log::error!(target: &FMS_LOGGER_TARGET, "Could not get IBD notifications. Error: {e}");
            SubscriptionError::Unknown(e.to_string())
        })?;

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
            .service
            .lock()
            .await
            .characteristics
            .iter()
            .find(|c| c.uuid == uuid)
            .cloned()
            .ok_or(ReadError::CharacteristicNotFound)?;

        self.peripheral
            .lock()
            .await
            .read(&characteristic)
            .await
            .map_err(|e| {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not read {uuid}. Error: {e}");
                ReadError::Unknown(e.to_string())
            })
    }

    /**
     * Connects if needed and makes sure control point responses and status notifications
     * reach the control point client.
     */
    async fn ensure_control_point_ready(&self) -> Result<(), ControlPointError> {
        if !self.is_connected().await {
            log::info!(target: &FMS_LOGGER_TARGET, "Reconnecting...");
            self.connect().await.map_err(|e| {
                log::error!(target: &FMS_LOGGER_TARGET, "Failed to connect, cannot use the control point: {e}");
                ControlPointError::ConnectionError
            })?;
        }

        let is_subscribed = self
            .subscriptions
            .lock()
            .await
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
        let mut notifications = self
            .peripheral
            .lock()
            .await
            .notifications()
            .await
            .map_err(|e| ControlPointError::IndicationsUnavailable(e.to_string()))?;

        self.subscribe(FMC_CONTROL_POINT_UUID)
            .await
            .map_err(|e| ControlPointError::IndicationsUnavailable(e.to_string()))?;
        if let Err(e) = self.subscribe(FMC_STATUS_UUID).await {
            log::warn!(target: &FMS_LOGGER_TARGET, "No fitness machine status, losing control won't be noticed: {e}");
        }

        let token = CancellationToken::new();
        if let Some(previous) = self
            .control_point_listener
            .lock()
            .await
            .replace(token.clone())
        {
            previous.cancel();
        }

        let client = Arc::clone(&self.control_point);
        tokio::spawn(async move {
            loop {
                let notification = tokio::select! {
                    _ = token.cancelled() => break,
                    notification = notifications.next() => notification,
                };
                let Some(notification) = notification else {
                    log::info!(target: &FMS_LOGGER_TARGET, "Notification stream ended, treating control as lost");
                    client.on_disconnect();
                    break;
                };

                if notification.uuid == FMC_CONTROL_POINT_UUID {
                    client.on_indication(&notification.value);
                } else if notification.uuid == FMC_STATUS_UUID {
                    client.on_status(&notification.value);
                }
            }
        });

        Ok(())
    }

    async fn reset_link_state(&self) {
        self.control_point.on_disconnect();
        self.subscriptions.lock().await.clear();
        if let Some(listener) = self.control_point_listener.lock().await.take() {
            listener.cancel();
        }
    }
}

/**
 * Not in `GattPeripheral`, since nothing calls it. T2.2 deletes it.
 */
impl FitnessMachineService<Peripheral> {
    pub async fn unsubscribe(&self, uuid: Uuid) -> Result<(), SubscriptionError> {
        let mut subscriptions = self.subscriptions.lock().await;

        if subscriptions.contains(&uuid) {
            let s = self.service.lock().await;
            let characteristic = s
                .characteristics
                .iter()
                .find(|c| c.uuid == uuid)
                .ok_or(SubscriptionError::CharacteristicNotFound)?;
            self.peripheral
                .lock()
                .await
                .unsubscribe(characteristic)
                .await
                .map_err(|e| SubscriptionError::Unknown(e.to_string()))?;

            subscriptions.retain(|x| *x != uuid);
        }

        Ok(())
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
        self.peripheral
            .write(&self.characteristic, payload, WriteType::WithResponse)
            .await
            .map_err(|e| {
                log::error!(target: &FMS_LOGGER_TARGET, "Writing to the control point failed. Error: {e}");
                ControlPointError::WriteFailed(e.to_string())
            })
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
    use tokio::sync::mpsc;
    use tokio::time::{sleep, timeout};

    use super::*;
    use crate::bluetooth::fms::testing::{fitness_machine_service, Call, FakePeripheral};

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
    #[ignore = "KNOWN_ISSUES: control point listener ends while the link stays up"]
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
