use std::sync::{Arc, Mutex, RwLock};
use serde::Serialize;
use btleplug::platform::Peripheral;


#[derive(Clone, Serialize)]
pub enum TrainingSessionStatus {
    RFU = 0,
    READY,
    RUNNING,
    PAUSED,
    STOPPED
}

pub struct FitnessMachineService {
    peripheral: Arc<Mutex<Peripheral>>,
    has_control: RwLock<bool>,
}

impl FitnessMachineService {
    fn new(peripheral: Peripheral) -> FitnessMachineService {
        FitnessMachineService {
            peripheral: Arc::new(Mutex::new(peripheral)),
            has_control: RwLock::new(false),
        }
    }


}

impl FitnessMachineService {
    fn add_indoor_bike_data_handler() {

    }

    fn add_fms_status_handler() {

    }

    fn request_control() {

    }

    fn set_target_power() {

    }

    fn set_target_resistance() {

    }

    fn set_target_incline() {

    }

    fn start_training_session() {

    }

    fn resume_training_session() {

    }

    fn pause_training_session() {

    }

    fn end_training_session() {

    }
}