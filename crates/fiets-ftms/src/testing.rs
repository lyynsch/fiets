//! Test doubles for the FTMS protocol code. Compiled for tests and the `testing` feature only.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use btleplug::api::{CharPropFlags, Characteristic, Service, ValueNotification, WriteType};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use tokio::sync::{Mutex, Notify};
use tokio_stream::wrappers::UnboundedReceiverStream;
use uuid::Uuid;

use super::control_point::ControlPointError;
use super::control_point_client::{ControlPointClient, ControlPointTransport};
use super::gatt::{GattPeripheral, NotificationStream};
use super::uuids::{
    FITNESS_MACHINE_SERVICE_UUID, FMC_CONTROL_POINT_UUID, FMC_FEATURES_UUID,
    FMC_INDOOR_BIKE_DATA_UUID, FMC_STATUS_UUID, FMC_SUPPORTED_POWER_RANGE_UUID,
    FMC_SUPPORTED_RESISTANCE_RANGE_UUID, HEART_RATE_SERVICE_UUID, HRC_MEASUREMENT_UUID,
};

/**
 * Short, so tests that expect a timeout stay fast.
 */
const TEST_RESPONSE_TIMEOUT: Duration = Duration::from_millis(100);
const INDICATION_DELAY: Duration = Duration::from_millis(1);
/** The id of a `FakePeripheral` that didn't get one with `with_id`. */
const DEFAULT_FAKE_ID: &str = "fake-trainer";

/**
 * A trainer that implements the server side of the Fitness Machine Control Point (§4.16):
 * it checks op codes and parameter sizes, grants and revokes control, rejects writes while a
 * procedure is pending, and answers with response indications after the write returns.
 * `client` is wired to it like the real `FitnessMachineService` wires it to BLE.
 */
pub struct SimulatedTrainer {
    pub client: Arc<ControlPointClient<SimulatedTransport>>,
    state: Arc<Mutex<ServerState>>,
}

pub struct SimulatedTransport {
    state: Arc<Mutex<ServerState>>,
    indications: UnboundedSender<Vec<u8>>,
}

#[derive(Debug)]
struct ServerState {
    writes: Vec<Vec<u8>>,
    controlling_client: bool,
    procedure_pending: bool,
    power_range: (i16, i16),
    silent: bool,
    write_error: bool,
}

impl SimulatedTrainer {
    /**
     * Needs a tokio runtime: indications are delivered by a spawned task.
     */
    pub fn start() -> SimulatedTrainer {
        let state = Arc::new(Mutex::new(ServerState {
            writes: Vec::new(),
            controlling_client: false,
            procedure_pending: false,
            power_range: (0, 2000),
            silent: false,
            write_error: false,
        }));
        let (indications, mut indication_rx) = unbounded_channel::<Vec<u8>>();
        let transport = SimulatedTransport {
            state: Arc::clone(&state),
            indications,
        };
        let client = Arc::new(ControlPointClient::with_timeout(
            transport,
            TEST_RESPONSE_TIMEOUT,
        ));

        let task_client = Arc::clone(&client);
        let task_state = Arc::clone(&state);
        tokio::spawn(async move {
            while let Some(indication) = indication_rx.recv().await {
                tokio::time::sleep(INDICATION_DELAY).await;
                task_state.lock().await.procedure_pending = false;
                task_client.on_indication(&indication);
            }
        });

        SimulatedTrainer { client, state }
    }

    /**
     * Every payload written to the control point, in order.
     */
    pub async fn writes(&self) -> Vec<Vec<u8>> {
        self.state.lock().await.writes.clone()
    }

    /**
     * Accept writes but never indicate a response.
     */
    pub async fn set_silent(&self, silent: bool) {
        self.state.lock().await.silent = silent;
    }

    /**
     * Fail every write at the GATT level.
     */
    pub async fn set_write_error(&self, write_error: bool) {
        self.state.lock().await.write_error = write_error;
    }

