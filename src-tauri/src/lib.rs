// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bluetooth;
mod commands;
#[cfg(feature = "e2e")]
pub mod e2e;
mod ipc;
mod ride;

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use log::LevelFilter;
use tauri::{
    App, AppHandle, Builder, Context, Emitter as _, Manager, RunEvent, Runtime, WindowEvent,
};
use tauri_plugin_log::{self, Target, TargetKind};
use fiets_workout::runner::Phase;
use fiets_store::{
    error::StoreError, intervals::IntervalsLinks, last_devices::LastDevices,
    recording_journal::WorkoutJournal, recovery::Recovery, Store,
};

use app::{
    channels::{
        manage_channels, AppErrorChannel, BluetoothStatusChannel, MeasurementChannel,
        RecordingChannel,
    },
    emitters::{spawn_emitters, spawn_intervals_emitter, spawn_sync_emitter},
    events::QUIT_REQUESTED,
    intervals::IntervalsService,
    quit_requests::QuitRequests,
    sync::{CloudClients, SyncService},
    vault::{TokenVault, VaultEntry},
    reconnects::Reconnects,
    recovered_rides::RecoveredRides,
    screen::{is_riding, keep_screen_on_while_riding, ScreenAwake},
    session::{self, reconnect_last_devices, set_up_bluetooth, TrainerSlots},
    state::Slot,
};
use bluetooth::{device_context::DeviceContext, discovery::DeviceDiscovery};
use commands::{
    app::{quit_app, quit_request_shown},
    app_errors::take_pending_app_errors,
    built_in::{
        get_built_in_workout, list_built_in_workouts, plan_built_in_workout, save_built_in_workout,
        select_built_in_workout, set_planned_workout_length, set_workout_length,
    },
    device::{
        connect_to_device, connect_to_heart_rate_monitor, disconnect_from_device,
        disconnect_from_heart_rate_monitor, get_bluetooth_status, get_devices, get_devices_in_use,
        get_discovered_devices, get_reconnect_status, start_device_discovery, stop_device_discovery,
        stop_reconnecting,
    },
    export::export_data,
    intervals::{
        cancel_connect_intervals, connect_intervals, disconnect_intervals, get_intervals_status,
        sync_intervals, upload_completed_workout,
    },
    sync::{
        cancel_connect_sync, connect_sync, disconnect_sync, get_sync_status, keep_sync_profile,
        remove_sync_device, rename_sync_device, sync_now,
    },
    history::{
        delete_completed_workout, find_completed_workout, get_completed_workout,
        list_completed_workouts, set_perceived_effort, take_recovered_rides,
    },
    library::{
        copy_workout_to_library, create_workout, delete_workout, get_workout, import_workout,
        list_workouts, rename_workout, select_workout, update_workout,
    },
    plan::{
        delete_planned_workout, list_planned_workouts, plan_workout, reschedule_planned_workout,
        select_planned_workout, set_planned_workout_note,
    },
    profile::{get_user_profile, save_user_profile},
    trainer::set_target_power,
    workout::{
        extend_workout_step, get_live_recording, get_selected_workout, get_workout_status,
        pause_workout, repeat_workout_step, resume_workout, set_workout_erg_off,
        set_workout_intensity, set_workout_step_held, set_workout_step_offset, skip_workout_step,
        start_workout, stop_workout,
    },
};
use ride::{
    heart_rate_monitor::HeartRateMonitor,
    recordings::{RecorderSetup, Recordings},
    trainer::Trainer,
    workout::WorkoutState,
};

/**
 * How long the exit hook may take to stop the workout, release the trainer and disconnect it
 * and the heart rate monitor.
 */
const EXIT_TIMEOUT: Duration = Duration::from_secs(3);

/**
 * The database file in the app data folder. Debug builds use their own, so `tauri dev` never
 * touches the real one.
 */
const DATABASE_FILE: &str = if cfg!(debug_assertions) {
    "fiets-dev.db"
} else {
    "fiets.db"
};

/**
 * Panics in spawned tasks don't exit the app, they end the task. Log them through the log
 * plugin so they show up in the webview console and log output, not only on stderr.
 */
fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("Panic: {info}");
        default_hook(info);
    }));
}

/**
 * Runs Tauri's async work (commands, the emitters, every task they spawn) on a runtime whose
 * threads are attached to the JVM, which btleplug needs on Android. Only the first `run` of the
 * process sets it; without it Tauri makes its own, and Bluetooth calls fail.
 */
