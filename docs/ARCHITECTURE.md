# Backend architecture

How the Rust backend in `src-tauri/` is put together: modules, app state, the async runtime and
its tasks, and the main data flows. This describes the code as it is. The assessment (what's
wrong with it and what to change) is in [`ARCHITECTURE_REVIEW.md`](ARCHITECTURE_REVIEW.md).

Known bugs are tracked in [`../KNOWN_ISSUES.md`](../KNOWN_ISSUES.md). BLE protocol details are in
[`../.claude/rules/bluetooth.md`](../.claude/rules/bluetooth.md).

## Contents

1. [Overview](#overview)
2. [Modules](#modules)
3. [App setup](#app-setup)
4. [App state](#app-state)
5. [Async runtime and tasks](#async-runtime-and-tasks)
6. [Channels and events](#channels-and-events)
7. [Data flows](#data-flows)
8. [Error handling](#error-handling)
9. [IPC surface](#ipc-surface)

## Overview

```
 React UI (src/)
   │  invoke(command, args)            ▲  listen(event)
   ▼                                   │
 #[tauri::command]s ──────────► mpsc channels ──► emitter tasks (lib.rs) ──► handle.emit
   │  read services from tauri::State          ▲
   ▼                                           │
 workout ──► ride (Trainer) ──► bluetooth::fms ┘  (notification / discovery tasks send into channels)
                                     │
                                     ▼
                                 btleplug (BlueZ / CoreBluetooth / WinRT)
```

- **Commands** are the only way the frontend talks to the backend. Every command is `async` and
  returns `AppResult<T>`.
- **Services** (Bluetooth context, trainer, workout state) live in Tauri managed state, all
  registered once in `setup`.
- **Streaming data** never calls `AppHandle::emit` directly from the BLE layer. Producers send
  into a tokio `mpsc` channel, and an emitter task in `lib.rs` forwards each message as an event.

## Modules

```
src-tauri/src/
  main.rs                 binary entry, calls app_lib::run()
  lib.rs                  run(): plugins, state, emitter tasks, handler list; 4 POC commands
  error.rs                AppError / AppResult, serialized as { kind, message }
  state.rs                Slot<T>: replaceable, possibly-empty service
  events.rs               event name constants
  bluetooth/
    commands.rs           device commands (scan, listen, connect, set up trainer)
    device_context.rs     DeviceContext: btleplug Manager + Adapter, scanning, central events
    connectivity.rs       ConnectionError, SubscriptionError
    dto.rs                BluetoothDevice (IPC payload)
    byte_utility.rs       little-endian helpers, ByteReader (bounds-checked cursor)
    utils.rs              peripheral name helper
    fms/
      fitness_machine_service.rs  FitnessMachineService: GATT connection, subscribe,
                                  control point/status listener task, Indoor Bike Data stream
                                  task, BLE control point transport; FMS discovery
                                  (find_fms_in_peripheral, find_fitness_machine_service)
      fms_provider.rs     FmsProvider: filters central events down to FMS devices
      advertisement.rs    FTMS service data (§3.1): indoor bike filter before connecting
      control_point.rs    ControlPointCommand (op code + typed parameter), response parsing,
                          ControlPointError
      control_point_client.rs  ControlPointClient: one procedure at a time, write and await
                          the 0x80 response, tracks control; ControlPointTransport trait
      machine_status.rs   Fitness Machine Status parser (control lost / reset)
      indoor_bike_data.rs Indoor Bike Data parser, split-record assembler
      testing.rs          (tests only) SimulatedTrainer: control point server double
      uuids.rs, units.rs  UUID constants, unit type aliases (Power, Speed, ...)
  ride/
    trainer.rs            Trainer = FMS + RideDataProvider + RideController
    ride_controller.rs    RideController: target power/speed/... via the control point
    ride_data_provider.rs RideDataProvider: start/stop the Indoor Bike Data stream
    ride_data.rs          RideData (IPC payload of RIDE_DATA)
    ride_session.rs       Ride / SectionTargets (unused)
  workout/
    commands.rs           parse/start/stop/pause/resume, WorkoutAppState
    workout_parser.rs     .zwo-style XML -> Vec<Block>
    block_instructions.rs Block -> timed power steps
    workout_controller.rs WorkoutController: tick task that sets target power
```

### Dependencies between modules

```mermaid
graph TD
    lib[lib.rs<br/>setup + POC commands]
    err[error.rs]
    state[state.rs]
    bt_cmd[bluetooth::commands]
    dc[bluetooth::device_context]
    fms[bluetooth::fms]
    ride[ride]
    wo_cmd[workout::commands]
    wo[workout controller/parser]

    lib --> bt_cmd
    lib --> wo_cmd
    lib --> ride
    lib --> fms
    lib --> dc
    bt_cmd --> dc
    bt_cmd --> fms
    bt_cmd --> ride
    bt_cmd -. "DeviceInfoChannel,<br/>RideDataChannel" .-> lib
    wo_cmd -. AppErrorChannel .-> lib
    wo_cmd --> wo
    wo_cmd --> ride
    wo --> ride
    ride --> fms
    fms --> dc
    err --> fms
    err --> ride
    err --> wo
    bt_cmd --> state
    wo_cmd --> state
    dc --> state
```

The dotted edges point back at the crate root, and `bluetooth::commands → ride` closes a
`bluetooth ↔ ride` cycle. See [Module separation](ARCHITECTURE_REVIEW.md#1-module-separation) in
the review.

### Layers (intended)

| Layer | Modules | Knows about |
|---|---|---|
| App / IPC | `lib.rs`, `*/commands.rs`, `events.rs`, `error.rs`, `state.rs` | everything below, Tauri |
| Domain | `workout`, `ride` | the layer below |
| Protocol | `bluetooth::fms` (control point, Indoor Bike Data, UUIDs) | btleplug |
| Platform | `bluetooth::device_context` | btleplug |

## App setup

`lib.rs::run()` (`src-tauri/src/lib.rs:118`) runs once on the main thread:

1. `fix_path_env::fix()`: gives a GUI-launched app the user's shell `PATH` (macOS/Linux).
2. `install_panic_hook()`: panics are logged through `log` before the default hook runs. A panic
   in a spawned task ends only that task.
3. Creates three bounded `mpsc` channels (capacity 32): ride data, device info, app errors.
4. `tauri::Builder`: plugins `fs`, `shell`, `dialog`, `log` (Debug level, webview + stdout).
5. `.setup(...)` (runs before any command can be invoked):
   - `manage`s all state (see [App state](#app-state)).
   - Spawns a one-shot task that creates the `DeviceContext`. On failure it sends an
     `AppError` to the error channel and the next Bluetooth command retries.
   - Spawns the three emitter tasks (app error, ride data, device info).
6. `.invoke_handler(generate_handler![...])` registers 15 commands.
7. `.run(generate_context!())`. An error is logged and the process exits with code 1.

Tasks spawned in `setup` use `tauri::async_runtime::spawn`. `setup` runs on the main thread
outside a tokio context, so `tokio::spawn` would panic there.

## App state

Everything is registered in `setup`. Nothing is `manage`d later (Tauri ignores a second `manage`
of the same type).

| Type | Kind | Set by | Read by |
|---|---|---|---|
| `Slot<DeviceContext>` | lazy, retried | `get_or_create_context` (setup task, any BLE command) | BLE commands, `init_fms` |
| `Slot<FmsProvider>` | lazy, retried | `get_or_create_provider` | `start/stop_fms_device_listener` |
| `Slot<ConnectedFmsDevice>` | replaced | `connect_to_device` | `create_fms_for_connected_device` |
| `Slot<Trainer>` | replaced / cleared | `create_fms_for_connected_device`, `init_fms`; cleared by `connect_to_device` | ride and workout commands, `get_fms_devices` |
| `WorkoutAppState` = `Mutex<WorkoutAppStateInner>` | fixed | `parse_workout`, `start_workout`, `stop_workout` | workout commands |
| `RideDataChannel` | fixed | setup | `init_fms`, `create_fms_for_connected_device` |
| `DeviceInfoChannel` | fixed | setup | `start_fms_device_listener` |
| `AppErrorChannel` | fixed | setup | `start_workout` |

### `Slot<T>` (`state.rs`)

`Slot<T>` is a `tokio::sync::RwLock<Option<T>>` for services that may be missing (no adapter, no
trainer yet) or replaced (different trainer). `T` is a cheap `Clone` handle (internally `Arc`s),
so `get()` hands out a clone and releases the lock right away.

`get_or_try_init` checks under the read lock, then takes the write lock and checks again before
running `init`. Concurrent callers wait for one `init`, and a failed `init` leaves the slot empty
so the next call retries (covered by tests in `state.rs`).

### `Trainer` (`ride/trainer.rs`)

A `Trainer` bundles the services for one connected fitness machine:

```
Trainer
  fms: FitnessMachineService           ─┐ clones share the same Arc'd
  ride_data_provider: RideDataProvider  ├─ peripheral, characteristic
  ride_controller: Arc<RideController> ─┘ and control state
```

`Trainer::setup` creates both services and requests control (`RideController::initialize`). The
whole bundle is stored in `Slot<Trainer>` in one `set`, so a command never sees a half set up
trainer.

## Async runtime and tasks

The backend runs on Tauri's global tokio runtime (multi-threaded). Async commands run as tasks on
it. There is no second runtime. `tokio` is a direct dependency (feature `full`) for `sync`,
`time` and `mpsc`.

### Long-lived and per-feature tasks

| # | Task | Spawned in | Spawn API | Lives until | Stopped by |
|---|---|---|---|---|---|
| 1 | Bluetooth init | `setup` (`lib.rs:166`) | `tauri::async_runtime` | `DeviceContext` created or failed | finishes |
| 2 | APP_ERROR emitter | `setup` (`lib.rs:181`) | `tauri::async_runtime` | app exit | channel never closes |
| 3 | RIDE_DATA emitter | `setup` (`lib.rs:191`) | `tauri::async_runtime` | app exit | channel never closes |
| 4 | DEVICE_INFO emitter | `setup` (`lib.rs:201`) | `tauri::async_runtime` | app exit | channel never closes |
| 5 | Central event loop | `DeviceContext::start_event_listener` (`device_context.rs:327`) | `tokio::spawn` | next event after cancel | `CancellationToken` (checked per event) |
| 6 | FMS filter | `FmsProvider::start_fms_discovery` (`fms_provider.rs:72`) | `tauri::async_runtime` | its channel closes | channel close, then token |
| 7 | Indoor Bike Data stream | `FitnessMachineService::get_indoor_bike_data` | `tokio::spawn` | cancel or stream end | `CancellationToken` (`select!`) |
| 8 | Workout ticker | `WorkoutController::start` (`workout_controller.rs:93`) | `tokio::spawn` | all blocks done | `JoinHandle::abort` |
| 9 | Control point listener | `FitnessMachineService::start_control_point_listener` (first control point use, again after reconnect) | `tokio::spawn` | cancel, reconnect/disconnect, or stream end | `CancellationToken` (`select!`) |

Only task 8 keeps its `JoinHandle`. Tasks 5–7 and 9 are detached and stop cooperatively.

### Synchronization

- Async state uses `tokio::sync::{Mutex, RwLock}` because guards are held across `.await`.
- BLE handles are wrapped in `Arc<Mutex<_>>` inside `DeviceContext` (adapter) and
  `FitnessMachineService` (peripheral, service). The control point is an
  `Arc<ControlPointClient>`: its response receiver is a `Mutex` held from write to response, so
  procedures run one at a time, and control is an `AtomicBool`. `RideController` and
  `RideController` / `RideDataProvider` each wrap their own `FitnessMachineService` clone in
  another `Mutex`.
- Stream lifetimes are controlled with `tokio_util::sync::CancellationToken`s stored in
  `RwLock<Option<CancellationToken>>` (`FmsProvider`, `RideDataProvider`) or
  `RwLock<CancellationToken>` (`DeviceContext`).

## Channels and events

```mermaid
flowchart LR
    subgraph BLE
        CE[central event loop<br/>task 5]
        FP[FMS filter<br/>task 6]
        IBD[IBD stream<br/>task 7]
    end
    WT[workout ticker<br/>task 8]
    BI[bluetooth init<br/>task 1]

    CE -- "DeviceInfo (mpsc 32,<br/>per subscriber)" --> FP
    FP -- "DeviceInfo (mpsc 32)" --> E4[DEVICE_INFO emitter<br/>task 4]
    IBD -- "RideData (mpsc 32)" --> E3[RIDE_DATA emitter<br/>task 3]
    WT -- "AppError (mpsc 32)" --> E2[APP_ERROR emitter<br/>task 2]
    BI -- AppError --> E2
    CMD[pause/resume_workout] -- "bool (mpsc 2)" --> WT

    E4 -- "fms_devices_updated<br/>BluetoothDevice[]" --> UI((frontend))
    E3 -- "indoor_bike_data<br/>RideData" --> UI
    E2 -- "app_error<br/>AppError" --> UI
```

| Event (`events.rs`) | Name | Payload | Producer |
|---|---|---|---|
| `DEVICE_INFO` | `fms_devices_updated` | `Vec<BluetoothDevice>` | task 4, which calls `get_fms_devices` for every `DeviceInfo` it receives |
| `RIDE_DATA` | `indoor_bike_data` | `RideData` | task 3 |
| `APP_ERROR` | `app_error` | `AppError` (`{ kind, message }`) | task 2 |

## Data flows

### Device discovery and connection (the UI flow)

```mermaid
sequenceDiagram
    participant UI
    participant Cmd as commands
    participant DC as DeviceContext
    participant FP as FmsProvider task
    participant E as DEVICE_INFO emitter
    participant T as Trainer slot

    UI->>Cmd: start_fms_device_listener
    Cmd->>DC: add_event_listener + start_event_listener (scan, spawn task 5)
    Cmd->>FP: spawn task 6
    DC-->>FP: DeviceInfo (discovered / advertisement)
    FP-->>E: DeviceInfo with FMS UUID
    E->>Cmd: get_fms_devices() (scan + 8 s sleep + filter)
    E-->>UI: fms_devices_updated
    UI->>Cmd: connect_to_device(name)
    Cmd->>DC: try_connect_to_device_by_name
    Cmd->>T: clear(), Slot<ConnectedFmsDevice>.set(peripheral)
    UI->>Cmd: create_fms_for_connected_device
    Cmd->>Cmd: discover services, find FMS + control point
    Cmd->>T: set(Trainer::setup(fms)) (request control)
```

`init_fms` is an older alternative (`lib.rs:68`): it connects to known peripherals that
advertise an FTMS indoor bike (service data, or the FMS UUID if the platform reports no service
data) until one has FMS, and sets the trainer without touching `Slot<ConnectedFmsDevice>`.

### Ride data

`start_emit_ibd` → `RideDataProvider::start_stream` connects if needed →
`FitnessMachineService::get_indoor_bike_data` subscribes to Indoor Bike Data (if needed), takes the peripheral's `notifications()` stream and
spawns task 7. It skips notifications of other characteristics, parses each one
(`parse_indoor_bike_data`), merges split records (`IndoorBikeDataAssembler`, §4.19), maps
complete records to `RideData` (stamped with the receive time, ms since the Unix epoch) and sends them to the ride data channel. Task 3 emits them as
`indoor_bike_data`. `stop_emit_ibd` cancels the token.

### Control point

`RideController` → `FitnessMachineService::send_command(ControlPointCommand)`: reconnect if the
link is down (which clears control and subscriptions), subscribe to control point indications
and Fitness Machine Status and start task 9 if not done yet, then `ControlPointClient::send`:
request control unless held, write, wait up to 5 s for the `0x80` response with the same
request op code, and map the result code to `ControlPointError`. Task 9 routes indications to
`on_indication` and status notifications to `on_status` (Reset / Control Permission Lost clear
control). A `ControlNotPermitted` response re-requests control once and retries.

### Workout

```
parse_workout(file)   WorkoutParser: XML -> Vec<Block>, stored in WorkoutAppState
start_workout(ftp)    rejects ftp 0, then
                      WorkoutController::new(trainer.ride_controller, error sender).start(blocks, ftp)
                        └ task 8, per block:
                            convert_to_power_instruction_set(block, step 5 W, ftp)
                            every 1 s tick: apply pause flag (try_recv), set target power when a
                            new instruction starts, count down its duration, next block when done
pause/resume_workout  send bool on the pause channel (task reads it on the next tick)
stop_workout          take the controller out of state, abort task 8
```

A failed `set_target_power` inside task 8 is logged and sent as `APP_ERROR`. The workout keeps
running. `WorkoutController` only sees the `PowerTarget` trait (implemented by `RideController`),
so tests drive task 8 with a recording target under paused tokio time.

## Error handling

- Module errors are `thiserror` enums (`ConnectionError`, `SubscriptionError`,
  `ControlPointError`, `RideControllerError`, `RideDataProviderError`, `WorkoutParserError`,
  `WorkoutError`) and convert into `AppError` with `?`.
- `AppError` serializes as `{ kind, message }`. `kind` is a stable string the frontend matches on
  (`src/errors.ts`), `message` is the `Display` text including the cause.
- Commands return errors. Spawned tasks have no caller, so they log and, when the user should
  know, send an `AppError` to `AppErrorChannel` (→ `app_error` event).
- `unwrap`/`expect`/`panic!`/`todo!` are denied by clippy outside tests (`Cargo.toml [lints.clippy]`).
  The panic hook is a last resort that logs.

## IPC surface

| Command | Module | Args | Returns | Used by the UI |
|---|---|---|---|---|
| `get_fms_devices` | bluetooth | – | `BluetoothDevice[]` | yes |
| `start_fms_device_listener` | bluetooth | – | – | yes |
| `stop_fms_device_listener` | bluetooth | – | – | yes |
| `connect_to_device` | bluetooth | `name` | – | yes |
| `create_fms_for_connected_device` | bluetooth | – | – | yes |
| `get_connected_fms_device` | bluetooth | – | `BluetoothDevice` | no |
| `init_fms` | lib.rs (POC) | – | – | no |
| `start_emit_ibd` / `stop_emit_ibd` | lib.rs (POC) | – | – | no |
| `set_target_power` | lib.rs (POC) | `power` | – | no |
| `parse_workout` | workout | `file` | `Block[]` | yes |
| `start_workout` | workout | `baseFtp` | – | yes |
| `stop_workout` / `pause_workout` / `resume_workout` | workout | – | – | yes |

Capabilities: `src-tauri/capabilities/migrated.json` (core, fs read, dialog, shell open, log).
Adding a command end to end: `.claude/skills/add-tauri-command/SKILL.md`.