    pub async fn set_power_range(&self, min: i16, max: i16) {
        self.state.lock().await.power_range = (min, max);
    }

    /**
     * Another client takes control: the trainer notifies Control Permission Lost (§4.17).
     */
    pub async fn take_control_away(&self) {
        self.state.lock().await.controlling_client = false;
        self.client.on_status(&[0xFF]);
    }

    /**
     * Revoke control without a status notification, e.g. because it was lost.
     */
    pub async fn revoke_control_silently(&self) {
        self.state.lock().await.controlling_client = false;
    }
}

#[async_trait]
impl ControlPointTransport for SimulatedTransport {
    async fn write(&self, payload: &[u8]) -> Result<(), ControlPointError> {
        let mut state = self.state.lock().await;
        if state.write_error {
            return Err(ControlPointError::WriteFailed(String::from("simulated")));
        }
        if state.procedure_pending {
            return Err(ControlPointError::WriteFailed(String::from(
                "Procedure Already In Progress",
            )));
        }

        state.writes.push(payload.to_vec());
        let Some((&op_code, parameter)) = payload.split_first() else {
            return Err(ControlPointError::WriteFailed(String::from("empty write")));
        };
        if state.silent {
            return Ok(());
        }

        let (result, response_parameter) = state.handle(op_code, parameter);
        state.procedure_pending = true;
        let mut indication = vec![0x80, op_code, result];
        indication.extend(response_parameter);
        let _ = self.indications.send(indication);
        Ok(())
    }
}

impl ServerState {
    /**
     * Returns the result code and response parameter for a write (§4.16.2).
     */
    fn handle(&mut self, op_code: u8, parameter: &[u8]) -> (u8, Vec<u8>) {
        const SUCCESS: u8 = 0x01;
        const NOT_SUPPORTED: u8 = 0x02;
        const INVALID_PARAMETER: u8 = 0x03;
        const CONTROL_NOT_PERMITTED: u8 = 0x05;

        let Some(parameter_size) = parameter_size(op_code) else {
            return (NOT_SUPPORTED, vec![]);
        };
        if parameter.len() != parameter_size {
            return (INVALID_PARAMETER, vec![]);
        }
        if op_code == 0x00 {
            self.controlling_client = true;
            return (SUCCESS, vec![]);
        }
        if !self.controlling_client {
            return (CONTROL_NOT_PERMITTED, vec![]);
        }

        match (op_code, parameter) {
            (0x01, _) => {
                self.controlling_client = false;
                (SUCCESS, vec![])
            }
            (0x05, [b0, b1]) => {
                let power = i16::from_le_bytes([*b0, *b1]);
                let (min, max) = self.power_range;
                if (min..=max).contains(&power) {
                    (SUCCESS, vec![])
                } else {
                    (INVALID_PARAMETER, vec![])
                }
            }
            (0x08 | 0x13, [0x01 | 0x02]) => {
                // Spin down start answers with the target speed range: 20 to 30 km/h.
                let response = if parameter == [0x01] && op_code == 0x13 {
                    vec![0xD0, 0x07, 0xB8, 0x0B]
                } else {
                    vec![]
                };
                (SUCCESS, response)
            }
            (0x08 | 0x13, _) => (INVALID_PARAMETER, vec![]),
            _ => (SUCCESS, vec![]),
        }
    }
}

/**
 * Parameter size in bytes of the op codes the simulated trainer supports (§4.16.1).
 */
fn parameter_size(op_code: u8) -> Option<usize> {
    match op_code {
        0x00 | 0x01 | 0x07 => Some(0),
        0x04 | 0x08 | 0x13 => Some(1),
        0x02 | 0x03 | 0x05 | 0x14 => Some(2),
        0x11 => Some(6),
        _ => None,
    }
}

/**
 * A GATT peripheral for `FitnessMachineService<FakePeripheral>`. Clones share their state, so
 * a test keeps one clone to script the link and inspect calls while the service uses another.
 * It starts disconnected, and `connect` succeeds. Fakes count as the same peripheral unless
 * one gets another id with `with_id`.
 */
