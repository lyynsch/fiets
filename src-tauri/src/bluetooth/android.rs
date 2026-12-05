//! btleplug on Android. Its backend (droidplug) is half Java, which the APK carries
//! (`gen/android/app/build.gradle.kts`), and talks to it through JNI, which asks two things:
//!
//! - It is started from a Java thread before its first use. A thread Rust attaches to the JVM
//!   finds only the system's classes, so btleplug and jni-utils look up their own classes once
//!   from `MainActivity.onCreate` (`initBluetooth`) and keep them.
//! - Every thread that calls it is attached to the JVM. The app's tokio runtime attaches each of
//!   its threads as it starts them ([`attached_runtime`]).
//!
//! droidplug doesn't report the adapter's state either, nor ask for the permissions it needs:
//! the app's [`PlatformBluetooth`] does both.

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use futures::stream::BoxStream;
use jni::{objects::JObject, JNIEnv, JavaVM};
use tokio::runtime::{Builder, Runtime};

use super::adapter_state::BluetoothStatus;
use super::error::BluetoothError;

const LOGGER_TARGET: &str = "Android";

/** How starting btleplug went: set once, by the first `initBluetooth`. */
static STARTED: OnceLock<Result<(), String>> = OnceLock::new();
/** Set once, by the app's setup. */
static PLATFORM: OnceLock<Arc<dyn PlatformBluetooth>> = OnceLock::new();

/**
 * Bluetooth's state and Fiets's access to it, from Android itself: the app's Kotlin plugin.
 * A status is `Unauthorized` while Fiets lacks a permission Bluetooth needs, whatever the
 * adapter's state.
 */
#[async_trait]
pub trait PlatformBluetooth: Send + Sync {
    /** The status now. */
    async fn status(&self) -> BluetoothStatus;
    /**
     * Asks the rider for the permissions Fiets lacks, and returns the status once they
     * answered. Asks at most once per run: later calls return the status, and the rider allows
     * it in the system settings, which the status follows.
     */
    async fn request_access(&self) -> BluetoothStatus;
    /**
     * Each status from now on, as it changes. A new stream takes over: the previous one gets no
     * more statuses.
     */
    fn changes(&self) -> BoxStream<'static, BluetoothStatus>;
}

/**
 * Tells this module where Android's Bluetooth state comes from. Only the first call counts.
 */
pub fn set_platform(platform: Arc<dyn PlatformBluetooth>) {
    if PLATFORM.set(platform).is_err() {
        log::warn!(target: LOGGER_TARGET, "The Bluetooth platform was set already.");
    }
}

/** The platform's Bluetooth, once the app set it. */
pub fn platform() -> Result<&'static Arc<dyn PlatformBluetooth>, BluetoothError> {
    PLATFORM.get().ok_or_else(|| {
        BluetoothError::ManagerUnavailable(String::from("the Bluetooth plugin isn't set up"))
    })
}

/**
 * Asks for access to Bluetooth if Fiets lacks it. Fails while it can't be used: not allowed,
 * no adapter, or the plugin couldn't tell (`Unknown`), as using btleplug without the
 * permissions throws in Java.
 */
pub async fn ensure_access() -> Result<(), BluetoothError> {
    match platform()?.request_access().await {
        BluetoothStatus::On | BluetoothStatus::Off => Ok(()),
        BluetoothStatus::Unauthorized => Err(BluetoothError::PermissionDenied),
        BluetoothStatus::Unavailable => Err(BluetoothError::NoAdapter),
        BluetoothStatus::Unknown => Err(BluetoothError::ManagerUnavailable(String::from(
            "could not check the Bluetooth permissions",
        ))),
    }
}

/**
 * Fails unless a scan can start now: btleplug's throws while Bluetooth is off or not allowed.
 */