#[cfg(target_os = "android")]
fn use_attached_runtime() {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    if RUNTIME.get().is_some() {
        return;
    }
    match bluetooth::android::attached_runtime() {
        Ok(runtime) => {
            tauri::async_runtime::set(runtime.handle().clone());
            let _ = RUNTIME.set(runtime);
        }
        Err(e) => log::error!("Could not create the runtime for Bluetooth: {e}"),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = fix_path_env::fix();
    install_panic_hook();
    #[cfg(target_os = "android")]
    use_attached_runtime();

    let builder = tauri::Builder::default();
    // First, so a second start never opens the database or Bluetooth: it only brings the
    // running app forward and exits. Two instances would record into the same database.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        focus_main_window(app);
    }));
    // Android's Bluetooth state and permissions (which btleplug doesn't handle there), the
    // token vault and the screen.
    #[cfg(target_os = "android")]
    let builder = app::android::plugins()
        .into_iter()
        .fold(builder, |builder, plugin| builder.plugin(plugin));
    let builder = builder
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(
            tauri_plugin_log::Builder::default()
                .level(LevelFilter::Debug)
                .clear_targets()
                .targets([
                    Target::new(TargetKind::Webview),
                    Target::new(TargetKind::Stdout),
                ])
                .build(),
        );
    let result = build_app(builder, Setup::for_app(), tauri::generate_context!());

    let app = match result {
        Ok(app) => app,
        Err(e) => {
            log::error!("Error while running tauri application: {e}");
            std::process::exit(1);
        }
    };
    app.run(|handle, event| match event {
        RunEvent::WindowEvent {
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } => {
            if ask_before_quitting(handle) {
                api.prevent_close();
            }
        }
        // Quitting another way (Cmd+Q). `quit_app`'s own exit has a code.
        RunEvent::ExitRequested {
            code: None, api, ..
        } => {
            if ask_before_quitting(handle) {
                api.prevent_exit();
            }
        }
        RunEvent::Exit => on_exit(handle),
        RunEvent::Resumed => on_resumed(handle),
        _ => {}
    });
}

/**
 * Whether quitting waits for the rider to confirm it: while riding, a closed window would end
 * the workout. Tells the frontend to ask (`QUIT_REQUESTED`), which says it shows the question
 * (`quit_request_shown`). Quits without a frontend to ask: the emit failed, or an earlier
 * question went unseen (`QuitRequests`).
 */
fn ask_before_quitting<R: Runtime>(handle: &AppHandle<R>) -> bool {
    let riding = handle
        .try_state::<WorkoutState>()
        .is_some_and(|workout| is_riding(workout.progress().as_ref()));
    if !riding {
        return false;
    }
    let ask = handle
        .try_state::<QuitRequests>()
        .is_some_and(|requests| requests.ask(std::time::Instant::now()));
    if !ask {
        log::warn!("The frontend didn't show the question before quitting, quitting.");
        return false;
    }
    match handle.emit(QUIT_REQUESTED, ()) {
        Ok(()) => {
            log::info!("Asked to quit while riding: asking the rider first");
            true
        }
        Err(e) => {
            log::warn!("Could not ask the rider before quitting, quitting. {e}");
            false
        }
    }
}

/**
 * Back in front (on a phone: the rider switched back): Android cut a background app off the
 * network, so a round that ran meanwhile failed. Sync and look at intervals.icu now rather
 * than show that error until the next round.
 */
fn on_resumed<R: Runtime>(handle: &AppHandle<R>) {
    log::info!("Back in front: syncing soon");
    if let Some(sync) = handle.try_state::<SyncService>() {
        sync.sync_soon();
    }
    if let Some(intervals) = handle.try_state::<IntervalsService>() {
        intervals.resumed();
    }
}

/**
 * How the app is set up: its own way, or the e2e server's (`e2e.rs`), which keeps its database
 * where the tests say, never talks to intervals.icu and leaves Bluetooth alone until a command
 * asks for it.
 */
pub(crate) struct Setup {
    database: DatabaseFile,
    intervals: IntervalsSetup,
    /** Set Bluetooth up at once and connect the last run's devices again */
    bluetooth: bool,
}

/** Where the database file is */
pub(crate) enum DatabaseFile {
    /** `DATABASE_FILE` in the app data folder */
    AppData,
    #[cfg_attr(not(feature = "e2e"), allow(dead_code))]
    At(PathBuf),
}

/** Which intervals.icu service the app has */
#[derive(Clone, Copy)]
pub(crate) enum IntervalsSetup {
    /** `IntervalsService::for_app`, the token in the OS's vault */
    App,
    /** `IntervalsService::unconfigured`: can't connect, the token in memory */
    #[cfg(feature = "e2e")]
    Unconfigured,
}

