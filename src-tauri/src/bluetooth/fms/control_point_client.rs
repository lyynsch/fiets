use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::mpsc::{channel, error::TrySendError, Receiver, Sender};
use tokio::sync::{broadcast, watch, Mutex};
use tokio::time::timeout;

use super::control_point::{
    parse_response, ControlPointCommand, ControlPointError, ControlPointResponse,
    FMControlPointOpCode,
};
use super::machine_status::{parse_status, FitnessMachineStatus};

const LOGGER_TARGET: &str = "ControlPoint";

/**
 * How long to wait for the response indication after a write. The spec defines no procedure
 * timeout (§4.16.4), and trainers answer within a few hundred ms in practice.
 */
pub const RESPONSE_TIMEOUT: Duration = Duration::from_secs(5);

/**
 * Responses that arrive while no procedure waits for them (e.g. after a timeout) are buffered
 * here and dropped before the next write.
 */
const RESPONSE_BUFFER: usize = 8;
/**
 * Statuses a slow subscriber can fall behind by before it misses some (`Lagged`).
 */
const STATUS_BUFFER: usize = 16;

/**
 * Writes to the control point characteristic. The BLE implementation lives in
 * `fitness_machine_service.rs`, tests use a simulated trainer.
 */
#[async_trait]
pub trait ControlPointTransport: Send + Sync {
    /**
     * Writes with response. Ok only means the trainer started the procedure.
     */
    async fn write(&self, payload: &[u8]) -> Result<(), ControlPointError>;
}

/**
 * Runs Fitness Machine Control Point procedures (§4.16) one at a time and tracks whether
 * Velo has control. The owner feeds it the control point indications (`on_indication`),
 * Fitness Machine Status notifications (`on_status`) and link loss (`on_disconnect`).
 */
pub struct ControlPointClient<T> {
    transport: T,
    has_control: AtomicBool,
    responses_tx: Sender<ControlPointResponse>,
    // Locked for a whole procedure, from write until the response: one procedure at a time.
    responses_rx: Mutex<Receiver<ControlPointResponse>>,
    response_timeout: Duration,
    // Counts statuses that revoked control, so target writers know to apply targets again.
    revocations: watch::Sender<u64>,
    statuses: broadcast::Sender<FitnessMachineStatus>,
}

impl<T: ControlPointTransport> ControlPointClient<T> {
    pub fn new(transport: T) -> ControlPointClient<T> {
        ControlPointClient::with_timeout(transport, RESPONSE_TIMEOUT)
    }

    pub fn with_timeout(transport: T, response_timeout: Duration) -> ControlPointClient<T> {
        let (responses_tx, responses_rx) = channel(RESPONSE_BUFFER);
        ControlPointClient {
            transport,
            has_control: AtomicBool::new(false),
            responses_tx,
            responses_rx: Mutex::new(responses_rx),
            response_timeout,
            revocations: watch::channel(0).0,
            statuses: broadcast::channel(STATUS_BUFFER).0,
        }
    }

    pub fn has_control(&self) -> bool {
        self.has_control.load(Ordering::SeqCst)
    }

    /**
     * Changes whenever a Fitness Machine Status revokes control (Reset, Control Permission
     * Lost). Control is requested again on the next command, but targets set before are gone.
     */
    pub fn revocations(&self) -> watch::Receiver<u64> {
        self.revocations.subscribe()
    }

    /**
     * Requests control unless Velo already has it.
     */
    pub async fn request_control(&self) -> Result<(), ControlPointError> {
        if self.has_control() {
            return Ok(());
        }

        self.execute(&ControlPointCommand::RequestControl)
            .await
            .map(|_| ())
    }

    /**
     * Requests control if needed, then runs the command and waits for its response.
     * Returns the response parameter (empty for most op codes).
     * If the trainer revoked control in the meantime, control is requested once more.
     */
    pub async fn send(&self, command: &ControlPointCommand) -> Result<Vec<u8>, ControlPointError> {
        self.request_control().await?;

        match self.execute(command).await {
            Err(ControlPointError::ControlNotPermitted(_)) => {
                log::info!(target: LOGGER_TARGET, "Control was revoked, requesting it again");
                self.request_control().await?;
                self.execute(command).await
            }
            result => result,
        }
    }

    /**
     * Every Fitness Machine Status the trainer notifies, e.g. a pause by the user (§4.17).
     */
    pub fn statuses(&self) -> broadcast::Receiver<FitnessMachineStatus> {
        self.statuses.subscribe()
    }

    /**
     * Handles an indication of the control point characteristic.
     */
    pub fn on_indication(&self, data: &[u8]) {
        let response = match parse_response(data) {
            Ok(response) => response,
            Err(e) => {
                log::warn!(target: LOGGER_TARGET, "Ignoring control point indication: {e}");
                return;
            }
        };

        match self.responses_tx.try_send(response) {
            Ok(()) => {}
            Err(TrySendError::Full(response)) => {
                log::warn!(target: LOGGER_TARGET, "Dropping unexpected response {response:?}");
            }
            Err(TrySendError::Closed(_)) => {}
        }
    }