pub async fn ensure_scannable() -> Result<(), BluetoothError> {
    match platform()?.status().await {
        BluetoothStatus::On => Ok(()),
        BluetoothStatus::Off => Err(BluetoothError::Off),
        BluetoothStatus::Unknown => Err(BluetoothError::StartScanFailed),
        BluetoothStatus::Unauthorized => Err(BluetoothError::PermissionDenied),
        BluetoothStatus::Unavailable => Err(BluetoothError::NoAdapter),
    }
}

/**
 * Clears a Java exception a failed btleplug call left pending on this thread, logging it. With
 * one pending, the thread's next call into Java aborts the process.
 */
pub fn clear_java_exception() {
    let vm = match java_vm() {
        Ok(vm) => vm,
        Err(e) => {
            log::warn!(target: LOGGER_TARGET, "Can't check for a Java exception: {e}");
            return;
        }
    };
    let env = match vm.get_env() {
        Ok(env) => env,
        Err(e) => {
            log::warn!(target: LOGGER_TARGET, "Can't check for a Java exception: {e}");
            return;
        }
    };
    if env.exception_check().unwrap_or(false) {
        log::warn!(target: LOGGER_TARGET, "Clearing the Java exception a Bluetooth call left");
        // Prints it to logcat, and clears it.
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
}

/**
 * Starts btleplug. `MainActivity.onCreate` calls it before the activity starts the app, on the
 * main thread, so btleplug finds its Java classes. The activity may be created again while the
 * process lives; only the first call starts it. Nothing is logged here (the logger isn't set up
 * yet): [`btleplug_started`] reports the outcome.
 */
#[no_mangle]
pub extern "system" fn Java_dev_fiets_MainActivity_initBluetooth(env: JNIEnv, _activity: JObject) {
    STARTED.get_or_init(|| {
        // jni-utils unwraps when a class is missing; a panic mustn't cross into Java.
        panic::catch_unwind(AssertUnwindSafe(|| start_btleplug(&env))).unwrap_or_else(|_| {
            Err(String::from(
                "starting it panicked; its Java classes may be missing from the app",
            ))
        })
    });
}

/**
 * Whether btleplug was started. Before it is, using it panics: its adapter is a global the start
 * creates.
 */
pub fn btleplug_started() -> Result<(), BluetoothError> {
    match STARTED.get() {
        Some(Ok(())) => Ok(()),
        Some(Err(e)) => {
            log::error!(target: LOGGER_TARGET, "btleplug didn't start: {e}");
            Err(BluetoothError::ManagerUnavailable(e.clone()))
        }
        None => Err(BluetoothError::ManagerUnavailable(String::from(
            "the activity didn't start Bluetooth",
        ))),
    }
}

/**
 * A multi-threaded tokio runtime whose threads, blocking ones included, are attached to the JVM
 * for as long as they run, so btleplug can call Java from any task. The JVM is the one the
 * activity's `create` put in the NDK context before calling the app's `run`.
 */
pub fn attached_runtime() -> io::Result<Runtime> {
    let vm = Arc::new(java_vm()?);
    Builder::new_multi_thread()
        .enable_all()
        .on_thread_start(move || {
            if let Err(e) = vm.attach_current_thread_permanently() {
                log::error!(target: LOGGER_TARGET, "Could not attach a runtime thread to the JVM: {e}");
            }
        })
        .build()
}

fn start_btleplug(env: &JNIEnv) -> Result<(), String> {
    jni_utils::init(env).map_err(|e| format!("jni-utils: {e}"))?;
    btleplug::platform::init(env).map_err(|e| e.to_string())
}

fn java_vm() -> io::Result<JavaVM> {
    let vm = ndk_context::android_context().vm();
    if vm.is_null() {
        return Err(io::Error::other("the NDK context has no JVM"));
    }
    // SAFETY: tao's `create` stored the process's JavaVM pointer in the NDK context, and the JVM
    // lives as long as the process.
    unsafe { JavaVM::from_raw(vm.cast()) }.map_err(io::Error::other)
}