impl Setup {
    fn for_app() -> Setup {
        Setup {
            database: DatabaseFile::AppData,
            intervals: IntervalsSetup::App,
            bluetooth: true,
        }
    }
}

/**
 * Builds the app from `builder` (with its plugins): its state, its background tasks and its
 * commands, set up as `setup` says.
 */
pub(crate) fn build_app<R: Runtime>(
    builder: Builder<R>,
    setup: Setup,
    context: Context<R>,
) -> tauri::Result<App<R>> {
    builder
        .setup(move |app| {
            set_up(app, &setup);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_bluetooth_status,
            get_devices,
            get_discovered_devices,
            set_target_power,
            connect_to_device,
            disconnect_from_device,
            connect_to_heart_rate_monitor,
            disconnect_from_heart_rate_monitor,
            get_devices_in_use,
            get_reconnect_status,
            stop_reconnecting,
            start_device_discovery,
            stop_device_discovery,
            import_workout,
            copy_workout_to_library,
            create_workout,
            update_workout,
            get_workout,
            list_workouts,
            rename_workout,
            select_workout,
            delete_workout,
            list_built_in_workouts,
            get_built_in_workout,
            select_built_in_workout,
            save_built_in_workout,
            plan_built_in_workout,
            set_workout_length,
            set_planned_workout_length,
            plan_workout,
            list_planned_workouts,
            reschedule_planned_workout,
            set_planned_workout_note,
            delete_planned_workout,
            select_planned_workout,
            get_user_profile,
            save_user_profile,
            start_workout,
            stop_workout,
            pause_workout,
            resume_workout,
            set_workout_intensity,
            set_workout_step_offset,
            set_workout_erg_off,
            skip_workout_step,
            extend_workout_step,
            set_workout_step_held,
            repeat_workout_step,
            get_workout_status,
            get_selected_workout,
            get_live_recording,
            list_completed_workouts,
            get_completed_workout,
            find_completed_workout,
            set_perceived_effort,
            delete_completed_workout,
            take_recovered_rides,
            export_data,
            get_intervals_status,
            connect_intervals,
            cancel_connect_intervals,
            disconnect_intervals,
            sync_intervals,
            upload_completed_workout,
            get_sync_status,
            connect_sync,
            cancel_connect_sync,
            disconnect_sync,
            sync_now,
            rename_sync_device,
            remove_sync_device,
            keep_sync_profile,
            take_pending_app_errors,
            quit_app,
            quit_request_shown
        ])
        .build(context)
}

/**
 * Manages the app's state and starts its background tasks.
 */
