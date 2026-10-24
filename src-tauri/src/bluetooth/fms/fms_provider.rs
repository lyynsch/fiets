use crate::bluetooth::connectivity::ConnectionError;
use crate::bluetooth::device_context::{DeviceContext, DeviceInfo};
use std::sync::Arc;
use tokio::sync::mpsc::{channel, Sender};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use super::advertisement::advertises_indoor_bike;

static FMS_LOGGER_TARGET: &str = "FMS PROVIDER";

#[derive(Debug, Clone)]
pub struct FmsProvider {
    device_context: Arc<Mutex<DeviceContext>>,
    // Set while discovery runs. Held for the whole start and stop, so a stop waits for a start
    // in progress instead of finding no token and leaving the scan on. Lock order: `token`,
    // then `device_context`.
    token: Arc<Mutex<Option<CancellationToken>>>,
}

impl FmsProvider {
    pub fn new(device_context: DeviceContext) -> FmsProvider {
        FmsProvider {
            device_context: Arc::new(Mutex::new(device_context)),
            token: Arc::new(Mutex::new(Option::None)),
        }
    }

    pub async fn start_fms_discovery(
        &self,
        device_event_handler: Sender<DeviceInfo>,
    ) -> Result<(), ConnectionError> {
        // Held until discovery runs. Starting is short: the event stream and starting the scan,
        // each bounded by `DeviceContext`.
        let mut token_opt = self.token.lock().await;
        if token_opt.is_some() {
            log::debug!(target: &FMS_LOGGER_TARGET, "Token already set, already scanning");
            return Ok(());
        }
        log::debug!(target: &FMS_LOGGER_TARGET, "Got token");

        let token = CancellationToken::new();

        let (tx, mut rx) = channel::<DeviceInfo>(32);
        log::debug!(target: &FMS_LOGGER_TARGET, "Created channel");

        self.add_sender(tx).await;
        log::debug!(target: &FMS_LOGGER_TARGET, "Added sender");

        let context = self.device_context.lock().await;
        if let Err(e) = context.start_event_listener().await {
            log::debug!(target: &FMS_LOGGER_TARGET, "Failed to start FMS discovery. {:?}", e);
            return Err(e);
        }
        drop(context);
        *token_opt = Some(token.clone());

        let t = token.child_token();
        tokio::spawn(async move {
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
                    if let Err(e) = device_event_handler.try_send(device_info) {
                        log::warn!(target: &FMS_LOGGER_TARGET, "Dropping device info: {e}");
                    }
                }
            }
            log::debug!(target: &FMS_LOGGER_TARGET, "Scanning was cancelled");
        });

        Ok(())
    }

    pub async fn stop_fms_discovery(&self) {
        log::debug!(target: &FMS_LOGGER_TARGET, "Cancelling fms discovery");

        // Waits for a start in progress.
        let mut token_opt = self.token.lock().await;
        let Some(token) = token_opt.take() else {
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