    /**
     * Handles a Fitness Machine Status notification.
     */
    pub fn on_status(&self, data: &[u8]) {
        let Some(status) = parse_status(data) else {
            return;
        };
        log::debug!(target: LOGGER_TARGET, "Fitness machine status: {status:?}");

        if status.revokes_control() {
            log::info!(target: LOGGER_TARGET, "Control lost ({status:?})");
            self.has_control.store(false, Ordering::SeqCst);
            self.revocations
                .send_modify(|count| *count = count.wrapping_add(1));
        }
        // Fails only without subscribers.
        let _ = self.statuses.send(status);
    }

    /**
     * Control doesn't survive the link (§4.16.2.1).
     */
    pub fn on_disconnect(&self) {
        self.has_control.store(false, Ordering::SeqCst);
    }

    /**
     * Writes the command and waits for the response with the same request op code.
     */
    async fn execute(&self, command: &ControlPointCommand) -> Result<Vec<u8>, ControlPointError> {
        let op_code = command.op_code();
        let mut responses = self.responses_rx.lock().await;

        // Late answers to an earlier, timed out procedure.
        while let Ok(stale) = responses.try_recv() {
            log::debug!(target: LOGGER_TARGET, "Dropping stale response {stale:?}");
        }

        self.transport.write(&command.to_payload()).await?;

        let response = timeout(self.response_timeout, wait_for(&mut responses, op_code))
            .await
            .map_err(|_| ControlPointError::Timeout(op_code))??;
        let result = response.into_result(op_code);

        match (&result, command) {
            (Ok(_), ControlPointCommand::RequestControl) => {
                self.has_control.store(true, Ordering::SeqCst)
            }
            (Ok(_), ControlPointCommand::Reset)
            | (Err(ControlPointError::ControlNotPermitted(_)), _) => {
                self.has_control.store(false, Ordering::SeqCst)
            }
            _ => {}
        }

        match &result {
            Ok(_) => log::debug!(target: LOGGER_TARGET, "{command:?} succeeded"),
            Err(e) => log::warn!(target: LOGGER_TARGET, "{command:?} failed: {e}"),
        }
        result
    }
}

impl<T> fmt::Debug for ControlPointClient<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ControlPointClient")
            .field("has_control", &self.has_control.load(Ordering::SeqCst))
            .finish_non_exhaustive()
    }
}