fn set_up<R: Runtime>(app: &mut App<R>, setup: &Setup) {
    log::debug!("Initializing app state.");
    app.manage(WorkoutState::default());
    app.manage(QuitRequests::default());
    let receivers = manage_channels(app);

    // Services that can be missing (no Bluetooth adapter, no trainer yet) or replaced
    // live in slots, so commands return an AppError instead of panicking.
    app.manage(Slot::<DeviceContext>::default());
    app.manage(Slot::<DeviceDiscovery>::default());
    app.manage(Slot::<Trainer>::default());
    app.manage(Slot::<HeartRateMonitor>::default());

    spawn_emitters(app.handle(), receivers);

    // Opening the database happens on its worker thread and never fails setup. Ask for
    // its schema version once, so a problem with it is reported right away, then
    // recover the recordings an earlier run left behind.
    let store = open_store(app, &setup.database);
    app.manage(store.library.clone());
    app.manage(store.profiles.clone());
    app.manage(store.plans.clone());
    app.manage(store.history.clone());
    app.manage(store.recovery.clone());
    app.manage(RecoveredRides::new());
    app.manage(store.last_devices.clone());
    app.manage(intervals_service(app, setup.intervals, store.intervals.clone()));
    app.manage(sync_service(app, setup.intervals, &store));
    app.manage(Recordings::new(RecorderSetup {
        journal: Arc::new(store.journal.clone()),
        measurements: app.state::<MeasurementChannel>().sender.clone(),
        errors: app.state::<AppErrorChannel>().store_errors(),
        live_updates: app.state::<RecordingChannel>().sender.clone(),
    }));
    let store_errors = app.state::<AppErrorChannel>().sender.clone();
    let recovery_handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        let (recovered, errors) = check_and_recover(&store).await;
        recovery_handle.state::<RecoveredRides>().set(recovered);
        for e in errors {
            log::error!("{e}");
            if store_errors.send(e.into()).await.is_err() {
                log::warn!("Could not report the error, error channel closed");
            }
        }
    });

    // Uploads the rides and keeps the plans in step with intervals.icu, once connected.
    // A ride that ends is saved within a few seconds, then uploaded.
    let intervals = app.state::<IntervalsService>().inner().clone();
    spawn_intervals_emitter(app.handle(), &intervals);
    follow_workout_ends(&app.state::<WorkoutState>(), intervals.clone());
    tauri::async_runtime::spawn(intervals.clone().run());

    // Syncs with the rider's other devices, once they turned it on. What another device
    // changed may change the plans on intervals.icu too.
    let sync = app.state::<SyncService>().inner().clone();
    spawn_sync_emitter(app.handle(), &sync);
    sync.on_merged(Arc::new(move || intervals.sync_soon()));
    let progress = app.state::<WorkoutState>().progress_changes();
    sync.pause_while(Arc::new(move || is_riding(progress.borrow().as_ref())));
    tauri::async_runtime::spawn(sync.run());

    if let Some(screen) = screen_awake(app) {
        let progress = app.state::<WorkoutState>().progress_changes();
        tauri::async_runtime::spawn(keep_screen_on_while_riding(progress, screen));
    }

        // Set up Bluetooth eagerly, which also starts following its status. While it fails,
        // the app keeps running and it is tried again, as is every Bluetooth command. Then
        // connect the devices of the last run again.
    if setup.bluetooth {
        let bluetooth_handle = app.handle().clone();
        let bluetooth_errors = app.state::<AppErrorChannel>().sender.clone();
        tauri::async_runtime::spawn(async move {
            let device_context = bluetooth_handle.state::<Slot<DeviceContext>>();
            let status = bluetooth_handle.state::<BluetoothStatusChannel>();
            set_up_bluetooth(&device_context, &status, |e| {
                if bluetooth_errors.try_send(e).is_err() {
                    log::warn!("Could not report the error, error channel full or closed");
                }
            })
            .await;
            reconnect_last_devices(
                &bluetooth_handle.state::<LastDevices>(),
                &bluetooth_handle.state::<Reconnects>(),
                &device_context,
                &status,
                TrainerSlots {
                    trainer: &bluetooth_handle.state::<Slot<Trainer>>(),
                    heart_rate_monitor: &bluetooth_handle.state::<Slot<HeartRateMonitor>>(),
                    workout_state: &bluetooth_handle.state::<WorkoutState>(),
                },
                &bluetooth_handle.state::<MeasurementChannel>(),
                &bluetooth_handle.state::<AppErrorChannel>(),
            )
            .await;
        });
    }
}

/**
 * Tells intervals.icu's uploads when a workout ends, so its ride goes up once it is saved.
 */
fn follow_workout_ends(workout_state: &WorkoutState, intervals: IntervalsService) {
    let mut progress = workout_state.progress_changes();
    tauri::async_runtime::spawn(async move {
        let mut was_active = false;
        while progress.changed().await.is_ok() {
            let active = progress
                .borrow_and_update()
                .as_ref()
                .is_some_and(|p| matches!(p.phase, Phase::Running | Phase::Paused));
            if was_active && !active {
                intervals.rides_changed();
            }
            was_active = active;
        }
    });
}

/**
 * The sync service `setup` asks for: the build's registrations and the keychain, or for the
 * e2e server, a folder only and the token in memory.
 */
fn sync_service<R: Runtime>(app: &App<R>, setup: IntervalsSetup, store: &Store) -> SyncService {
    match setup {
        IntervalsSetup::App => SyncService::new(
            store.sync.clone(),
            token_vault(app, VaultEntry::CloudSync),
            CloudClients::from_build(),
        ),
        #[cfg(feature = "e2e")]
        IntervalsSetup::Unconfigured => SyncService::new(
            store.sync.clone(),
            Arc::new(app::vault::MemoryVault::default()),
            CloudClients {
                folder: true,
                ..CloudClients::default()
            },
        ),
    }
}

/**
 * Brings the running app forward when it is started again.
 */
#[cfg(desktop)]
fn focus_main_window(app: &AppHandle) {
    log::info!("Fiets was started again; showing the running one instead.");
    let Some(window) = app.get_webview_window("main") else {
        log::warn!("There is no main window to show");
        return;
    };
    let shown = window
        .unminimize()
        .and_then(|()| window.show())
        .and_then(|()| window.set_focus());
    if let Err(e) = shown {
        log::warn!("Could not show the main window: {e}");
    }
}

/**
 * What keeps the screen on during a ride: the `keepawake` crate on desktop, the app's plugin on
 * Android. Nothing on iOS yet.
 */
