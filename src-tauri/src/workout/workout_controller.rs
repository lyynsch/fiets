use super::workout_parser::{Block, WorkoutParser};
use crate::{
    error::AppError,
    ride::{
        ride_controller::RideControllerError,
        target::{Target, TargetSink, TargetWriter},
    },
    workout::block_instructions::{convert_to_power_instruction_set, BlockInstructions}
};

use std::{
    path::Path, 
    sync::{Arc, RwLock}
};

use async_trait::async_trait;
use tokio::{
    sync::mpsc, 
    time::{interval, Duration},
    task::JoinHandle
};
use tokio_stream::{StreamExt, wrappers::IntervalStream};

static LOGGER_TARGET: &str = "WorkoutController";

#[derive(Debug)]
struct SharedState { 
    handle: JoinHandle<()>,
    paused_tx: mpsc::Sender<bool>
}


//      ┌─────────────────────────────────────────────────────────────┐     
//      │                                                             │     
//      │                                                             |     
// ┌────▼──────┐      ┌─────────────┐        ┌──────────┐      ┌──────┴────┐
// │           │      │             │        │          │      │           │
// │           │      │             │◄───────┤          │      │           │
// │   READY   ├─────►│   RUNNING   │        │  PAUSED  ├─────►│  STOPPED  │
// │           │      │             ├───────►│          │      │           │
// │           │      │             │        │          │      │           │
// └───────────┘      └─────────────┘        └──────────┘      └─────▲─────┘
//                                                │                  │      
//                                                │                  │      
//                                                └──────────────────┘      
    

#[derive(Debug, PartialEq, Eq)]
enum WorkoutState {
    Idle,
    Running,
    Paused,
    Stopped
}

/**
 * Where a workout sends its target power: the trainer's `TargetWriter` in the app, a recorder
 * in tests.
 */
#[async_trait]
pub trait PowerTarget: Send + Sync + std::fmt::Debug {
    async fn set_target_power(&self, power: u16) -> Result<(), RideControllerError>;
}

/**
 * Temporary adapter until the workout runner (T1.3) sets targets on a `TargetSink` directly.
 * Returns at once, the writer retries failures and reports them itself.
 */
#[async_trait]
impl PowerTarget for TargetWriter {
    async fn set_target_power(&self, power: u16) -> Result<(), RideControllerError> {
        self.set(Target::Power(power));
        Ok(())
    }
}

#[derive(Debug)]
pub struct WorkoutController {
    ride_controller: Arc<dyn PowerTarget>,
    errors: mpsc::Sender<AppError>,
    finished: mpsc::Sender<()>,
    state: WorkoutState,
    data: Option<SharedState>
}

/**
 * Sends workout block instructions to the fitness machine service
 */
impl WorkoutController {
    const POWER_STEP_WIDTH: u16 = 5;
    const TICK_INTERVAL_MS: u64 = 1_000; // 1 sec

    /**
     * `errors` receives the failures of the running workout, which the frontend gets as APP_ERROR.
     * `finished` receives a message when all blocks are done (not when the workout is stopped).
     */
    pub fn new(
        ride_controller: Arc<dyn PowerTarget>,
        errors: mpsc::Sender<AppError>,
        finished: mpsc::Sender<()>,
    ) -> Self {
        WorkoutController {
            ride_controller,
            errors,
            finished,
            state: WorkoutState::Idle,
            data: Option::None,
        }
    }

