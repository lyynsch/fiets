use std::{collections::HashMap, error::Error, process::Output, sync::Arc};

use async_trait::async_trait;
use enum_iterator::Sequence;
use enum_map::{Enum, EnumMap};
use futures::{channel::mpsc::Sender, future, Future, FutureExt, SinkExt};
use serde::{de, Serialize};
use tauri::{AppHandle, Manager};
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use crate::bluetooth::{
    device_context::DeviceContext,
    fms::{
        fitness_machine_service::FitnessMachineService,
        indoor_bike_data::IndoorBikeData,
        units::{Cadence, Incline, Power, Resistance, Speed},
        uuids::FMC_INDOOR_BIKE_DATA_UUID,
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
            power: bike_data.power.unwrap_or_default(),
            speed: bike_data.speed.unwrap_or_default(),
            cadence: bike_data.cadence.unwrap_or_default(),
            resistance: bike_data.resistance.unwrap_or_default(),
            inclination: 0,
            timestamp: 0,
        }
    }
}