async fn wait_for(
    responses: &mut Receiver<ControlPointResponse>,
    op_code: FMControlPointOpCode,
) -> Result<ControlPointResponse, ControlPointError> {
    while let Some(response) = responses.recv().await {
        if response.request_op_code == op_code as u8 {
            return Ok(response);
        }
        log::warn!(target: LOGGER_TARGET, "Ignoring response {response:?} while waiting for {op_code:?}");
    }

    Err(ControlPointError::Unknown(String::from(
        "control point response channel closed",
    )))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::bluetooth::fms::control_point::{SpinDownControl, StopOrPause};
    use crate::bluetooth::fms::testing::SimulatedTrainer;

    #[tokio::test]
    async fn send_requests_control_first() {
        let trainer = SimulatedTrainer::start();

        let result = trainer
            .client
            .send(&ControlPointCommand::SetTargetPower(200))
            .await;

        assert_eq!(result, Ok(vec![]));
        assert_eq!(
            trainer.writes().await,
            vec![vec![0x00], vec![0x05, 0xC8, 0x00]]
        );
        assert!(trainer.client.has_control());
    }

    #[tokio::test]
    async fn control_is_requested_only_once() {
        let trainer = SimulatedTrainer::start();

        trainer
            .client
            .send(&ControlPointCommand::SetTargetPower(200))
            .await
            .unwrap();
        trainer
            .client
            .send(&ControlPointCommand::SetTargetPower(210))
            .await
            .unwrap();

        assert_eq!(trainer.writes().await.len(), 3);
    }

    #[tokio::test]
    async fn control_is_not_granted_until_the_response_arrives() {
        let trainer = SimulatedTrainer::start();
        trainer.set_silent(true).await;

        let result = trainer.client.request_control().await;

        assert_eq!(
            result,
            Err(ControlPointError::Timeout(
                FMControlPointOpCode::RequestControl
            ))
        );
        assert!(!trainer.client.has_control());
    }

    #[tokio::test]
    async fn result_code_is_returned_as_error() {
        let trainer = SimulatedTrainer::start();
        trainer.set_power_range(0, 1000).await;

        let result = trainer
            .client
            .send(&ControlPointCommand::SetTargetPower(2000))
            .await;

        assert_eq!(
            result,
            Err(ControlPointError::InvalidParameter(
                FMControlPointOpCode::TargetPower
            ))
        );
    }

    #[tokio::test]
    async fn spec_payloads_are_accepted() {
        let trainer = SimulatedTrainer::start();

        for command in [
            ControlPointCommand::StartOrResume,
            ControlPointCommand::StopOrPause(StopOrPause::Pause),
            ControlPointCommand::StartOrResume,
            ControlPointCommand::StopOrPause(StopOrPause::Stop),
            ControlPointCommand::SetIndoorBikeSimulation {
                wind_speed: 0,
                grade: 0,
                crr: 40,
                cw: 51,
            },
            ControlPointCommand::SpinDown(SpinDownControl::Ignore),
        ] {
            assert!(trainer.client.send(&command).await.is_ok(), "{command:?}");
        }
    }

    #[tokio::test]
    async fn write_error_is_returned() {
        let trainer = SimulatedTrainer::start();
        trainer.set_write_error(true).await;

        let result = trainer.client.request_control().await;

        assert!(matches!(result, Err(ControlPointError::WriteFailed(_))));
        assert!(!trainer.client.has_control());
    }

    #[tokio::test]
    async fn reset_revokes_control() {
        let trainer = SimulatedTrainer::start();

        trainer
            .client
            .send(&ControlPointCommand::Reset)
            .await
            .unwrap();

        assert!(!trainer.client.has_control());
    }

    #[tokio::test]
    async fn control_permission_lost_status_revokes_control() {
        let trainer = SimulatedTrainer::start();
        trainer.client.request_control().await.unwrap();
        let revocations = trainer.client.revocations();

        trainer.take_control_away().await;

        assert!(!trainer.client.has_control());
        assert!(revocations.has_changed().unwrap());
        // The next command requests control again.
        trainer
            .client
            .send(&ControlPointCommand::SetTargetPower(150))
            .await
            .unwrap();
        let writes = trainer.writes().await;
        assert_eq!(writes[writes.len() - 2], vec![0x00]);
    }

    #[tokio::test]
    async fn control_not_permitted_requests_control_again_once() {
        let trainer = SimulatedTrainer::start();
        trainer.client.request_control().await.unwrap();
        // The trainer revokes control without telling the client.
        trainer.revoke_control_silently().await;

        let result = trainer
            .client
            .send(&ControlPointCommand::SetTargetPower(150))
            .await;

        assert_eq!(result, Ok(vec![]));
        assert_eq!(
            trainer.writes().await[1..],
            [vec![0x05, 0x96, 0x00], vec![0x00], vec![0x05, 0x96, 0x00]]
        );
    }

    #[tokio::test]
    async fn other_statuses_are_not_revocations() {
        let trainer = SimulatedTrainer::start();
        let revocations = trainer.client.revocations();

        // Started or Resumed by the User
        trainer.client.on_status(&[0x04]);

        assert!(!revocations.has_changed().unwrap());
    }

    #[tokio::test]
    async fn statuses_are_published() {
        let trainer = SimulatedTrainer::start();
        let mut statuses = trainer.client.statuses();

        trainer.client.on_status(&[0x02, 0x02]);
        trainer.client.on_status(&[0x04]);

        assert_eq!(
            statuses.try_recv(),
            Ok(FitnessMachineStatus::StoppedOrPausedByUser(Some(
                StopOrPause::Pause
            )))
        );
        assert_eq!(
            statuses.try_recv(),
            Ok(FitnessMachineStatus::StartedOrResumedByUser)
        );
    }

    #[tokio::test]
    async fn disconnect_revokes_control() {
        let trainer = SimulatedTrainer::start();
        trainer.client.request_control().await.unwrap();

        trainer.client.on_disconnect();

        assert!(!trainer.client.has_control());
    }

    #[tokio::test]
    async fn response_for_another_op_code_is_ignored() {
        let trainer = SimulatedTrainer::start();
        trainer.client.request_control().await.unwrap();
        trainer.set_silent(true).await;

        // A late response to an earlier command doesn't complete the pending one.
        let client = Arc::clone(&trainer.client);
        let pending =
            tokio::spawn(
                async move { client.send(&ControlPointCommand::SetTargetPower(150)).await },
            );
        tokio::time::sleep(Duration::from_millis(10)).await;
        trainer.client.on_indication(&[0x80, 0x07, 0x01]);

        assert_eq!(
            pending.await.unwrap(),
            Err(ControlPointError::Timeout(
                FMControlPointOpCode::TargetPower
            ))
        );
    }

    #[tokio::test]
    async fn concurrent_commands_run_one_at_a_time() {
        let trainer = SimulatedTrainer::start();
        trainer.client.request_control().await.unwrap();

        let sends = (0..5).map(|i| {
            let client = Arc::clone(&trainer.client);
            tokio::spawn(async move {
                client
                    .send(&ControlPointCommand::SetTargetPower(100 + i))
                    .await
            })
        });
        for send in sends.collect::<Vec<_>>() {
            assert_eq!(send.await.unwrap(), Ok(vec![]));
        }

        // The simulated trainer answers "Procedure Already In Progress" with a write error.
        assert_eq!(trainer.writes().await.len(), 6);
    }
}
