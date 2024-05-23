use std::sync::Arc;
use crate::bluetooth::device_context::{self, DeviceContext, DeviceInfo};
use btleplug::api::CentralEvent;
use tokio::sync::{Mutex, RwLock};
use tokio::sync::mpsc:: {Sender, Receiver, channel};
use tokio_util::sync::CancellationToken;

use super::uuids::FITNESS_MACHINE_SERVICE_UUID;

static FMS_LOGGER_TARGET: &str = "FMS PROVIDER";


#[derive(Debug, Clone)]
pub struct FmsProvider {
    device_context: Arc<Mutex<DeviceContext>>,
    token: Arc<RwLock<Option<CancellationToken>>>
}

impl FmsProvider {
    pub fn new(device_context: DeviceContext) -> FmsProvider {
        FmsProvider {
            device_context: Arc::new(Mutex::new(device_context)),
            token: Arc::new(RwLock::new(Option::None))
        }
    }

    pub async fn start_fms_discovery(&self, device_event_handler: Sender<DeviceInfo>) -> Result<(), ()> {
        let token_opt = self.token.write().await;
        if token_opt.is_none() {
            return Ok(());
        }

        let (tx, mut rx) = channel::<DeviceInfo>(32);
        self.add_sender(tx).await;

        let token = token_opt.clone().unwrap();
        drop(token_opt);

        tauri::async_runtime::spawn(async move {
            loop {
                if token.clone().is_cancelled() {
                    break;
                }

                while let Some(device_info) = rx.recv().await {
                    if device_info.services.contains(&FITNESS_MACHINE_SERVICE_UUID) {
                        log::info!(target: &FMS_LOGGER_TARGET, "Found FMS device {:?}", device_info.id);
                        if let Err(e) = device_event_handler.send(device_info).await {
                            log::warn!(target: &FMS_LOGGER_TARGET, "Failed to send device info for device {:?}", e.0.id);
                        }
                    }
                }
            }}
        );

        Ok(())
    }

    pub async fn stop_fms_discovery(&self) -> Result<(), ()> {
        let mut token_opt = self.token.write().await;
        if token_opt.is_none() {
            return Ok(());
        }

        let token = token_opt.clone().unwrap();
        token.cancel();
        *token_opt = Option::None;

        Ok(())
    }

    async fn add_sender(&self, tx: Sender<DeviceInfo>) {
        let mut token_opt = self.token.write().await;
        if token_opt.is_some() {
            return;
        }

        *token_opt = Option::Some(CancellationToken::new());
        drop(token_opt);

        let context = self.device_context.lock().await;
        context.add_event_listener(tx).await;
    }
}