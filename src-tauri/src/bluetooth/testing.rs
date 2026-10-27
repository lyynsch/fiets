//! Test doubles for the bluetooth layer, shared by its tests and the app layer's.

use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use tokio::sync::mpsc::Sender;
use tokio::sync::Notify;

use super::device_context::{DeviceEventSource, DeviceInfo};
use super::error::BluetoothError;

/**
 * A `DeviceEventSource` without an adapter. It keeps the listener, so a test can `advertise`
 * devices to it while it listens, and it counts starts and stops. Clones share their state.
 * Its device ids are numbers.
 */
#[derive(Debug, Clone, Default)]
pub struct FakeDeviceEvents {
    state: Arc<StdMutex<FakeEventsState>>,
    // Releases a start scripted to hang.
    release_start: Arc<Notify>,
}

/**
 * How a `FakeDeviceEvents` answers `start_listening`.
 */
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StartBehaviour {
    #[default]
    Succeed,
    /** Fails with `BluetoothError::Timeout` */
    Fail,
    /** Waits for `release_start`, then succeeds */
    Hang,
}

#[derive(Debug, Default)]
struct FakeEventsState {
    listener: Option<Sender<DeviceInfo<u32>>>,
    listening: bool,
    start: StartBehaviour,
    starts: usize,
    stops: usize,
}

impl FakeDeviceEvents {
    pub fn new() -> FakeDeviceEvents {
        FakeDeviceEvents::default()
    }

    pub fn set_start(&self, behaviour: StartBehaviour) {
        self.state().start = behaviour;
    }

    /**
     * Lets a start scripted with `StartBehaviour::Hang` finish. A release before the start
     * begins is kept for it.
     */
    pub fn release_start(&self) {
        self.release_start.notify_one();
    }

    /**
     * Sends `info` to the listener while listening, like the adapter's event loop. Dropped
     * when the listener is full, like `DeviceContext` does.
     */
    pub fn advertise(&self, info: DeviceInfo<u32>) {
        let state = self.state();
        if let (true, Some(listener)) = (state.listening, &state.listener) {
            let _ = listener.try_send(info);
        }
    }

    /**
     * Ends the events the way an adapter's stream ending does: the listener's channel closes.
     * The scan isn't stopped; that takes a `stop_listening`.
     */
    pub fn end_events(&self) {
        self.state().listener = None;
    }

    pub fn is_listening(&self) -> bool {
        self.state().listening
    }

    /**
     * Whether the listener's receiver is gone, i.e. the task reading it has ended.
     */
    pub fn listener_closed(&self) -> bool {
        self.state().listener.as_ref().is_none_or(Sender::is_closed)
    }

    /** Calls of `start_listening`, failed ones included. */
    pub fn starts(&self) -> usize {
        self.state().starts
    }

    pub fn stops(&self) -> usize {
        self.state().stops
    }

    fn state(&self) -> MutexGuard<'_, FakeEventsState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl DeviceEventSource for FakeDeviceEvents {
    type Id = u32;

    async fn add_listener(&self, _source: String, listener: Sender<DeviceInfo<u32>>) {
        self.state().listener = Some(listener);
    }

    async fn start_listening(&self) -> Result<(), BluetoothError> {
        let behaviour = {
            let mut state = self.state();
            state.starts += 1;
            state.start
        };
        match behaviour {
            StartBehaviour::Succeed => {}
            StartBehaviour::Fail => return Err(BluetoothError::Timeout),
            StartBehaviour::Hang => self.release_start.notified().await,
        }
        self.state().listening = true;
        Ok(())
    }

    async fn stop_listening(&self) {
        let mut state = self.state();
        state.stops += 1;
        state.listening = false;
    }
}