    /**
     * Runs the blocks in a background task. Block powers are fractions of `ftp` (W).
     */
    pub async fn start(&mut self, workout: Vec<Block>, ftp: u16) {
        if self.state == WorkoutState::Running {
            log::trace!(target: &LOGGER_TARGET, "Already running");
            return;
        }

        self.state = WorkoutState::Running;

        let ride_controller = self.ride_controller.clone();
        let (tx, mut rx) = mpsc::channel::<bool>(2);

        let errors = self.errors.clone();
        let finished = self.finished.clone();
        let task = tokio::spawn(async move {
            let mut is_paused = false;
            for block in workout {
                let BlockInstructions { total_duration, mut power_values } = convert_to_power_instruction_set(&block, WorkoutController::POWER_STEP_WIDTH, ftp);

                let mut stream = IntervalStream::new(interval(Duration::from_millis(WorkoutController::TICK_INTERVAL_MS)));
                let mut elapsed_ms: u64 = 0;
                let mut is_new_instruction = true;

                while let Some(_ts) = stream.next().await {
                    log::trace!(target: &LOGGER_TARGET, "Tick {elapsed_ms}");

                    if let Ok(should_pause) = rx.try_recv() {
                        log::trace!(target: &LOGGER_TARGET, "Received pause message. Should pause: {should_pause}");
                        is_paused = should_pause;
                    }

                    if is_paused {
                        log::trace!(target: &LOGGER_TARGET, "Paused. Waiting...");
                        continue;
                    }

                    if power_values.is_empty() {
                        // TODO unset target power
                    } else if let Some(instr) = power_values.first().as_mut() {
                        if is_new_instruction {
                            log::trace!(target: &LOGGER_TARGET, "Setting power to {}", instr.power);
                            if let Err(e) = ride_controller.set_target_power(instr.power).await {
                                log::warn!(target: &LOGGER_TARGET, "Failed to set target power: {e}");
                                if errors.send(e.into()).await.is_err() {
                                    log::warn!(target: &LOGGER_TARGET, "Could not report the error, error channel closed");
                                }
                            }
                            is_new_instruction = false;
                        }

                        let mut i2 = instr.clone();

                        if i2.duration < WorkoutController::TICK_INTERVAL_MS {
                            log::trace!(target: &LOGGER_TARGET, "Power instruction done. Removing instruction from set");
                            power_values.remove(0);
                            is_new_instruction = true;
                        } else {
                            i2.duration -= WorkoutController::TICK_INTERVAL_MS;
                            power_values[0] = i2.clone();
                        }
                    }

                    if elapsed_ms >= total_duration  {
                        log::trace!(target: &LOGGER_TARGET, "Block is done");
                        break;
                    } 

                    elapsed_ms += WorkoutController::TICK_INTERVAL_MS;
                }
                // TODO: Add sender to notify when workout is finished
                log::info!(target: &LOGGER_TARGET, "Block done");
            }
            log::info!(target: &LOGGER_TARGET, "All blocks done");
            if finished.send(()).await.is_err() {
                log::warn!(target: &LOGGER_TARGET, "Could not report the finished workout, channel closed");
            }
        });

        self.data = Option::Some(SharedState {   
            handle: task,
            paused_tx: tx
        });
    }

    /**
     * Whether the workout task has ended: all blocks are done, or it was stopped.
     */
    pub fn is_finished(&self) -> bool {
        self.data.as_ref().is_some_and(|data| data.handle.is_finished())
    }

    pub async fn pause(&mut self) {
        if self.state != WorkoutState::Running {
            return;
        }

        self.state = WorkoutState::Paused;
        if let Some(data) = &self.data {
            let tx = &data.paused_tx;
            let _ = tx.send(true).await;
        }
    }

    pub async fn resume(&mut self) {
        if self.state != WorkoutState::Paused {
            return;
        }

        self.state = WorkoutState::Running;
        if let Some(data) = &self.data {
            let tx = &data.paused_tx;
            let _ = tx.send(false).await;
        }
    }

    pub async fn stop(&mut self) {
        if self.state == WorkoutState::Idle {
            return;
        }

        if let Some(data) = &self.data {
            data.handle.abort();
        }
        
        self.state = WorkoutState::Stopped;
    }

