use crate::bluetooth::connectivity::ConnectionError;
use crate::bluetooth::device_context::{self, get_or_create_context, DeviceContext, DeviceInfo};
use crate::error::{AppError, AppResult};
use crate::state::Slot;
use btleplug::api::CentralEvent;
use std::sync::Arc;
use tokio::sync::mpsc::{channel, Receiver, Sender};
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use super::advertisement::advertises_indoor_bike;

static FMS_LOGGER_TARGET: &str = "FMS PROVIDER";

/**
 * Returns the FMS provider, creating it (and the device context it needs) on first use.
 */
pub async fn get_or_create_provider(
    slot: &Slot<FmsProvider>,
    device_context: &Slot<DeviceContext>,
) -> AppResult<FmsProvider> {
    slot.get_or_try_init(|| async {
        let device_context = get_or_create_context(device_context).await?;
        Ok::<_, AppError>(FmsProvider::new(device_context))
    })
    .await
}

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
    ) -> Result<(), ConnectionError> {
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
            log::debug!(target: &FMS_LOGGER_TARGET, "Failed to start FMS discovery. {:?}", e);
            *self.token.write().await = None;
            return Err(e);
        }

        let t = token.child_token();
        tauri::async_runtime::spawn(async move {
            loop {
                let device_info = tokio::select! {
                    _ = t.cancelled() => break,
                    device_info = rx.recv() => device_info,
                };
                let Some(device_info) = device_info else {
                    break;
                };
                log::debug!(target: &FMS_LOGGER_TARGET, "Got device info {:?}", device_info);

                if advertises_indoor_bike(&device_info.service_data, &device_info.services) {
                    log::info!(target: &FMS_LOGGER_TARGET, "Found FMS device {:?}", device_info.id);
                    if let Err(e) = device_event_handler.send(device_info).await {
                        log::warn!(target: &FMS_LOGGER_TARGET, "Failed to send device info for device {:?}", e.0.id);
                    }
                }
            }
            log::debug!(target: &FMS_LOGGER_TARGET, "Scanning was cancelled");
        });

        Ok(())
    }

    pub async fn stop_fms_discovery(&self) {
        log::debug!(target: &FMS_LOGGER_TARGET, "Cancelling fms discovery");

        let Some(token) = self.token.write().await.take() else {
            log::debug!(target: &FMS_LOGGER_TARGET, "Cannot cancel, no token is set");
            return;
        };
        token.cancel();

        let context = self.device_context.lock().await;
        context.stop_event_listener().await;
    }

    async fn add_sender(&self, tx: Sender<DeviceInfo>) {
        let context = self.device_context.lock().await;
        context
            .add_event_listener(String::from("fms_provider"), tx)
            .await;
    }
}