#[derive(Debug, Clone)]
pub struct FakePeripheral {
    id: &'static str,
    state: Arc<StdMutex<FakeState>>,
    // Releases a connect scripted to hang.
    release_connect: Arc<Notify>,
}

/**
 * A GATT call made on a `FakePeripheral`. `is_connected` isn't recorded.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    Connect,
    Disconnect,
    Subscribe(Uuid),
    Read(Uuid),
    Write(Uuid, Vec<u8>),
    Notifications,
}

/**
 * How a `FakePeripheral` answers `connect`.
 */
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ConnectBehaviour {
    #[default]
    Succeed,
    Fail,
    /** Waits for `release_connect`, then succeeds */
    Hang,
    /**
     * Brings the link up at once, then waits for `release_connect`: BlueZ discovering the
     * services of a device at a slow connection interval.
     */
    HangLinkUp,
}

#[derive(Debug, Default)]
struct FakeState {
    connected: bool,
    connect: ConnectBehaviour,
    calls: Vec<Call>,
    values: HashMap<Uuid, Vec<u8>>,
    // One per `notifications()` call. Dropping a sender ends its stream.
    streams: Vec<UnboundedSender<ValueNotification>>,
    responds_to_control_point: bool,
    // Op codes answered with another result code than success.
    control_point_results: Vec<(u8, u8)>,
}

impl FakePeripheral {
    pub fn new() -> FakePeripheral {
        FakePeripheral {
            id: DEFAULT_FAKE_ID,
            state: Arc::default(),
            release_connect: Arc::default(),
        }
    }

    /**
     * Gives the fake its own id, so it counts as another peripheral, e.g. a second trainer.
     */
    pub fn with_id(mut self, id: &'static str) -> FakePeripheral {
        self.id = id;
        self
    }

    /**
     * Answers every control point write with a success indication, `[0x80, op code, 0x01]`.
     */
    pub fn with_control_point_responder(self) -> FakePeripheral {
        self.state().responds_to_control_point = true;
        self
    }

    /**
     * Answers later writes of `op_code` with `result`, a result code of the spec (0x04:
     * operation failed), instead of success.
     */
    pub fn answer_control_point_with(&self, op_code: u8, result: u8) {
        self.state().control_point_results.push((op_code, result));
    }

    /**
     * Leaves later control point writes unanswered, like a trainer that hangs.
     */
    pub fn stop_answering_control_point(&self) {
        self.state().responds_to_control_point = false;
    }

    pub fn set_connect(&self, behaviour: ConnectBehaviour) {
        self.state().connect = behaviour;
    }

    /**
     * Lets a connect scripted with `ConnectBehaviour::Hang` finish. A release before the
     * connect starts is kept for it.
     */
    pub fn release_connect(&self) {
        self.release_connect.notify_one();
    }

    /**
     * What `read` returns for the characteristic.
     */
    #[allow(dead_code)] // fake API that no test uses yet
    pub fn set_value(&self, uuid: Uuid, value: &[u8]) {
        self.state().values.insert(uuid, value.to_vec());
    }

    /**
     * Sends a notification (or indication) to every live notification stream.
     */
    pub fn notify(&self, uuid: Uuid, value: &[u8]) {
        let notification = ValueNotification {
            uuid,
            value: value.to_vec(),
        };
        self.state()
            .streams
            .retain(|stream| stream.send(notification.clone()).is_ok());
    }

    /**
     * The link drops: not connected, and every notification stream ends.
     */
    pub fn drop_link(&self) {
        let mut state = self.state();
        state.connected = false;
        state.streams.clear();
    }

    /**
     * Every notification stream ends, but the link stays up.
     */
    pub fn end_streams(&self) {
        self.state().streams.clear();
    }