    pub async fn reset(&mut self) {
        if self.state != WorkoutState::Stopped {
            return;
        }

        self.data = Option::None;
        self.state = WorkoutState::Idle;
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::Mutex;
    use tokio::time::Instant;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn scales_blocks_by_the_given_ftp() {
        let target = RecordingTarget::new();
        let mut controller = WorkoutController::new(target.clone(), error_channel().0, finished_channel().0);

        controller.start(vec![steady(2, 0.5), steady(1, 1.0)], 250).await;
        finish(&mut controller).await;

        assert_eq!(target.powers().await, vec![125, 250]);
    }

    #[tokio::test(start_paused = true)]
    async fn sets_the_next_block_after_the_previous_one() {
        let target = RecordingTarget::new();
        let mut controller = WorkoutController::new(target.clone(), error_channel().0, finished_channel().0);

        controller.start(vec![steady(3, 0.5), steady(1, 1.0)], 200).await;
        finish(&mut controller).await;

        let times = target.times().await;
        assert_eq!(times.len(), 2);
        assert!(times[1] - times[0] >= Duration::from_secs(3));
    }

    #[tokio::test(start_paused = true)]
    async fn reports_failed_target_power_as_app_error() {
        let target = RecordingTarget::failing();
        let (errors, mut error_rx) = error_channel();
        let mut controller = WorkoutController::new(target, errors, finished_channel().0);

        controller.start(vec![steady(1, 0.5)], 200).await;
        finish(&mut controller).await;

        assert!(matches!(error_rx.try_recv(), Ok(AppError::RideController(_))));
    }

    #[tokio::test(start_paused = true)]
    async fn reports_when_all_blocks_are_done() {
        let (finished, mut finished_rx) = finished_channel();
        let mut controller = WorkoutController::new(RecordingTarget::new(), error_channel().0, finished);

        controller.start(vec![steady(2, 0.5)], 200).await;
        assert!(!controller.is_finished());

        finished_rx.recv().await.unwrap();
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert!(controller.is_finished());
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_is_not_reported_as_done() {
        let (finished, mut finished_rx) = finished_channel();
        let mut controller = WorkoutController::new(RecordingTarget::new(), error_channel().0, finished);

        controller.start(vec![steady(2, 0.5)], 200).await;
        controller.stop().await;
        tokio::time::sleep(Duration::from_secs(5)).await;

        assert!(controller.is_finished());
        assert!(finished_rx.try_recv().is_err());
    }

    #[derive(Debug)]
    struct RecordingTarget {
        calls: Mutex<Vec<(u16, Instant)>>,
        fail: bool,
    }

    impl RecordingTarget {
        fn new() -> Arc<RecordingTarget> {
            Arc::new(RecordingTarget { calls: Mutex::new(vec![]), fail: false })
        }

        fn failing() -> Arc<RecordingTarget> {
            Arc::new(RecordingTarget { calls: Mutex::new(vec![]), fail: true })
        }

        async fn powers(&self) -> Vec<u16> {
            self.calls.lock().await.iter().map(|(power, _)| *power).collect()
        }

        async fn times(&self) -> Vec<Instant> {
            self.calls.lock().await.iter().map(|(_, time)| *time).collect()
        }
    }

    #[async_trait]
    impl PowerTarget for RecordingTarget {
        async fn set_target_power(&self, power: u16) -> Result<(), RideControllerError> {
            self.calls.lock().await.push((power, Instant::now()));
            if self.fail {
                return Err(RideControllerError::NotInitialized);
            }
            Ok(())
        }
    }

    fn steady(duration_sec: u64, power: f64) -> Block {
        Block::SteadyState { duration_ms: duration_sec * 1_000, power }
    }

    fn error_channel() -> (mpsc::Sender<AppError>, mpsc::Receiver<AppError>) {
        mpsc::channel(8)
    }

    fn finished_channel() -> (mpsc::Sender<()>, mpsc::Receiver<()>) {
        mpsc::channel(1)
    }

    async fn finish(controller: &mut WorkoutController) {
        let data = controller.data.take().unwrap();
        data.handle.await.unwrap();
    }
}
