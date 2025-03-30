use super::workout_parser::{Block, WorkoutParser};
use crate::{
    ride::ride_controller::{self, RideController}, 
    workout::block_instructions::{convert_to_power_instruction_set, BlockInstructions}
};

use std::{
    error::Error, 
    path::Path, 
    sync::{Arc, RwLock}
};

use tauri::State;
use tokio::{
    sync::{mpsc, Mutex}, 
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

#[derive(Debug)]
pub struct WorkoutController {
    ride_controller: tauri::State<'static, Mutex<RideController>> ,
    state: WorkoutState,
    data: Option<SharedState>
}

/**
 * Sends workout block instructions to the fitness machine service
 */
impl WorkoutController {
    const POWER_STEP_WIDTH: u16 = 5;
    const TICK_INTERVAL_MS: u64 = 1_000; // 1 sec
    const DEFAULT_FTP: u16 = 180;

    pub fn new(ride_controller: tauri::State<'static, Mutex<RideController>> ) -> Self {
        WorkoutController {
            ride_controller,
            state: WorkoutState::Idle,
            data: Option::None,
        }
    }

    pub async fn start(&mut self, workout: Vec<Block>) -> Result<(), Box<dyn Error>> {
        match self.state {
            WorkoutState::Running { .. } => {
                log::trace!(target: &LOGGER_TARGET, "Already running");
                return Ok(());
            },
            _ => {}
        }

        self.state = WorkoutState::Running;

        let ride_controller = self.ride_controller.clone();
        let (tx, mut rx) = mpsc::channel::<bool>(2);

        let task = tokio::spawn(async move {
            let worker = ride_controller.lock().await;
            let mut is_paused = false;
            for block in workout {
                let BlockInstructions { total_duration, mut power_values } = convert_to_power_instruction_set(&block, WorkoutController::POWER_STEP_WIDTH, WorkoutController::DEFAULT_FTP);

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
                    } else {
                        if let Some(instr) = power_values.get(0).as_mut() {
                            if is_new_instruction {
                                log::trace!(target: &LOGGER_TARGET, "Setting power to {}", instr.power);
                                if let Err(e) = worker.set_target_power(instr.power).await {
                                    log::info!(target: &LOGGER_TARGET, "Failed to set target power: {:?}", e);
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
        });

        self.data = Option::Some(SharedState {   
            handle: task,
            paused_tx: tx
        });

        Ok(())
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