fn screen_awake<R: Runtime>(app: &App<R>) -> Option<Arc<dyn ScreenAwake>> {
    #[cfg(desktop)]
    {
        let _ = app;
        Some(Arc::new(app::screen::DesktopScreen::default()))
    }
    #[cfg(target_os = "android")]
    return app::android::screen(app);
    #[cfg(target_os = "ios")]
    {
        let _ = app;
        None
    }
}

/**
 * Where a secret is kept: the OS keychain, which the `keyring` crate reaches everywhere but on
 * Android, where the app's plugin keeps it with a Keystore key.
 */
fn token_vault<R: Runtime>(app: &App<R>, entry: VaultEntry) -> Arc<dyn TokenVault> {
    #[cfg(target_os = "android")]
    return app::android::token_vault(app, entry);
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Arc::new(app::vault::KeyringVault(entry))
    }
}

/** The intervals.icu service `setup` asks for, over the store's `links` */
fn intervals_service<R: Runtime>(
    app: &App<R>,
    setup: IntervalsSetup,
    links: IntervalsLinks,
) -> IntervalsService {
    match setup {
        IntervalsSetup::App => IntervalsService::for_app(links, token_vault(app, VaultEntry::Intervals)),
        #[cfg(feature = "e2e")]
        IntervalsSetup::Unconfigured => IntervalsService::unconfigured(links),
    }
}

/**
 * The store in `database`. Without the app data folder it is unavailable: every call fails,
 * saying why, and the rest of the app works as before.
 */
fn open_store<R: Runtime>(app: &App<R>, database: &DatabaseFile) -> Store {
    let errors = app.state::<AppErrorChannel>().store_errors();
    if let DatabaseFile::At(file) = database {
        return Store::open(file.clone(), errors);
    }
    match app.path().app_data_dir() {
        Ok(folder) => Store::open(folder.join(DATABASE_FILE), errors),
        Err(e) => {
            log::error!("No app data folder for the database: {e}");
            Store::unavailable(e.to_string())
        }
    }
}

/**
 * Opens the database and recovers the workouts an earlier run was recording when it ended.
 * Returns how many it recovered, and what went wrong.
 */
async fn check_and_recover(store: &Store) -> (usize, Vec<StoreError>) {
    match store.schema_version().await {
        Ok(version) => log::info!("Opened the database, schema version {version}"),
        Err(e) => return (0, vec![e]),
    }
    match store.recovery.recover().await {
        Ok(recovery) => {
            if !recovery.recovered.is_empty() {
                log::info!("Recovered {} workouts", recovery.recovered.len());
            }
            (recovery.recovered.len(), recovery.failed)
        }
        Err(e) => (0, vec![e]),
    }
}

/**
 * Leaves the trainer as another app would expect it: no workout setting targets, out of ERG,
 * not controlled and disconnected. Disconnects the heart rate monitor too. Runs on the main
 * thread, outside the async runtime, so it may block on it. Gives up after `EXIT_TIMEOUT`, so a
 * hanging trainer can't keep the app open.
 */
fn on_exit(handle: &AppHandle) {
    log::info!("Exiting, shutting the session down.");
    let workout_state = handle.state::<WorkoutState>();
    let recordings = handle.state::<Recordings<WorkoutJournal>>();
    let trainer = handle.state::<Slot<Trainer>>();
    let heart_rate_monitor = handle.state::<Slot<HeartRateMonitor>>();
    let discovery = handle.state::<Slot<DeviceDiscovery>>();
    let recovery = handle.state::<Recovery>();
    let shutdown = session::shutdown(
        &workout_state,
        &recordings,
        &trainer,
        &heart_rate_monitor,
        &discovery,
        &*recovery,
    );

    if block_on_within(EXIT_TIMEOUT, shutdown).is_none() {
        log::warn!("Shutting the session down timed out");
    }
}

/**
 * Runs `future` on the async runtime from a thread outside it, giving up after `limit` (`None`).
 * The timeout is made inside the runtime: tokio's timer panics when it is made outside one.
 */
fn block_on_within<T>(limit: Duration, future: impl Future<Output = T>) -> Option<T> {
    tauri::async_runtime::block_on(async move { tokio::time::timeout(limit, future).await.ok() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_future_run_from_outside_the_runtime_finishes() {
        let result = block_on_within(Duration::from_secs(5), async {
            tokio::time::sleep(Duration::from_millis(10)).await;
            7
        });

        assert_eq!(result, Some(7));
    }

    #[test]
    fn a_future_that_hangs_is_given_up_on() {
        let result = block_on_within(Duration::from_millis(50), std::future::pending::<()>());

        assert_eq!(result, None);
    }
}
