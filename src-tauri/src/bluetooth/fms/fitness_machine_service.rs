use btleplug::api::{Central, CharPropFlags, Characteristic, Peripheral as _, Service, WriteType};
use btleplug::platform::{Adapter, Peripheral};
use futures::{Future, StreamExt};
use num_traits::ToBytes;
use serde::Serialize;
use std::sync::Arc;
use tokio::sync::{mpsc::Sender, Mutex, RwLock};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::bluetooth::connectivity::{ConnectionError, SubscriptionError};
use crate::bluetooth::device_context::DeviceContext;
use crate::bluetooth::fms::control_point::ControlPointError;
use crate::bluetooth::utils::get_peripheral_name;
use crate::ride::ride_data::RideData;

use super::control_point::{convert_to_payload, FMControlPointOpCode};
use super::indoor_bike_data::{parse_indoor_bike_data, IndoorBikeData, IndoorBikeDataAssembler};
use super::uuids::{
    FITNESS_MACHINE_SERVICE_UUID, FMC_CONTROL_POINT_UUID, FMC_INDOOR_BIKE_DATA_UUID,
    FMC_STATUS_UUID,
};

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

pub async fn find_fitness_machine_service(
    device_context: &DeviceContext,
) -> Result<FitnessMachineService, ConnectionError> {
    log::debug!(target: &FMS_LOGGER_TARGET, "Looking for fms...");
    let central = device_context.central.lock().await;
    let peripherals = central.peripherals().await.map_err(|e| {
        log::error!(target: &FMS_LOGGER_TARGET, "Could not list peripherals. Error: {e}");
        ConnectionError::GettingPeripheralsFailed
    })?;

    for p in peripherals {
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

static FMS_LOGGER_TARGET: &str = "FMS";

#[derive(Debug, Clone)]
pub struct FitnessMachineService {
    peripheral: Arc<Mutex<Peripheral>>,
    service: Arc<Mutex<Service>>,
    control_point: Arc<Mutex<Characteristic>>,
    has_control: Arc<RwLock<bool>>,
    subscriptions: Arc<Mutex<Vec<Uuid>>>,
}

impl FitnessMachineService {
    /**
     * Returns None if the service has no control point, since Velo can't control such a device.
     */
    pub fn new(peripheral: Peripheral, service: Service) -> Option<FitnessMachineService> {
        let Some(control_point) = service
            .characteristics
            .iter()
            .find(|c| c.uuid == FMC_CONTROL_POINT_UUID)
            .cloned()
        else {
            log::info!(target: &FMS_LOGGER_TARGET, "FMS has no control point characteristic");
            return None;
        };

        Some(FitnessMachineService {
            peripheral: Arc::new(Mutex::new(peripheral)),
            service: Arc::new(Mutex::new(service)),
            control_point: Arc::new(Mutex::new(control_point)),
            has_control: Arc::new(RwLock::new(false)),
            subscriptions: Arc::new(Mutex::new(Vec::new())),
        })
    }

    pub async fn connect(&self) -> Result<(), ConnectionError> {
        let p = self.peripheral.lock().await;

        // If the state can't be read, try connecting anyway.
        if p.is_connected().await.unwrap_or(false) {
            log::info!(target: &FMS_LOGGER_TARGET, "Device already connected.");
            return Ok(());
        }

        match p.connect().await {
            Ok(_) => Ok(()),
            Err(e) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not connect to peripheral {}. Error: {e}", p.id());
                Err(ConnectionError::Unknown(e.to_string()))
            }
        }
    }

    pub async fn get_connected_device(&self) -> Option<Peripheral> {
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

        match p.disconnect().await {
            Ok(_) => Ok(()),
            Err(e) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not disconnect from peripheral {}. Error: {e}", p.id());
                Err(ConnectionError::Unknown(e.to_string()))
            }
        }
    }

    pub async fn subscribe(&self, uuid: Uuid) -> Result<(), SubscriptionError> {
        if uuid != FMC_INDOOR_BIKE_DATA_UUID || uuid != FMC_STATUS_UUID {
            log::info!(
                target: &FMS_LOGGER_TARGET,
                "Subscriping to unsupported characteristic {} not allowed.", uuid
            );

            return Err(SubscriptionError::UnsupportedCharacteristic);
        }

        let service = self.service.lock().await;
        let Some(characteristic) = service.characteristics.iter().find(|c| c.uuid == uuid) else {
            log::info!(target: &FMS_LOGGER_TARGET, "Characteristic {} not found", uuid);
            return Err(SubscriptionError::CharacteristicNotFound);
        };

        if !characteristic.properties.contains(CharPropFlags::NOTIFY) {
            log::info!(
                target: &FMS_LOGGER_TARGET, "Characteristic {} does not support notify", uuid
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

    pub async fn request_control(&self) -> Result<(), ControlPointError> {
        let has_control = self.has_control.read().await;
        if *has_control {
            return Ok(());
        }
        drop(has_control);

        if !self.is_connected().await {
            log::info!(target: &FMS_LOGGER_TARGET, "Reconnecting...");
            let Ok(_) = self.connect().await else {
                log::error!(target: &FMS_LOGGER_TARGET, "Failed to connect, cannot request control");
                return Err(ControlPointError::ConnectionError);
            };
        }

        let payload: Vec<u8> = vec![FMControlPointOpCode::RequestControl as u8];

        let control_point = self.control_point.lock().await;
        let peripheral = self.peripheral.lock().await;
        match peripheral
            .write(&control_point, &payload, WriteType::WithResponse)
            .await
        {
            Ok(_) => {
                let mut control_writer = self.has_control.write().await;
                *control_writer = true;
                Ok(())
            }
            Err(e) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Could not request control. Error: {e}");
                Err(ControlPointError::NoControl)
            }
        }
    }

    pub async fn send_command<T: ToBytes>(
        &self,
        op_code: FMControlPointOpCode,
        value: T,
    ) -> Result<(), ControlPointError> {
        let has_control = self.has_control.read().await;
        if !*has_control {
            drop(has_control);

            log::debug!(target: &FMS_LOGGER_TARGET,  "Requesting control...");
            if let Err(e) = self.request_control().await {
                log::error!(target: &FMS_LOGGER_TARGET,  "Failed to request control");
                return Err(e);
            }
        }

        let payload = convert_to_payload(&op_code, value);

        let cp = self.control_point.lock().await;
        let p = self.peripheral.lock().await;
        match p.write(&cp, &payload, WriteType::WithResponse).await {
            Ok(_) => {
                log::debug!(target: &FMS_LOGGER_TARGET, "Successfully sent command {:?}", op_code);
                Ok(())
            }
            Err(e) => {
                log::error!(target: &FMS_LOGGER_TARGET, "Setting value for control point {:?} failed. Error: {e}", op_code);
                Err(ControlPointError::WriteFailed)
            }
        }
    }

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
        // Not held across `subscribe`, which locks `subscriptions` itself.
        let is_subscribed = self
            .subscriptions
            .lock()
            .await
            .contains(&FMC_INDOOR_BIKE_DATA_UUID);
        if !is_subscribed {
            match self.subscribe(FMC_INDOOR_BIKE_DATA_UUID).await {
                Ok(_) => {
                    log::info!(target: &FMS_LOGGER_TARGET, "Successfully subscribed to IBD characteristic.");
                }
                Err(e) => {
                    log::error!(target: &FMS_LOGGER_TARGET, "Failed to subscribe to IBD characteristic. Cannot add handler. Error: {:?}", e);
                    return Err(e);
                }
            }
        }

        let peripheral = self.peripheral.lock().await;
        let mut data_stream = peripheral.notifications().await.map_err(|e| {
            log::error!(target: &FMS_LOGGER_TARGET, "Could not get IBD notifications. Error: {e}");
            SubscriptionError::Unknown(e.to_string())
        })?;

        drop(peripheral);

        let tx = sender.clone();
        tokio::spawn(async move {
            let mut assembler = IndoorBikeDataAssembler::new();
            loop {
                let notification = tokio::select! {
                    _ = token.cancelled() => break,
                    notification = data_stream.next() => notification,
                };
                let Some(notification) = notification else {
                    break;
                };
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
        });

        Ok(())
    }
}
