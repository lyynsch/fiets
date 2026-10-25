use tauri::{AppHandle, Emitter as _, Manager as _};
use tokio::sync::{mpsc::Receiver, watch};
use velo_ftms::gatt::GattPeripheral;

use crate::{
    bluetooth::{device_context::DeviceInfo, device_list::DeviceList, dto::BluetoothDevice},
    ride::{trainer::Trainer, workout::WorkoutState},
};

use super::{
    channels::Receivers,
    events::{APP_ERROR, BLUETOOTH_STATUS, DEVICE_INFO, RIDE_DATA, WORKOUT_STATUS},
    state::Slot,
};

/**
 * Starts one task per channel that emits what it receives to the frontend. They run until
 * the app exits. Called from `setup`, which has no runtime context, hence
 * `tauri::async_runtime::spawn`.
 */
pub fn spawn_emitters(handle: &AppHandle, receivers: Receivers) {
    let Receivers {
        mut ride_data,
        device_info,
        mut app_errors,
        mut bluetooth_status,
    } = receivers;

    let app_error_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(app_error) = app_errors.recv().await {
            if let Err(e) = app_error_handle.emit(APP_ERROR, &app_error) {
                log::error!("Failed to emit app error '{app_error}': {e}");
            }
        }
    });

    // A watch, like the Bluetooth status: progress that comes in faster than it's emitted is
    // skipped, the latest is always emitted.
    let workout_handle = handle.clone();
    let mut workout_progress = handle.state::<WorkoutState>().progress_changes();
    tauri::async_runtime::spawn(async move {
        while workout_progress.changed().await.is_ok() {
            let Some(progress) = workout_progress.borrow_and_update().clone() else {
                continue;
            };
            if let Err(e) = workout_handle.emit(WORKOUT_STATUS, progress) {
                log::error!("Failed to emit the workout status: {e}");
            }
        }
    });

    // A watch only keeps the latest status, so a quick off and on can reach the frontend as
    // just "on". That is all it needs to show.
    let bluetooth_status_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        while bluetooth_status.changed().await.is_ok() {
            let status = *bluetooth_status.borrow_and_update();
            if let Err(e) = bluetooth_status_handle.emit(BLUETOOTH_STATUS, status) {
                log::error!("Failed to emit the Bluetooth status: {e}");
            }
        }
    });

    let ride_data_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(ride_data) = ride_data.recv().await {
            if let Err(e) = ride_data_handle.emit(RIDE_DATA, ride_data) {
                log::error!("Failed to emit ride data: {e}");
            }
        }
    });

    let device_info_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        let trainers = device_info_handle.state::<Slot<Trainer>>();
        follow_devices(device_info, &trainers, |devices| {
            if let Err(e) = device_info_handle.emit(DEVICE_INFO, devices) {
                log::error!("Failed to emit device info: {e}");
            }
        })
        .await;
    });
}

/**
 * Keeps the list of discovered devices and passes it to `emit` whenever it changes: discovery
 * reports a device or something new about it, or the trainer's device connects or disconnects
 * (the trainer is replaced, or its link goes up or down). Runs until `device_info` closes.
 */
async fn follow_devices<P: GattPeripheral>(
    mut device_info: Receiver<DeviceInfo<P::Id>>,
    trainers: &Slot<Trainer<P>>,
    emit: impl Fn(Vec<BluetoothDevice>),
) {
    let mut devices = DeviceList::new();
    let mut trainer_changes = trainers.changes();
    let mut link_up = trainers
        .get()
        .await
        .map(|trainer| trainer.link_up_changes());
    loop {
        let found = tokio::select! {
            info = device_info.recv() => match info {
                Some(info) => Some(info),
                None => break,
            },
            changed = trainer_changes.changed() => {
                if changed.is_err() {
                    break;
                }
                link_up = trainers.get().await.map(|trainer| trainer.link_up_changes());
                None
            }
            () = link_change(&mut link_up) => None,
        };

        let trainer = trainers.get().await;
        let is_connected = |id: &P::Id| {
            trainer
                .as_ref()
                .is_some_and(|trainer| trainer.is_connected_to(id))
        };
        let mut changed = false;
        if let Some(info) = found {
            let device =
                BluetoothDevice::new(&info.id, info.name, is_connected(&info.id), info.address);
            changed |= devices.update(info.id, device);
        }
        changed |= devices.set_connected(is_connected);
        if changed {
            emit(devices.devices());
        }
    }
}

