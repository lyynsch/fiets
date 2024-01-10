use std::sync::Arc;

use chrono;

use tokio::sync::{ Mutex, RwLock };

use crate::bluetooth::fms::units::{ Speed, Incline, Cadence, Power, Resistance };

use super::ride_controller::RideController;

/**
 * Part of a ride that defines the target
 * values, i.e. target inclination, speed, etc.
 */
#[derive(Debug, Clone)]
pub struct SectionTargets {
    speed: Option<Speed>,
    incline: Option<Incline>,
    power: Option<Power>,
    cadence: Option<Cadence>,
    resistance: Option<Resistance>,
}

#[derive(Clone, Debug)]
pub enum RideState {
    UNDEFINED,
    READY,
    RUNNING,
    PAUSED,
    STOPPED,
}

#[derive(Debug, Clone)]
pub struct Ride {
    start_timestamp: Arc<RwLock<Option<i64>>>,
    end_timestamp: Arc<RwLock<Option<i64>>>,
    state: Arc<RwLock<RideState>>,
    target_sections: Arc<RwLock<Vec<SectionTargets>>>,
    current_section_idx: Arc<RwLock<usize>>, // use generator instead of iterator here?
    controller: Arc<Mutex<RideController>>,
}

impl Ride {
    pub async fn start(&self) {
        let mut start_timestamp = self.start_timestamp.write().await;
        let now = chrono::offset::Utc::now();
        *start_timestamp = Some(now.timestamp());
        drop(start_timestamp);

        let mut state = self.state.write().await;
        *state = RideState::RUNNING;
    }

    pub async fn stop(&self) {
        let mut end_timestamp = self.end_timestamp.write().await;
        let now = chrono::offset::Utc::now();
        *end_timestamp = Some(now.timestamp());
        drop(end_timestamp);

        let mut state = self.state.write().await;
        *state = RideState::STOPPED;
    }
}
