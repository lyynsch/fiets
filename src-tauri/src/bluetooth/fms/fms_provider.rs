use std::sync::Arc;
use crate::bluetooth::device_context::{self, DeviceContext, DeviceInfo};
use btleplug::api::CentralEvent;
use tokio::sync::Mutex;
use tokio::sync::mpsc:: {Sender, Receiver, channel};

static FMS_LOGGER_TARGET: &str = "FMS PROVIDER";

#[derive(Debug, Clone)]
pub struct FmsProvider {
    device_context: Arc<Mutex<DeviceContext>>,
    fms_device_rx: Arc<Mutex<Option<Receiver<DeviceInfo>>>>,
}

impl FmsProvider {
    pub fn new(device_context: DeviceContext) -> FmsProvider {
        FmsProvider {
            device_context: Arc::new(Mutex::new(device_context))
        }
    }

    pub async fn init_discovery(&self, fms_discovered_handler: Sender<DeviceInfo>) -> Result<(), ()> {
        let context = self.device_context.lock().await;
        let (fms_devices_tx, mut fms_devices_rx) = channel::<DeviceInfo>(32);
        // TODO start loop to listen to events
        // only send if service is FMS
        context.subscribe_discovered_service(fms_devices_tx).await;
        Ok(())
    }
}