    /**
     * The link drops and comes back before anyone checks, and the notification streams don't
     * end, as on a platform whose stream outlives the link. Nothing a check could see
     * changes: only the OS's report of the drop tells. On a real device the subscriptions
     * would be gone with the old link.
     */
    pub fn blip_link(&self) {
        self.state().connected = true;
    }

    /**
     * The link comes back without a `connect` call, like an OS reconnect.
     */
    pub fn restore_link_silently(&self) {
        self.state().connected = true;
    }

    /**
     * Notification streams whose reader is still there, e.g. a session that hasn't ended.
     */
    pub fn open_notification_streams(&self) -> usize {
        self.state()
            .streams
            .iter()
            .filter(|stream| !stream.is_closed())
            .count()
    }

    pub fn calls(&self) -> Vec<Call> {
        self.state().calls.clone()
    }

    pub fn count(&self, call: &Call) -> usize {
        self.state()
            .calls
            .iter()
            .filter(|made| *made == call)
            .count()
    }

    fn state(&self) -> MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /**
     * Records the call and fails it if the link is down.
     */
    fn call_on_link(&self, call: Call) -> btleplug::Result<MutexGuard<'_, FakeState>> {
        let mut state = self.state();
        state.calls.push(call);
        if state.connected {
            Ok(state)
        } else {
            Err(btleplug::Error::NotConnected)
        }
    }
}

impl Default for FakePeripheral {
    fn default() -> FakePeripheral {
        FakePeripheral::new()
    }
}

#[async_trait]
impl GattPeripheral for FakePeripheral {
    type Id = &'static str;

    fn id(&self) -> &'static str {
        self.id
    }

    async fn is_connected(&self) -> btleplug::Result<bool> {
        Ok(self.state().connected)
    }

    async fn connect(&self) -> btleplug::Result<()> {
        let behaviour = {
            let mut state = self.state();
            state.calls.push(Call::Connect);
            state.connect
        };
        match behaviour {
            ConnectBehaviour::Succeed => {}
            ConnectBehaviour::Fail => {
                return Err(btleplug::Error::Other("simulated connect failure".into()))
            }
            ConnectBehaviour::Hang => self.release_connect.notified().await,
            ConnectBehaviour::HangLinkUp => {
                self.state().connected = true;
                self.release_connect.notified().await;
            }
        }
        self.state().connected = true;
        Ok(())
    }

    async fn disconnect(&self) -> btleplug::Result<()> {
        self.state().calls.push(Call::Disconnect);
        self.drop_link();
        Ok(())
    }

    async fn subscribe(&self, characteristic: &Characteristic) -> btleplug::Result<()> {
        self.call_on_link(Call::Subscribe(characteristic.uuid))
            .map(drop)
    }

    async fn read(&self, characteristic: &Characteristic) -> btleplug::Result<Vec<u8>> {
        let state = self.call_on_link(Call::Read(characteristic.uuid))?;
        state
            .values
            .get(&characteristic.uuid)
            .cloned()
            .ok_or_else(|| btleplug::Error::Other("no value set for this characteristic".into()))
    }

    async fn write(
        &self,
        characteristic: &Characteristic,
        data: &[u8],
        _write_type: WriteType,
    ) -> btleplug::Result<()> {
        let state = self.call_on_link(Call::Write(characteristic.uuid, data.to_vec()))?;
        let respond =
            state.responds_to_control_point && characteristic.uuid == FMC_CONTROL_POINT_UUID;
        let results = state.control_point_results.clone();
        drop(state);

        if let (true, Some(&op_code)) = (respond, data.first()) {
            let result = results.iter().rev().find(|(op, _)| *op == op_code);
            let result = result.map_or(0x01, |(_, result)| *result);
            self.notify(FMC_CONTROL_POINT_UUID, &[0x80, op_code, result]);
        }
        Ok(())
    }

    async fn notifications(&self) -> btleplug::Result<NotificationStream> {
        let (sender, receiver) = unbounded_channel();
        let mut state = self.state();
        state.calls.push(Call::Notifications);
        state.streams.push(sender);
        Ok(Box::pin(UnboundedReceiverStream::new(receiver)))
    }
}

