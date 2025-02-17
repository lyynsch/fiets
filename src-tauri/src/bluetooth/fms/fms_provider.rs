use crate::bluetooth::device_context::{self, DeviceContext, DeviceInfo};
use btleplug::api::CentralEvent;
use std::sync::Arc;
use tokio::sync::mpsc::{channel, Receiver, Sender};
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use super::uuids::FITNESS_MACHINE_SERVICE_UUID;

static FMS_LOGGER_TARGET: &str = "FMS PROVIDER";

#[derive(Debug, Clone)]
pub struct FmsProvider {
    device_context: Arc<Mutex<DeviceContext>>,
    token: Arc<RwLock<Option<CancellationToken>>>,
}

impl FmsProvider {
    pub fn new(device_context: DeviceContext) -> FmsProvider {
        FmsProvider {
            device_context: Arc::new(Mutex::new(device_context)),
            token: Arc::new(RwLock::new(Option::None)),
        }
    }

    pub async fn start_fms_discovery(
        &self,
        device_event_handler: Sender<DeviceInfo>,
    ) -> Result<(), String> {
        let mut token_opt = self.token.write().await;
        if token_opt.is_some() {
            log::debug!(target: &FMS_LOGGER_TARGET, "Token already set, already scanning");
            return Ok(());
        }
        log::debug!(target: &FMS_LOGGER_TARGET, "Got token");

        let token = CancellationToken::new();
        *token_opt = Option::Some(token.clone());
        drop(token_opt);

        let (tx, mut rx) = channel::<DeviceInfo>(32);
        log::debug!(target: &FMS_LOGGER_TARGET, "Created channel");

        self.add_sender(tx).await;
        log::debug!(target: &FMS_LOGGER_TARGET, "Added sender");

        let context = self.device_context.lock().await;
        if let Err(e) = context.start_event_listener().await {
            log::debug!("Failed to start FMS discovery. {:?}", e);
            return Err(String::from("Failed to start device event listener"));
        }

        let t = token.child_token();
        tauri::async_runtime::spawn(async move {
            loop {
                if t.clone().is_cancelled() {
                    log::debug!(target: &FMS_LOGGER_TARGET, "Scanning was cancelled");
                    break;
                }

                while let Some(device_info) = rx.recv().await {
                    log::debug!(target: &FMS_LOGGER_TARGET, "Got device info {:?}", device_info);

                    if device_info.services.contains(&FITNESS_MACHINE_SERVICE_UUID) {
                        log::info!(target: &FMS_LOGGER_TARGET, "Found FMS device {:?}", device_info.id);
                        if let Err(e) = device_event_handler.send(device_info).await {
                            log::warn!(target: &FMS_LOGGER_TARGET, "Failed to send device info for device {:?}", e.0.id);
                        }
                    }
                }
            }
        });

        Ok(())
    }

    pub async fn stop_fms_discovery(&self) -> Result<(), ()> {
        log::debug!(target: &FMS_LOGGER_TARGET, "Cancelling fms discovery");

        let mut token_opt = self.token.write().await;
        if token_opt.is_none() {
            log::debug!(target: &FMS_LOGGER_TARGET, "Cannot cancel, no token is set");
            return Ok(());
        }

        let token = token_opt.clone().unwrap();
        token.cancel();
        *token_opt = Option::None;
        drop(token_opt);
        drop(token);

        let context = self.device_context.lock().await;
        let _ = context.stop_event_listener().await;

        Ok(())
    }

    async fn add_sender(&self, tx: Sender<DeviceInfo>) {
        let context = self.device_context.lock().await;
        context
            .add_event_listener(String::from("fms_provider"), tx)
            .await;
    }
}
