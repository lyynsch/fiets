use std::{sync::Arc, collections::HashMap};

use async_trait::async_trait;
use enum_iterator::Sequence;
use enum_map::{EnumMap, Enum};
use serde::{Serialize, de};
use tokio::sync::Mutex;

use crate::{bluetooth::context::DeviceContext, shared::pub_sub::Publisher};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RideData {
    speed: u16,
    power: u16,
    cadence: u16,
    resistance: u8,
    distance: u32,
    inclination: u8,
    heart_rate: u8,
    timestamp: u128
}


pub type RideDataSubscriber = fn(RideData);


#[derive(Debug, Clone)]
pub struct RideDataProvider {
    devices: Arc<Mutex<DeviceContext>>,
    listeners: Arc<Mutex<Vec<RideDataSubscriber>>>,
}

#[async_trait]
impl Publisher<RideData> for RideDataProvider {
    type Subscriber = RideDataSubscriber;

    
    async fn subscribe(&self, subscriber: Self::Subscriber) {
        let mut listeners = self.listeners.lock().await;
        if listeners.contains(&subscriber) {
            return;
        }

        listeners.push(subscriber);
    }

    async fn unsubscribe(&self, subscriber: Self::Subscriber) {
        let mut listeners = self.listeners.lock().await;
        if !listeners.contains(&subscriber) {
            return;
        }

        let index = listeners.iter().position(|l| *l == subscriber);
        if index.is_some() {
            listeners.remove(index.unwrap());
        }
    }

    async fn notify(&self, data: RideData) {
        let listeners = self.listeners.lock().await;
        listeners.iter().for_each(|l| l(data.clone()));
    }
}

impl RideDataProvider {
    fn new(devices: Arc<Mutex<DeviceContext>>) -> RideDataProvider {
        RideDataProvider {
            devices,
            listeners: Arc::new(Mutex::new(Vec::with_capacity(10)))
        }
    }
}