/**
 * Waits until the trainer's link goes up or down. Never ready without a trainer, or once its
 * FMS is gone.
 */
async fn link_change(link_up: &mut Option<watch::Receiver<bool>>) {
    let Some(receiver) = link_up else {
        return std::future::pending().await;
    };
    if receiver.changed().await.is_err() {
        *link_up = None;
        std::future::pending::<()>().await;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use btleplug::api::BDAddr;
    use tokio::sync::mpsc;
    use tokio::time::{sleep, timeout};
    use velo_ftms::fitness_machine_service::FitnessMachineService;
    use velo_ftms::testing::{fitness_machine_service, FakePeripheral};

    use super::*;

    /** Every list `follow_devices` emitted. */
    type Emitted = Arc<Mutex<Vec<Vec<BluetoothDevice>>>>;

    #[tokio::test(start_paused = true)]
    async fn the_trainer_s_device_is_connected_while_the_trainer_s_link_is_up() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let trainers = Arc::new(Slot::default());
            let (infos, emitted) = follow(&trainers);

            infos.send(advertising(peripheral.id())).await.unwrap();
            until(|| connected(&emitted) == Some(false)).await;

            trainers.replace(Some(trainer_on(&peripheral).await)).await;
            until(|| connected(&emitted) == Some(true)).await;

            // After the supervisor's first check, which would reconnect right away.
            sleep(Duration::from_millis(10)).await;
            peripheral.drop_link();
            until(|| connected(&emitted) == Some(false)).await;
            until(|| connected(&emitted) == Some(true)).await;

            trainers.replace(None).await;
            until(|| connected(&emitted) == Some(false)).await;
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn another_device_is_not_connected() {
        guard(async {
            let peripheral = FakePeripheral::new().with_control_point_responder();
            let trainers = Arc::new(Slot::default());
            trainers.replace(Some(trainer_on(&peripheral).await)).await;
            let (infos, emitted) = follow(&trainers);

            infos.send(advertising("other-trainer")).await.unwrap();

            until(|| connected(&emitted) == Some(false)).await;
        })
        .await;
    }

    /**
     * Runs `follow_devices` on `trainers`. Returns where to send device infos, and every list
     * it emitted.
     */
    fn follow(
        trainers: &Arc<Slot<Trainer<FakePeripheral>>>,
    ) -> (mpsc::Sender<DeviceInfo<&'static str>>, Emitted) {
        let (infos, infos_rx) = mpsc::channel(8);
        let emitted = Arc::new(Mutex::new(vec![]));
        let (trainers, sink) = (trainers.clone(), emitted.clone());
        tokio::spawn(async move {
            follow_devices(infos_rx, &trainers, |devices| {
                sink.lock().unwrap().push(devices)
            })
            .await;
        });
        (infos, emitted)
    }

    /**
     * Whether the one device in the last emitted list is connected.
     */
    fn connected(emitted: &Mutex<Vec<Vec<BluetoothDevice>>>) -> Option<bool> {
        let emitted = emitted.lock().unwrap();
        let devices = emitted.last()?;
        assert_eq!(devices.len(), 1, "{devices:?}");
        Some(devices[0].is_connected)
    }

    fn advertising(id: &'static str) -> DeviceInfo<&'static str> {
        DeviceInfo {
            id,
            name: Some(String::from("KICKR")),
            address: BDAddr::default(),
            services: vec![],
            service_data: HashMap::new(),
        }
    }

    async fn trainer_on(peripheral: &FakePeripheral) -> Trainer<FakePeripheral> {
        let fms =
            FitnessMachineService::new(peripheral.clone(), fitness_machine_service()).unwrap();
        Trainer::setup(fms, mpsc::channel(8).0, Arc::new(|_| {}))
            .await
            .unwrap()
    }

    async fn until(condition: impl Fn() -> bool) {
        while !condition() {
            sleep(Duration::from_millis(10)).await;
        }
    }

    /**
     * Fails a test that deadlocks instead of hanging the suite.
     */
    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(60), test)
            .await
            .expect("deadlock or hang");
    }
}
