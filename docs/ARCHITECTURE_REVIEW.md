# Backend architecture review

Review of `src-tauri/` on 2026-10-17 (`main` at `dd315fa`, after the error handling
rework). It covers module separation, app setup, and the async runtime. Protocol (FTMS spec)
deviations are already listed in [`../KNOWN_ISSUES.md`](../KNOWN_ISSUES.md) and only come up here
where they affect the architecture. How the code is structured is described in
[`ARCHITECTURE.md`](ARCHITECTURE.md).

State at review time: `cargo clippy` passes without warnings, 14 unit tests pass. `cargo check
--release` shows **67 warnings** (see [1.6](#16-dead-code-is-hidden-in-debug-builds)). Nothing
BLE related could be exercised without a trainer. Findings about runtime behaviour come from
reading the code, and each says whether it is reachable today or latent.

## Summary

| Area | Verdict |
|---|---|
| App setup | **Sound.** State is complete before commands run, spawns in `setup` use the right runtime, errors and panics are handled. A few loose ends (shutdown, unused plugin). |
| Error handling | **Good.** One `AppError` with stable kinds, tested serialization, background errors have a path to the UI. |
| State model | **Good idea, partly applied.** `Slot<T>` and `Trainer` are the right shape. Replacing a slot doesn't stop what the old value started. |
| Module separation | **Mixed.** Directory layout is reasonable, but dependencies run upward into the crate root, `bluetooth` and `ride` depend on each other, and `FitnessMachineService` has too many jobs. |
| Async runtime | **Works for the happy path, fragile around lifecycle.** Detached tasks that only see cancellation on the next message, a discovery path with heavy work in an emitter, locks held across slow BLE calls, and an inconsistent lock order. |

Top five, in order:

1. A finished workout is never cleared, so a second workout can't be started without
   `stop_workout` ([3.5](#35-a-finished-workout-blocks-the-next-one)).
2. Every FMS advertisement triggers an 8-second rescan inside the event emitter, which can back up
   into the BLE event loop ([3.2](#32-discovery-does-an-8-s-scan-per-event-in-the-emitter)).
3. The Indoor Bike Data task parses *every* notification of the peripheral. This has to change
   before the control point indication fix in KNOWN_ISSUES can work
   ([3.4](#34-one-notification-stream-no-dispatch-by-characteristic)).
4. Replacing the trainer leaves the old workout, stream and connection running
   ([3.6](#36-replacing-the-trainer-doesnt-stop-the-old-ones-tasks)).
5. Dependencies point upward into `lib.rs` and form a `bluetooth ↔ ride` cycle
   ([1.1](#11-feature-modules-depend-on-the-crate-root), [1.2](#12-bluetooth-and-ride-depend-on-each-other)).

---

## What is done well

- **All state is managed in `setup`** and nothing is `manage`d later, so `State<'_, T>` can't
  hit an unmanaged type and Tauri's "second `manage` is ignored" trap is avoided.
- **`Slot<T>`** (`state.rs`) is a small, tested abstraction for "missing or replaceable"
  services. `get_or_try_init` is double-checked, serializes concurrent initializers, and retries
  after a failure, which is exactly what "Bluetooth unavailable at startup" needs.
- **`Trainer`** groups the services of one connected machine so they're created and replaced
  atomically.
- **BLE code doesn't need an `AppHandle` to emit.** Producers send into channels and `lib.rs`
  owns the `emit` calls. This keeps the protocol layer free of Tauri (with one exception, see
  [1.1](#11-feature-modules-depend-on-the-crate-root)) and makes back-pressure explicit.
- **Errors**: one `AppError`, `#[from]` conversions, stable `kind` strings, background errors
  forwarded as `app_error`, clippy denies `unwrap`/`panic!`, panic hook logs, `run()` handles
  the builder error. The Indoor Bike Data parser bounds-checks every read.
- **Correct runtime choice in `setup`**: it uses `tauri::async_runtime::spawn`, because `setup`
  runs on the main thread without a tokio context.
- **tokio locks** are used wherever a guard crosses `.await`.

---

## 1. Module separation

### 1.1 Feature modules depend on the crate root

`bluetooth/commands.rs:9` imports `crate::{DeviceInfoChannel, RideDataChannel}` and
`workout/commands.rs:13` imports `crate::AppErrorChannel`. These structs are defined in `lib.rs`,
which also holds four commands (`start_emit_ibd`, `stop_emit_ibd`, `set_target_power`,
`init_fms`, `lib.rs:41-81`).

`lib.rs` should be the composition root: it depends on modules, not the other way round. Today a
change to app wiring touches every command module, and the ride commands have no home of their own.

**Change:** move the three channel structs to `state.rs` (or a `channels.rs`). Move the four
commands to `ride/commands.rs` and delete `init_fms` (superseded by `connect_to_device` +
`create_fms_for_connected_device`, see [1.4](#14-three-ways-to-find-a-trainer-two-records-of-the-connection)).

### 1.2 `bluetooth` and `ride` depend on each other

- `ride` → `bluetooth::fms` (expected: the domain uses the protocol).
- `bluetooth::commands` → `ride::trainer::Trainer` (`create_fms_for_connected_device` builds a
  `Trainer`, `get_fms_devices` reads one).
- `bluetooth::device_context` (`:20`) and `fitness_machine_service` (`:15`) import
  `ride::ride_data::RideData`. Both imports are unused, but they show the direction leaking.
- `bluetooth::fms::units` (`Power`, `Speed`, …) is used as the domain's vocabulary by `ride` and
  `workout`.

Rust allows cycles inside a crate, so this compiles, but the protocol layer can no longer be
understood or tested without the domain layer.

**Change:** the rule should be *protocol never imports domain*. Move `create_fms_for_connected_device`
and the "is this the trainer's device" logic from `get_fms_devices` into `ride/commands.rs` (that
module is allowed to see both). Move `units.rs` to `ride/units.rs` or a top-level `units.rs`.
Remove the dead imports.

### 1.3 `FitnessMachineService` has too many jobs

`bluetooth/fms/fitness_machine_service.rs` contains:

1. **Discovery**: `find_fitness_machine_service` connects to every known peripheral to probe it
   (`:53`). That is adapter-level work and belongs next to `DeviceContext`.
2. **Connection management**: `connect`, `disconnect`, `is_connected`.
3. **GATT subscription bookkeeping**: `subscribe`, `unsubscribe`, `subscriptions`.
4. **Control point protocol**: `request_control`, `send_command`, `has_control`.
5. **Task and channel policy**: `get_indoor_bike_data` takes a generic mapper and an
   `mpsc::Sender`, spawns a task and owns its cancellation (`:297-355`).

Point 5 is the most problematic. The protocol type decides how data is delivered (task, channel,
mapping), so the ride layer can't, for example, merge split records or add timestamps without
going through a closure.

**Change:** split into

- `FtmsDevice` (protocol): owns the peripheral, `subscribe(characteristic)`, and one
  notification dispatcher (see [3.4](#34-one-notification-stream-no-dispatch-by-characteristic))
  that exposes `indoor_bike_data() -> impl Stream<Item = IndoorBikeData>` and
  `control(ControlPointCommand) -> Result<(), ControlPointError>`, the latter awaiting the
  response indication.
- discovery helpers in `bluetooth/discovery.rs` (or `DeviceContext`).
- `RideDataProvider` (domain) owns the stream task and the channel.

### 1.4 Three ways to find a trainer, two records of the connection

Discovery paths:

| Path | Mechanism |
|---|---|
| `get_fms_devices` | start scan, sleep 8 s, list peripherals, filter by advertised FMS UUID |
| `start_fms_device_listener` | central event stream → `FmsProvider` filter → `DEVICE_INFO` (which then calls `get_fms_devices`) |
| `init_fms` → `find_fitness_machine_service` | connect to every known peripheral and look for FMS |

Connection state is held twice: `Slot<ConnectedFmsDevice>` (set by `connect_to_device`) and
`Slot<Trainer>` (`trainer.fms.peripheral`). `init_fms` sets the trainer without
`ConnectedFmsDevice`, so `create_fms_for_connected_device` and `get_connected_fms_device` can
disagree about which device is connected.

**Change:** keep the event-driven path only. The listener maintains a `HashMap<PeripheralId,
BluetoothDevice>` and emits it on change, `get_fms_devices` returns that map without sleeping.
Fold `ConnectedFmsDevice` into the trainer setup (connect + set up trainer in one command, or a
`Connection` struct that `Trainer` is built from).

### 1.5 No seams for testing the domain

`WorkoutController` → `Arc<RideController>` → `Mutex<FitnessMachineService>` → btleplug
`Peripheral`. Every type is concrete, so the workout tick loop, pause/resume, and error reporting
can only be tested with a real trainer. The existing tests cover the pure parts (parser, block
instructions, Indoor Bike Data, error, state).

**Change:** give the workout a narrow trait, for example

```rust
#[async_trait]
pub trait PowerTarget: Send + Sync {
    async fn set_target_power(&self, watts: u16) -> Result<(), RideControllerError>;
}
```

implemented by `RideController` and by a recording fake in tests. With `tokio::time::pause()`
the tick loop can then be tested in milliseconds. (`async-trait` is already a dependency and
currently unused.)

### 1.6 Dead code is hidden in debug builds

`lib.rs:3` has `#![cfg_attr(debug_assertions, allow(dead_code, unused_imports))]`. Debug builds
(`cargo check`, `cargo clippy`, `npm run tauri dev`) show nothing. `cargo check --release` shows
67 warnings, among them:

- `ride/ride_session.rs` entirely (`Ride`, `RideState`, `SectionTargets`)
- `TrainingSessionStatus`, `FMControlPointResult`, `FMCONTROL_POINT_SUCCESS`, `FMC_FEATURES_UUID`,
  `FitnessMachineService::disconnect`
- `RideController::set_target_{incline,speed,cadence,resistance}`, `start/stop/pause/resume`
- `RideDataProvider::intialize` (the reason the stream can't start, see KNOWN_ISSUES)
- `WorkoutController::reset`, `TextEvent`, `DeviceContext::manager` (never read)
- ~45 unused imports. Crates only kept alive by them: `lazy_static`, `async-trait`; `chrono`
  is only used by the dead `ride_session.rs`.

Dead code makes it hard to tell what is unfinished and what is abandoned, and the allow-list hides
the one warning that mattered (`intialize` never used).

**Change:** remove the `cfg_attr`, delete what is abandoned, and mark what is planned with a
targeted `#[allow(dead_code)] // used once X lands` on the item.

### 1.7 Smaller points

- `connectivity.rs` holds only error enums. `bluetooth/error.rs` would say what it is.
- Several error variants drop their cause (`StartScanFailed`, `StopScanFailed`,
  `GettingPeripheralsFailed`, `DeviceConnectionFailed`, `ControlPointError::NoControl`/`WriteFailed`),
  against `.claude/rules/rust.md` ("wrap the error they came from"). These are exactly the
  errors that need a cause when debugging a trainer remotely.
- `RideData::from` drops the parsed `distance` and sets `timestamp: 0`.
- `#[tauri::command(async)]` on an `async fn` is redundant (harmless).

---

## 2. App setup

`run()` is in good shape (see [What is done well](#what-is-done-well)). Remaining points:

### 2.1 The device-info emitter does real work

The `DEVICE_INFO` emitter (`lib.rs:201-213`) ignores the received `DeviceInfo` and calls the
**command** `get_fms_devices`, which scans and sleeps 8 s. An emitter should forward data. See
[3.2](#32-discovery-does-an-8-s-scan-per-event-in-the-emitter) for the runtime consequence.

### 2.2 The Bluetooth-unavailable error at startup can't reach the UI

The setup task (`lib.rs:162-177`) sends a failed `DeviceContext` creation to `APP_ERROR` as soon
as it fails, typically before the webview has loaded. Tauri events aren't buffered, so even
after the frontend starts listening to `app_error` (KNOWN_ISSUES) this one is lost. The
user only learns about it when a Bluetooth command fails.

**Change:** keep the eager init, but store the status (`Slot`-like `RwLock<BluetoothStatus>`) and
add a `get_bluetooth_status` command the UI queries on mount. Use `APP_ERROR` only for errors
that happen while the UI is up.

### 2.3 No shutdown handling

When the window closes, nothing stops the scan, stops the workout, or releases the trainer
(Stop/Reset on the control point, disconnect). A smart trainer keeps its last ERG target until it
times out. Use `.build(...)` + `app.run(|handle, event| if let RunEvent::Exit = event { ... })`
and run a bounded (`tokio::time::timeout`) cleanup via `tauri::async_runtime::block_on`.

### 2.4 Smaller points

- `tauri_plugin_shell` is registered with `shell:default` and `shell:allow-open`, but the frontend
  doesn't use it. Remove the plugin and permissions unless a feature needs it.
- Log level is fixed at `Debug`, also in release. Consider `Info` unless `debug_assertions`.
- `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` in `lib.rs:2` has no
  effect in a library crate. It belongs only in `main.rs`, which already has it.
- Mobile: `mobile_entry_point` is there, but btleplug on Android needs extra JNI setup and
  runtime permissions. Worth a spike before more code assumes desktop-only behaviour.

---

## 3. Async runtime

### 3.1 Two spawn APIs

`tokio::spawn` is used in `device_context.rs:327`, `fitness_machine_service.rs:333` and
`workout_controller.rs:93`. `tauri::async_runtime::spawn` everywhere else. Both end up on the same
runtime today, but only because these functions happen to be called from inside async commands.
Called from `setup`, a sync command, or a non-Tauri thread, `tokio::spawn` panics ("no reactor
running"). `.claude/rules/rust.md` already says to use `tauri::async_runtime::spawn`.

**Change:** use `tauri::async_runtime::spawn` everywhere (it returns a `JoinHandle` too). For
code that should not depend on Tauri (protocol layer), accept a spawner or let the caller spawn
(see [1.3](#13-fitnessmachineservice-has-too-many-jobs)).

### 3.2 Discovery does an 8 s scan per event in the emitter

Reachable today, on the Device page with the listener started.

```
central event loop ──send().await──► FmsProvider task ──send().await──► DEVICE_INFO emitter
   (task 5)            mpsc 32           (task 6)          mpsc 32         └ get_fms_devices(): 8 s
```

Every `DeviceDiscovered`/`ServicesAdvertisement` with the FMS UUID results in one
`get_fms_devices` call, processed one after another. Depending on the platform,
`ServicesAdvertisement` can fire repeatedly for the same device. At 8 s per event the emitter
falls behind, its channel fills, `FmsProvider`'s `send().await` blocks, and then the central event
loop's `send().await` (`device_context.rs:364-371`) blocks, which stalls all central events.
Each UI update is also at least 8 s late.

**Change:** the emitter forwards data. The listener keeps a device map and emits the list when it
changes (see [1.4](#14-three-ways-to-find-a-trainer-two-records-of-the-connection)). If a scan
command stays, replace the sleep with a timed collection of central events, and don't call a
command from a background task.

### 3.3 Tasks only notice cancellation on the next message

Tasks 5 and 7 check the token at the top of `while let Some(x) = stream.next().await`
(`device_context.rs:329`, `fitness_machine_service.rs:334`). After `stop_event_listener` the scan
is stopped, so no further events arrive, and task 5 stays parked holding its senders until the
next scan. Task 6 (`fms_provider.rs:73-89`) is `loop { if cancelled break; while let Some(..) =
rx.recv().await {..} }`: the inner `while` only ends when the channel closes, so the token is
never consulted while it waits, and if the channel ever closed without cancellation the outer
`loop` would spin on `recv()` returning `None`.

**Change:** one pattern for every stream task:

```rust
loop {
    tokio::select! {
        _ = token.cancelled() => break,
        item = stream.next() => match item {
            Some(item) => handle(item).await,
            None => break,
        },
    }
}
```

and keep the `JoinHandle` (or a `tokio_util::task::TaskTracker`) next to the token, so the owner
can wait for shutdown.

### 3.4 One notification stream, no dispatch by characteristic

btleplug's `Peripheral::notifications()` yields notifications for *all* subscribed
characteristics of the peripheral. Task 7 parses every one as Indoor Bike Data
(`fitness_machine_service.rs:340`). Today only Indoor Bike Data is subscribed, so it works. The
KNOWN_ISSUES fix for the control point requires subscribing to Control Point indications and
Fitness Machine Status, and from then on those packets would be parsed as bike data (or dropped
as too short).

The control point fix also needs someone to *wait* for the `0x80` response indication, which
arrives on the same stream.

**Change (architectural, do this before the control point fix):** one dispatcher task per
connected peripheral that reads `notifications()` once and routes by `notification.uuid`:

```
notifications() ─► dispatcher ─┬─ 0x2AD2 Indoor Bike Data ─► broadcast / mpsc ─► RideDataProvider
                               ├─ 0x2AD9 Control Point     ─► pending oneshot (one procedure at a time)
                               └─ 0x2ADA Machine Status    ─► reset has_control on 0xFF, ...
```

`control()` then becomes: take the control-point mutex (one procedure at a time, FTMS §4.16.3),
install a `oneshot`, write, `timeout(.., rx)`, map the Result Code to `ControlPointError`.

### 3.5 A finished workout blocks the next one

Reachable today. When task 8 finishes all blocks (`workout_controller.rs:151`) nothing updates
`WorkoutAppState`: `controller` stays `Some` and its `state` stays `Running`. `start_workout`
and `parse_workout` then return `AlreadyRunning` until the user calls `stop_workout`, and the UI
is never told the workout ended (the `TODO` at `:148`).

**Change:** have the task report completion, e.g. a `watch::Sender<WorkoutState>` the controller
owns. Commands check `JoinHandle::is_finished()` or the watch value instead of `controller.is_some()`,
and an event (`WORKOUT_STATE`) tells the UI. The pause channel is also better as a
`watch<bool>` (latest value wins, never blocks, no `try_recv` draining one message per tick).

### 3.6 Replacing the trainer doesn't stop the old one's tasks

`connect_to_device` clears `Slot<Trainer>` (`bluetooth/commands.rs:133`) and later a new trainer
is set, but:

- a running workout keeps its `Arc<RideController>` of the old trainer and keeps sending targets
  to the old peripheral;
- a running Indoor Bike Data task keeps sending into the shared ride data channel. Its token lived
  in the old `RideDataProvider`, and dropping a `CancellationToken` does not cancel it, so two
  trainers' data would be interleaved in `indoor_bike_data`;
- the old peripheral is never disconnected.

The stream part is latent (the stream can't start yet). The workout part is reachable.

**Change:** give `Trainer` an explicit `async fn shutdown(&self)` (stop stream, stop/reset on the
control point, disconnect) and call it from the code that replaces or clears the slot, plus stop a
running workout. A `Slot::replace` that returns the old value makes this hard to forget.

### 3.7 Locks around BLE handles: unnecessary, held too long, inconsistent order

btleplug's `Adapter` and `Peripheral` are `Clone + Send + Sync` and their methods take `&self`.
`Service` and `Characteristic` are plain data that never change after discovery. Yet:

- `DeviceContext.central: Arc<Mutex<Adapter>>`. Because of the mutex, `start_scan` and
  `start_event_listener` use `try_lock` and fail with `StartScanFailed` / "adapter is busy" when
  any other task holds it (`device_context.rs:131`, `:304`). `try_connect_to_device_by_name` holds
  it across `p.connect().await` (`:242-263`), and `find_fitness_machine_service` holds it across
  connecting to and service-discovering *every* peripheral (`fitness_machine_service.rs:57-79`),
  which can take tens of seconds and stalls the central event loop (it locks the adapter per
  `DeviceDiscovered`).
- `FitnessMachineService` wraps peripheral, service and control point in `Arc<Mutex<_>>`, and
  `RideController` / `RideDataProvider` wrap their FMS clone in yet another `Mutex`. The clones
  share the inner `Arc`s, so the outer mutexes don't serialize anything across components. They
  only add contention. `RideDataProvider.sender: Arc<Mutex<Sender<_>>>` wraps a type that is
  already `Clone`.
- **Inconsistent lock order** (latent deadlock). `send_command` holds the `has_control` read guard
  (when control is already granted, the guard isn't dropped, `:269`) and then locks
  `control_point` and `peripheral`. `request_control` locks `control_point` and `peripheral` and
  then takes `has_control.write()` (`:246-254`). Two tasks interleaving these deadlock. Today all
  calls are funneled through `RideController`'s mutex, which masks it.

**Change:** store `Adapter`, `Peripheral`, `Service`, `Characteristic` without locks. Keep exactly
one `Mutex<()>` (or the dispatcher's pending slot from [3.4](#34-one-notification-stream-no-dispatch-by-characteristic))
to serialize control point procedures, which is what the spec requires. Make `has_control` an
`AtomicBool` updated by the status/response handling. Never hold a lock across `connect()` or
service discovery.

### 3.8 Smaller points

- `get_devices` starts a scan and never stops it (`device_context.rs:186-205`). Scanning stays on
  while connected, which costs radio time on some adapters. Stop it after collecting, or only scan
  while the Device page is open.
- `is_scanning` is check-then-act across two lock acquisitions (`start_scan`, `stop_scan`). With
  the adapter mutex gone, make it an `AtomicBool` with `compare_exchange`.
- `pause_workout`/`resume_workout` `send().await` on a channel of capacity 2 while holding the
  `WorkoutAppState` mutex. If the task falls behind, the command (and every other workout command)
  waits up to a tick. A `watch` channel removes this.
- The workout tick loop awaits the BLE write inline. `interval`'s default `MissedTickBehavior::Burst`
  then fires the missed ticks back to back, so the total time stays right but power changes can
  bunch up. Set the behaviour explicitly and consider timing blocks against `Instant` instead of
  counting ticks.
- `parse_workout` does blocking `fs::read_to_string` on a runtime worker. Workout files are small,
  so it's fine, but `tokio::fs` or `spawn_blocking` is the cleaner default.
- `Slot::get_or_try_init` holds the write lock while `init` runs. If BlueZ/D-Bus hangs in
  `Manager::new()`, every command touching `Slot<DeviceContext>` hangs too. A `timeout` around
  `try_create_context` bounds it.

---

## 4. Suggested target structure

```
src-tauri/src/
  lib.rs                 composition root only: plugins, manage, spawn emitters, handler list, exit hook
  state.rs               Slot<T> (+ replace), channel structs, BluetoothStatus
  error.rs, events.rs
  bluetooth/             platform + protocol, no imports from ride/workout/crate root
    adapter.rs           DeviceContext without locks; scanning; central event stream
    discovery.rs         device map from central events, FMS filter
    ftms/                FtmsDevice: connect, subscribe, notification dispatcher,
                         control() awaiting the response, IBD stream, status
    error.rs             ConnectionError, SubscriptionError, ControlPointError
  ride/                  domain; may import bluetooth
    trainer.rs           Trainer::setup / shutdown
    controller.rs        implements PowerTarget
    data_provider.rs     owns the IBD stream task
    units.rs
    commands.rs          connect, set up trainer, start/stop stream, set target power
  workout/               domain; depends on ride only through PowerTarget
    commands.rs, parser.rs, instructions.rs, controller.rs (+ completion via watch)
```

Dependency rule: `commands → domain → protocol → btleplug`. Nothing imports `crate::` items that
are defined in `lib.rs`.

## 5. Suggested order

1. **Cheap cleanups:** remove the `cfg_attr` allow, delete dead code and unused deps, move channel
   structs to `state.rs` and POC commands to `ride/commands.rs`, `tokio::spawn` →
   `tauri::async_runtime::spawn`. (No behaviour change; unblocks reading the code.)
2. **Workout lifecycle:** completion signal + `watch` for pause, stop the workout when the trainer
   is replaced ([3.5](#35-a-finished-workout-blocks-the-next-one), [3.6](#36-replacing-the-trainer-doesnt-stop-the-old-ones-tasks)).
   Add `PowerTarget` and tick-loop tests with `tokio::time::pause()`.
3. **Lock cleanup** in `DeviceContext` and `FitnessMachineService` ([3.7](#37-locks-around-ble-handles-unnecessary-held-too-long-inconsistent-order)).
4. **Notification dispatcher + `control()` awaiting the response**
   ([3.4](#34-one-notification-stream-no-dispatch-by-characteristic)), then the control point
   items from KNOWN_ISSUES on top of it. Needs a real trainer to verify.
5. **Discovery rewrite** (event-driven device map, no sleep, emitter only forwards)
   ([3.2](#32-discovery-does-an-8-s-scan-per-event-in-the-emitter), [1.4](#14-three-ways-to-find-a-trainer-two-records-of-the-connection)).
6. **Shutdown hook and Bluetooth status command** ([2.3](#23-no-shutdown-handling), [2.2](#22-the-bluetooth-unavailable-error-at-startup-cant-reach-the-ui)).
