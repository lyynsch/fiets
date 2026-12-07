use tauri::{AppHandle, Runtime, State};

use crate::{
    app::{error::AppResult, sync::SyncService},
    commands::intervals::open_in_browser,
    ipc::sync::{SyncProviderDto, SyncStatusDto},
};

/**
 * Syncing with the rider's other devices. Changes come as SYNC_STATUS.
 */
#[tauri::command]
pub fn get_sync_status(sync: State<'_, SyncService>) -> SyncStatusDto {
    SyncStatusDto::from(&sync.status())
}

/**
 * Turns syncing on through `provider`: opens its sign-in in the browser and waits (up to
 * 5 min) for the rider to allow Fiets, or for `folder` uses the folder the rider picked. Then
 * syncs. `cancel_connect_sync` stops the wait.
 */
#[tauri::command(async)]
pub async fn connect_sync<R: Runtime>(
    provider: SyncProviderDto,
    folder: Option<String>,
    app: AppHandle<R>,
    sync: State<'_, SyncService>,
) -> AppResult<SyncStatusDto> {
    let status = sync
        .connect(provider.into(), folder, |url| open_in_browser(&app, url))
        .await?;
    Ok(SyncStatusDto::from(&status))
}

#[tauri::command(async)]
pub async fn cancel_connect_sync(sync: State<'_, SyncService>) -> AppResult<()> {
    sync.cancel_connect().await;
    Ok(())
}

/**
 * Turns syncing off on this device: forgets the storage and its token. The data stays.
 */
#[tauri::command(async)]
pub async fn disconnect_sync(sync: State<'_, SyncService>) -> AppResult<SyncStatusDto> {
    let status = sync.disconnect().await?;
    Ok(SyncStatusDto::from(&status))
}

/** Syncs soon */
#[tauri::command]
pub fn sync_now(sync: State<'_, SyncService>) {
    sync.sync_soon();
}

/** Names a device that syncs (this one or another), on every device */
#[tauri::command(async)]
pub async fn rename_sync_device(
    id: String,
    name: String,
    sync: State<'_, SyncService>,
) -> AppResult<SyncStatusDto> {
    let status = sync.rename_device(&id, &name).await?;
    Ok(SyncStatusDto::from(&status))
}

/**
 * Removes another device from syncing, on every device: its files go and are ignored. What it
 * synced stays.
 */
#[tauri::command(async)]
pub async fn remove_sync_device(
    id: String,
    sync: State<'_, SyncService>,
) -> AppResult<SyncStatusDto> {
    let status = sync.remove_device(&id).await?;
    Ok(SyncStatusDto::from(&status))
}

/**
 * After connecting, keeps this device's profile (on every device) or the synced one.
 */
#[tauri::command(async)]
pub async fn keep_sync_profile(
    this_device: bool,
    sync: State<'_, SyncService>,
) -> AppResult<SyncStatusDto> {
    let status = sync.keep_profile(this_device).await?;
    Ok(SyncStatusDto::from(&status))
}
