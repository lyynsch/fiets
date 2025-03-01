use std::error::Error;
use std::fmt::Display;

use btleplug::api::{CharPropFlags, Peripheral as _, Service};
use btleplug::platform::Peripheral;
use serde::Serialize;
use uuid::Uuid;

/**
 * Failure reasons when subscribing to a peripheral's characteristic
 * failed.
 */
#[derive(Debug, Clone, Serialize)]
pub enum SubscriptionFailure {
    UnkownFailure(String),
    NotifyPropMissing,         // chracteristic does not have notify property
    UnsupportedCharacteristic, // subscription not supported
}

/**
 * Failure reasons when something related to a peripheral's connection
 * failed.
 */
#[derive(Debug, Clone, Serialize)]
pub enum ConnectionFailure {
    UnkownFailure(String),
    StartScanFailed,
    StopScanFailed,
    GettingPeripheralsFailed,
    DeviceNotFound,
    DeviceConnectionFailed,
}

pub async fn connect(peripheral: Peripheral) -> Result<(), ConnectionFailure> {
    let is_connected = peripheral.is_connected().await;

    if is_connected.ok().unwrap() {
        log::info!("Device already connected.");
        return Ok(());
    }

    match peripheral.connect().await {
        Ok(_) => Ok(()),
        Err(e) => {
            log::error!(
                "Could not connect to peripheral {}. Error: {e}",
                peripheral.id()
            );
            Err(ConnectionFailure::UnkownFailure(e.to_string()))
        }
    }
}

pub async fn disconnect(peripheral: Peripheral) -> Result<(), ConnectionFailure> {
    let is_connected = peripheral.is_connected().await;
    if !is_connected.ok().unwrap() {
        log::info!("Device not connected.");
        return Ok(());
    }

    match peripheral.disconnect().await {
        Ok(_) => Ok(()),
        Err(e) => {
            log::error!(
                "Could not disconnect from peripheral {}. Error: {e}",
                peripheral.id()
            );
            Err(ConnectionFailure::UnkownFailure(e.to_string()))
        }
    }
}

pub async fn subscribe_to_characteristic(
    s: Service,
    p: Peripheral,
    characteristic_uuid: Uuid,
) -> Result<(), SubscriptionFailure> {
    let characteristic = s
        .characteristics
        .iter()
        .find(|c| c.uuid == characteristic_uuid)
        .unwrap();

    if !characteristic.properties.contains(CharPropFlags::NOTIFY) {
        log::info!(
            "Characteristic {} does not support notify",
            characteristic_uuid
        );
        return Err(SubscriptionFailure::NotifyPropMissing);
    }

    let sub_result = match p.subscribe(characteristic).await {
        Ok(s) => Ok(s),
        Err(e) => {
            log::error!(
                "Could not subscribe to {}, reason: {e}",
                characteristic.uuid
            );
            Err(SubscriptionFailure::UnkownFailure(e.to_string()))
        }
    };

    sub_result
}

pub async fn unsubscribe(
    s: Service,
    p: Peripheral,
    characteristic_uuid: Uuid,
) -> Result<(), Box<dyn Error>> {
    let characteristic = s
        .characteristics
        .iter()
        .find(|c| c.uuid == characteristic_uuid)
        .unwrap();

    match p.unsubscribe(characteristic).await {
        Ok(_) => Ok(()),
        Err(e) => {
            log::error!(
                "Could not subscribe to {}, reason: {e}",
                characteristic.uuid
            );
            Err(Box::new(e))
        }
    }
}
