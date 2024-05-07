use std::{ sync::Arc, collections::HashMap, process::Output, error::Error };

use async_trait::async_trait;
use enum_iterator::Sequence;
use enum_map::{ EnumMap, Enum };
use futures::{ channel::mpsc::Sender, future, Future, FutureExt, SinkExt };
use serde::{ Serialize, de };
use tauri::{ AppHandle, Manager };
use tokio::sync::{ Mutex, RwLock };
use tokio_util::sync::CancellationToken;

use crate::bluetooth::{
    device_context::DeviceContext,
    fms::{
        fitness_machine_service::FitnessMachineService, 
        indoor_bike_data::IndoorBikeData, 
        units::{ Cadence, Incline, Power, Resistance, Speed }, 
        uuids::FMC_INDOOR_BIKE_DATA_UUID
    },
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RideData {
    speed: Speed,
    power: Power,
    cadence: Cadence,
    resistance: Resistance,
    inclination: Incline,
    distance: u32,
    timestamp: u128,
}

impl RideData {
    pub fn from(bike_data: IndoorBikeData) -> RideData {
        RideData {
            distance: 0,
            power: bike_data.power,
            speed: bike_data.speed,
            cadence: bike_data.cadence,
            resistance: bike_data.resistance,
            inclination: 0,
            timestamp: 0,
        }
    }
}