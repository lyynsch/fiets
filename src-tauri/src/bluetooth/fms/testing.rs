//! Test doubles for the FTMS protocol code. Compiled for tests only.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use tokio::sync::Mutex;

use super::control_point::ControlPointError;
use super::control_point_client::{ControlPointClient, ControlPointTransport};

/**
 * Short, so tests that expect a timeout stay fast.
 */
const TEST_RESPONSE_TIMEOUT: Duration = Duration::from_millis(100);
const INDICATION_DELAY: Duration = Duration::from_millis(1);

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