/**
 * An FTMS with the characteristics Fiets uses, as a trainer that supports power targets
 * exposes them (§4, Table 4.1).
 */
pub fn fitness_machine_service() -> Service {
    let characteristic = |uuid, properties| Characteristic {
        uuid,
        service_uuid: FITNESS_MACHINE_SERVICE_UUID,
        properties,
        descriptors: BTreeSet::new(),
    };
    Service {
        uuid: FITNESS_MACHINE_SERVICE_UUID,
        primary: true,
        characteristics: BTreeSet::from([
            characteristic(FMC_FEATURES_UUID, CharPropFlags::READ),
            characteristic(FMC_INDOOR_BIKE_DATA_UUID, CharPropFlags::NOTIFY),
            characteristic(FMC_SUPPORTED_POWER_RANGE_UUID, CharPropFlags::READ),
            characteristic(FMC_SUPPORTED_RESISTANCE_RANGE_UUID, CharPropFlags::READ),
            characteristic(
                FMC_CONTROL_POINT_UUID,
                CharPropFlags::WRITE | CharPropFlags::INDICATE,
            ),
            characteristic(FMC_STATUS_UUID, CharPropFlags::NOTIFY),
        ]),
    }
}

/**
 * A Heart Rate Service as a heart rate monitor exposes it: a Heart Rate Measurement that
 * notifies (Body Sensor Location and the Control Point aren't used).
 */
pub fn heart_rate_service() -> Service {
    Service {
        uuid: HEART_RATE_SERVICE_UUID,
        primary: true,
        characteristics: BTreeSet::from([Characteristic {
            uuid: HRC_MEASUREMENT_UUID,
            service_uuid: HEART_RATE_SERVICE_UUID,
            properties: CharPropFlags::NOTIFY,
            descriptors: BTreeSet::new(),
        }]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> ServerState {
        ServerState {
            writes: Vec::new(),
            controlling_client: false,
            procedure_pending: false,
            power_range: (0, 2000),
            silent: false,
            write_error: false,
        }
    }

    #[test]
    fn rejects_commands_without_control() {
        assert_eq!(server().handle(0x05, &[0xC8, 0x00]).0, 0x05);
    }

    #[test]
    fn rejects_start_with_a_parameter() {
        let mut server = server();
        server.controlling_client = true;

        assert_eq!(server.handle(0x07, &[0x01]).0, 0x03);
        assert_eq!(server.handle(0x07, &[]).0, 0x01);
    }

    #[test]
    fn rejects_spin_down_without_a_parameter() {
        let mut server = server();
        server.controlling_client = true;

        assert_eq!(server.handle(0x13, &[]).0, 0x03);
        assert_eq!(
            server.handle(0x13, &[0x01]),
            (0x01, vec![0xD0, 0x07, 0xB8, 0x0B])
        );
    }

    #[test]
    fn accepts_indoor_bike_simulation_with_six_bytes() {
        let mut server = server();
        server.controlling_client = true;

        assert_eq!(
            server.handle(0x11, &[0x00, 0x00, 0x00, 0x00, 0x28, 0x33]).0,
            0x01
        );
        assert_eq!(server.handle(0x11, &[0x00, 0x00, 0x00, 0x28, 0x33]).0, 0x03);
    }

    #[test]
    fn rejects_unknown_op_codes() {
        assert_eq!(server().handle(0x99, &[]).0, 0x02);
    }

    #[tokio::test]
    async fn rejects_writes_while_a_procedure_is_pending() {
        let trainer = SimulatedTrainer::start();
        trainer.state.lock().await.procedure_pending = true;

        let result = trainer.client.request_control().await;

        assert!(matches!(result, Err(ControlPointError::WriteFailed(_))));
    }
}
