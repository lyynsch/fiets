# Backend architecture

How the Rust backend (`src-tauri/` and the crates in `crates/`) is put together: modules, app state, the async runtime and
its tasks, and the main data flows. This describes the code as it is. Known bugs and spec
deviations are in [`../KNOWN_ISSUES.md`](../KNOWN_ISSUES.md).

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
8. [Database](#database)
9. [Error handling](#error-handling)
10. [IPC surface](#ipc-surface)

## Overview

```
 React UI (src/)
   │  invoke(command, args)            ▲  listen(event)
   ▼                                   │
 #[tauri::command]s ──────────► mpsc channels ──► emitter tasks (app/) ───► handle.emit
   │  read services from tauri::State          ▲
   ▼                                           │
 workout ──► ride (Trainer) ──► velo-ftms ┘  (notification / discovery tasks send into channels)
 (velo-workout crate)            │  (crate)
                                 ▼
                                 btleplug (BlueZ / CoreBluetooth / WinRT)
```

- **Commands** are the only way the frontend talks to the backend. Every command is `async` and
  returns `AppResult<T>`.
- **Services** (Bluetooth context, trainer, workout state) live in Tauri managed state, all
  registered once in `setup`.
- **Streaming data** never calls `AppHandle::emit` directly from the BLE layer. Producers send
  into a tokio channel (the measurements into a `broadcast` the recorders read too), and an
  emitter task (`app/emitters.rs`) forwards each message as an event.
- **Wire types** live in `ipc/` alone, each converted explicitly from its domain type, so the
  domain (`ride/`, `bluetooth/`, the crates) has no serde and its names aren't the IPC
  contract.

## Modules

```
src-tauri/src/
  main.rs                 binary entry, calls app_lib::run()
  lib.rs                  run(): plugins (single-instance first, desktop only), manage(),
                          spawn_emitters, Bluetooth init task,
                          open_store + database check task, handler list, exit hook (on_exit)
  app/                    the app layer: the only code besides commands/ that uses Tauri
    channels.rs           MeasurementChannel (the broadcast the trainer and the heart rate
                          monitor publish their Measurements to; the measurement emitter and
                          each recorder subscribe), RecordingChannel (the
                          recorders' LiveUpdates), DiscoveredDeviceChannel,
                          AppErrorChannel (with the trainer's and the store's error sinks),
                          BluetoothStatusChannel (a watch); manage_channels (creates and
                          manages them)
    emitters.rs           spawn_emitters: one task per channel that emits to the frontend
    device_list.rs        DeviceList: the discovered devices DEVICES_UPDATED emits
    session/              the flows that span services, by area (mod.rs re-exports them)
      devices.rs          get_or_create_context (also starts following the adapter's state),
                          get_usable_context/get_or_create_discovery (fail fast while
                          Bluetooth is off or not allowed), connect_trainer, replace_trainer,
                          connect_heart_rate_monitor, replace_heart_rate_monitor (both
                          through connect_and_set_up: connect, find the GattService, set up,
                          disconnect on any failure), connected_devices
      workouts.rs         import_workout (reads the file once, parses it, adds it to the
                          library), select_workout (library -> WorkoutState with the library
                          id and name), start_workout (recorded in Recordings),
                          stop_running_workout
      shutdown.rs         shutdown (exit hook; also waits up to RECORDINGS_LIMIT (2 s) for the
                          workouts' records and hands the ones still unsaved to a
                          RecordFallback)
      testing.rs          (tests only) FakeConnector and the helpers the tests share
    error.rs              AppError / AppResult, serialized as { kind, message }
    state.rs              Slot<T>: replaceable, possibly-empty service
    events.rs             event name constants
  commands/               #[tauri::command]s, thin: read state, call app/ and the services
    device.rs             get_bluetooth_status, get_devices,
                          start/stop_device_discovery, connect_to_device,
                          disconnect_from_device, connect_to_heart_rate_monitor,
                          disconnect_from_heart_rate_monitor, get_connected_fms_device
    library.rs            import/list/rename/select/delete_workout
    history.rs            list/get/delete_completed_workout
    profile.rs            get_user_profile, save_user_profile
    trainer.rs            set_target_power (POC)
    workout.rs            start/stop/pause/resume_workout, set_workout_intensity,
                          get_workout_status, get_live_recording
  ipc/                    every wire type, and the only code besides AppError that uses serde;
                          each converts explicitly from its domain type
    device.rs             BluetoothDevice (from_discovered), DeviceKindDto, BluetoothStatusDto
    ride.rs               RideData (RIDE_DATA; a value the trainer didn't send is None),
                          HeartRateData (HEART_RATE): MeasurementEvent::new stamps a
                          Measurement as one of them
    workout.rs            WorkoutProgressDto (get_workout_status, WORKOUT_STATUS), PhaseDto,
                          IntensityDto (both ways: set_workout_intensity takes it), BlockDto
    recording.rs          LiveRecording (get_live_recording), RecordingUpdate (payload of
                          RECORDING_UPDATE), SeriesDto/PointsDto: columns of tMs, workoutMs
                          (Recording::workout_ms) and values, shared with the history (also
                          PauseDto::all, IntensityChangeDto::all)
    library.rs            WorkoutSummary, SelectedWorkout
    history.rs            CompletedWorkoutSummary (from the columns), CompletedWorkoutDetail
                          (the summary plus FTP, pauses, intensities and the SeriesDto),
                          WorkoutEnd
    profile.rs            UserProfile (weight in kg)
  bluetooth/
    adapter_state.rs      BluetoothStatus (on, off, unknown, unavailable, unauthorized) for an
                          adapter state or a failed setup (asks
                          CoreBluetooth about permission on Apple platforms);
                          follow_adapter_state: publishes state changes to a watch
    device_context.rs     DeviceContext: btleplug Manager + Adapter, scanning, central events,
                          find_devices (short scan), watch_adapter_state (follows on/off,
                          restarts the scan when it's on); DeviceInfo<Id = PeripheralId> and
                          device_info (a peripheral's); DeviceConnector (connect by id,
                          discover the services) and DeviceEventSource (the central event listener),
                          each DeviceContext in the app and a fake in tests;
                          disconnect_best_effort
    discovery.rs          DeviceDiscovery<E: DeviceEventSource = DeviceContext>: filters central
                          events down to FMS indoor bikes and heart rate monitors and sends
                          them on as DiscoveredDevice { kind: DeviceKind, info } (classify);
                          find_usable_devices (the same filter over a short scan, for
                          get_devices)
    error.rs              BluetoothError: the adapter's failures (setup, scanning, finding and
                          connecting to a device)
    testing.rs            (tests only) FakeDeviceEvents: scripted DeviceEventSource
  ride/
    trainer.rs            Trainer = FMS + RideDataProvider + TargetWriter (over RideController)
    ride_controller.rs    RideController: target power via the control point,
                          TrainerControl impl, release_command (leaving ERG)
    ride_data_provider.rs RideDataProvider: start/stop the Indoor Bike Data stream, which
                          publishes each record as a Measurement
    measurement.rs        Measurements (the broadcast both devices publish to),
                          trainer_measurement/heart_rate_measurement (a value the trainer
                          didn't send is None), unix_time_ms
    heart_rate_monitor.rs HeartRateMonitor = HeartRateService + link supervisor + forwarder
                          that publishes each measurement
    workout.rs            WorkoutState: the selection, the running workout, its
                          WorkoutProgress (a watch) and follow_workout (trainer pauses)
    recordings.rs         Recordings<J>: starts each workout's WorkoutRecorder from its
                          RecorderSetup<J> and keeps it until its record is in the journal;
                          live_recording, finished (at exit)
    tasks.rs              stop_tasks + TASK_STOP_TIMEOUT: both devices' `shutdown` await their
                          cancelled tasks, 2 s in total, and abort the rest
    connected_devices.rs  ConnectedDevice trait (is_connected_to, link_up_changes: Trainer
                          and HeartRateMonitor); ConnectedDevices snapshot (both, from
                          session::connected_devices) with is_connected(kind, id)
    target.rs             TargetWriter: desired target, applied by a task that retries and
                          re-applies; TrainerControl, ErrorSink

crates/velo-ftms/src/     the FTMS client and the Heart Rate Service, Tauri-free (lib.rs: module
                          list)
  gatt_link.rs            GattLink<P, H: SessionHandler>: the link both services share:
                          connect/disconnect with timeouts, one notification session per link
                          (hands each notification to H), subscriptions, link_up/link
                          watches, `closed`, Link impl for the supervisor
  fitness_machine_service.rs  FitnessMachineService<P: GattPeripheral = Peripheral>: a GattLink
                              with NotificationRouter (control point/status to the control
                              point client, Indoor Bike Data to its task), subscribe, reads,
                              Indoor Bike Data stream task, BLE control point transport;
                              a GattService
  heart_rate_service.rs   HeartRateService<P: GattPeripheral = Peripheral>: a GattLink with
                          MeasurementPublisher (subscribes to Heart Rate Measurement on every
                          link, publishes it on a broadcast); a GattService
  heart_rate.rs           Heart Rate Measurement parser (u8/u16 bpm, sensor contact, energy,
                          RR-Intervals)
  gatt.rs                 GattPeripheral trait: the GATT calls the services make, implemented
                          for btleplug's Peripheral (and FakePeripheral in tests);
                          GattService trait (UUID, KIND, from_service, find: a service's
                          client from the discovered services); ServiceKind (its Display is
                          the name, for AppError::UnsupportedDevice); discover_services
                          (btleplug only)
  link_supervisor.rs      supervise_link: reconnect with backoff (trainer and heart rate
                          monitor)
  connectivity.rs         ConnectionError (a peripheral's link), SubscriptionError, ReadError,
                          CONNECT_TIMEOUT and the GATT timeouts
  advertisement.rs        FTMS service data (§3.1): indoor bike filter before connecting;
                          the Heart Rate Service UUID in an advertisement
  control_point.rs        ControlPointCommand (op code + typed parameter), response parsing,
                          ControlPointError
  control_point_client.rs ControlPointClient: one procedure at a time, write and await
                          the 0x80 response, tracks control; ControlPointTransport trait
  feature.rs              Feature and Supported Power Range parsers
  machine_status.rs       Fitness Machine Status parser (control lost / reset)
  indoor_bike_data.rs     Indoor Bike Data parser, split-record assembler
  byte_utility.rs         little-endian helpers, ByteReader (bounds-checked cursor) (private)
  utils.rs                peripheral name helper (private)
  testing.rs              (tests and feature `testing`) SimulatedTrainer: control point
                          server double; FakePeripheral: scripted GATT peripheral (link, call
                          log, reads, notifications, control point responder, id);
                          fitness_machine_service and heart_rate_service fixtures
  uuids.rs, units.rs      UUID constants, unit type aliases (Power, Speed, ...)

crates/velo-workout/src/  workouts, Tauri-free and BLE-free
  target.rs               Target: Power(W) or Free; TargetSink: where a workout puts it
  workout_parser.rs       a .zwo-style file's text -> Workout { name (<name>, else the file
                          name), blocks }; an element it can't read, or a power that isn't a
                          finite number, fails the file with its line (skipping it would
                          move the later blocks)
  intensity.rs            Intensity: W added to each power target, or a % of it
  plan.rs                 WorkoutPlan: blocks -> segments at absolute offsets
  runner.rs               WorkoutHandle + runner task: state machine on one clock, sets each
                          segment's Target, adjusted by the Intensity, on a TargetSink
                          (the trainer's TargetWriter); start_observed sends each
                          WorkoutEvent once on an unbounded mpsc (WorkoutEvents): a target
                          when it changes, a real pause/resume, an intensity change, the end
  record.rs               Measurement (trainer values each optional, heart rate),
                          RecordingStart, RecordingEvent (Started first, so the events alone
                          rebuild a recording), StampedEvent { seq, t_ms }; Recording (pauses,
                          intensities, Series of TimeSeries: one array of times and one of
                          values each), workout_ms; WorkoutRecord + RecordEnd; RecordBuilder
                          (new/from_events, apply, finish)
  recorder.rs             RecordingJournal (begin/append/finish, each repeatable; its
                          JournalError: is_transient), RecordingId (UUID), JournalHeader;
                          WorkoutRecorder: a task that stamps each
                          event (seq, ms on a tokio Instant), keeps it in the RecordBuilder
                          and a pending list, and runs one journal call at a time beside the
                          collecting: begin, then append every FLUSH_INTERVAL (1 s) and after
                          a pause/resume/intensity change. A failed call keeps the events for
                          the next one (reported and logged as a warning once per streak),
                          which waits RETRY_DELAY (1 s), doubling with each failure in a row
                          up to MAX_RETRY_DELAY (60 s), or 60 s at once when the error isn't
                          transient. On the runner's end, or its channel closing (Stopped),
                          unsaved() (a watch) holds the UnsavedRecord (header + record) at
                          once, also while a call is still running, and the recorder finishes
                          the record: right away, then with the same waits until the journal
                          takes it. RecordFallback: a synchronous keep(&UnsavedRecord) for the
                          exit
  testing.rs              (tests and feature `testing`) RecordingSink; MemoryJournal (keeps
                          events by seq like the database, can fail (fail: transient,
                          fail_for_good: not) or stall, logs calls;
                          as a RecordFallback it keeps what it gets, also while failing)

crates/velo-store/src/    the local SQLite database, Tauri-free and BLE-free; the only code that
                          knows SQL (why it is built this way: the Database section below)
  lib.rs                  Store: open (returns at once), unavailable (no folder for the file),
                          schema_version
  database.rs             Database (private): the `velo-db` worker thread owns the only
                          Connection; read/write send a job (one transaction, DEFERRED or
                          IMMEDIATE) and retry it by its RetryPolicy; catch_unwind per job;
                          opening (first job): application id, newer schema, quick_check, WAL,
                          synchronous=FULL, foreign_keys, busy_timeout 5 s, migrate; a damaged
                          file is renamed to `<file>.corrupt-<unix ms>` (with -wal/-shm)
  migrations.rs           MIGRATIONS (schema v1), check_ownership, check_version, migrate (each
                          migration in its own transaction with user_version; VACUUM INTO
                          `<file>.bak-v<N>` before migrating an existing database)
  retry.rs                RetryPolicy: Interactive (3 attempts, 100/400 ms), Background (7
                          attempts, 1 s doubling to 30 s)
  error.rs                StoreError (is_transient), CodecError, ErrorSink
  codec/mod.rs            Codec trait: encode writes CURRENT, decode reads every version
  codec/block.rs          BlocksCodec (a workout's blocks) and its frozen `mod v1` storage DTO;
                          golden file tests/fixtures/blocks.v1.json
  workout_library.rs      WorkoutLibrary: import (by source_hash, the SHA-256 of the file's
                          bytes; a file imported before returns its entry), list (from the
                          columns), get (decodes the blocks), rename, delete; WorkoutId,
                          LibraryEntry, LibraryWorkout
  workout_history.rs      WorkoutHistory, the history's read model: list (HistoryEntry from the
                          columns, latest first, no 'recording' rows), get (decodes the
                          record), find (by recording id), delete (repeatable, never a
                          'recording' row); CompletedWorkoutId, CompletedWorkout
  recording_journal.rs    WorkoutJournal, the recorder's RecordingJournal (begin: a
                          'recording' row with this run's run_id, linking the library workout
                          if it still exists; append: journal rows by seq, ON CONFLICT DO
                          NOTHING, nothing once finished; finish: the record and its summary
                          columns in place of the journal, one transaction), all with
                          RetryPolicy::Background. StoreError is the recorder's JournalError
                          (is_transient)
  recovery.rs             Recovery: recover: the 'recording' rows of other runs (run_id) ->
                          RecordBuilder -> 'recovered', a recording without events removed,
                          one in a newer format left alone; RecoveryReport. RecordFallback::keep:
                          the record as a file beside the database; recover imports those
                          files first (in place of their journal, or of what an earlier start
                          recovered from it while the file couldn't be read; one the recorder
                          finished stays) and removes them
  completed_workouts.rs   the `completed_workouts` rows' SQL the three above share
                          (insert_recording, recording_row, read_journal, write_record)
  unsaved_records.rs      UnsavedRecords: the folder `<db file>.unsaved/` (so velo-dev.db and
                          velo.db keep theirs apart); write (temp file, fsync, rename),
                          read_all (skips .tmp), remove
  codec/journal.rs        JournalCodec: (t_ms, RecordingEvent), frozen v1
  codec/unsaved_record.rs UnsavedRecordCodec: a fallback file (recording id, library id, the
                          completed workout v1), with format_version inside since no column
                          holds it; frozen v1, golden file
  codec/completed_workout.rs  CompletedWorkoutCodec: WorkoutRecord, frozen v1 (series as one
                          array of times and one of values); intensity.rs, workout.rs: v1
                          parts both embed
  tests/kill.rs           (Unix) SIGKILLs a child that records, recovers, at most ~1 s lost
  user_profiles.rs        UserProfiles: get (None before the first save), save (insert or
                          update row 1; trims the name, refuses a weight or FTP of 0);
                          UserProfile (weight in g, FTP in W)
```

### Dependencies between modules

```mermaid
graph TD
    lib[lib.rs<br/>composition root]
    app[app<br/>channels, emitters, session,<br/>error, state, events]
    cmd[commands<br/>device, trainer, workout]
    ipc[ipc<br/>wire types]
    dc[bluetooth<br/>device_context, discovery]
    ride[ride]
    fms[[velo-ftms crate]]
    wo[[velo-workout crate<br/>target, parser, plan, runner]]
    store[[velo-store crate<br/>SQLite]]

    lib --> app
    lib --> cmd
    lib --> store
    app --> store
    cmd --> app
    cmd --> wo
    cmd --> store
    store --> wo
    cmd --> ride
    cmd --> fms
    cmd --> dc
    cmd --> ipc
    app --> ipc
    ipc --> ride
    ipc --> dc
    ipc --> wo
    ipc --> store
    app --> ride
    app --> fms
    app --> dc
    ride --> wo
    ride --> fms
    dc --> fms
```

Imports point down. Nothing below the app layer uses Tauri or imports from `app` or `commands`. For `bluetooth/` and `ride/`,
`devtools/verify_backend.sh` checks that with a grep (its "layering" step). The crates
can't import the app crate (the compiler enforces it), `velo-ftms` and `velo-workout` can't import
each other, and the same script checks they don't depend on Tauri, that only `velo-store` uses
`rusqlite`, and that `velo-store` doesn't use `velo-ftms`. Their test doubles (`testing.rs`) are behind a `testing` feature,
which the app crate turns on in its dev-dependencies.

### Layers

| Layer | Modules | Knows about |
|---|---|---|
| App / IPC | `lib.rs`, `app/`, `commands/` | everything below, Tauri |
| Domain | `ride`; `velo-workout` (knows only `Target`/`TargetSink`) | the layers below |
| Platform | `bluetooth::device_context`, `bluetooth::discovery` | btleplug, `velo-ftms` |
| Protocol | `velo-ftms` (control point, Indoor Bike Data, UUIDs, link) | btleplug |
| Storage | `velo-store` (`Store`, the worker, migrations, codecs, `WorkoutLibrary`, `UserProfiles`) | rusqlite (SQLite compiled in), `velo-workout`'s types |

## App setup

`lib.rs::run()` (`src-tauri/src/lib.rs`) runs once on the main thread:

1. `fix_path_env::fix()`: gives a GUI-launched app the user's shell `PATH` (macOS/Linux).
2. `install_panic_hook()`: panics are logged through `log` before the default hook runs. A panic
   in a spawned task ends only that task.
3. `tauri::Builder`: plugins `single-instance` (desktop only, registered first: a second start
   only focuses the running window and exits, so two instances never record into the same
   database), `fs`, `shell`, `dialog`, `log` (Debug level, webview + stdout).
4. `.setup(...)` (runs before any command can be invoked):
   - `manage`s all state (see [App state](#app-state)). `manage_channels` (`app/channels.rs`)
     creates the bounded `mpsc` channels (device info, app errors: capacity 32), the
     measurement `broadcast` (64) and
     the Bluetooth status `watch` (starts `Unknown`), manages their sending ends and returns the
     receivers.
   - `spawn_emitters` (`app/emitters.rs`) spawns the emitter tasks (app error, workout
     status, measurements, recording updates, device info, Bluetooth status) on the
     receivers, and on `WorkoutState::progress_changes` for the workout status.
   - The `Recordings<WorkoutJournal>` every workout start records in, with its
     `RecorderSetup`: the store's `WorkoutJournal`, `MeasurementChannel`'s sender,
     `AppErrorChannel::store_errors` and `RecordingChannel`'s sender.
   - `open_store` (`lib.rs`) creates the `Store` for `velo.db` (`velo-dev.db` in debug builds)
     in the app data folder (`~/.local/share/dev.ligr/` on Linux), and `manage`s its
     repositories, `WorkoutLibrary`, `UserProfiles`, `WorkoutHistory` and `Recovery`. It
     returns at once; the `velo-db` worker opens the file on the first call. Without an app
     data folder the store is unavailable. A one-shot task (`check_and_recover`) calls
     `schema_version`, which opens and migrates the file, then `Recovery::recover`, and
     sends each failure to the error channel. A damaged file set
     aside while opening is reported through `AppErrorChannel::store_errors`.
   - Spawns a one-shot task that creates the `DeviceContext`, which starts following the
     adapter's state (task 5b). On failure it sets the Bluetooth status to `unavailable` or
     `unauthorized`, sends an `AppError` to the error channel, and the next Bluetooth command
     retries.
5. `.invoke_handler(generate_handler![...])` registers 27 commands.
6. `.build(generate_context!())`. An error is logged and the process exits with code 1.
7. `app.run(...)` with the exit hook: on `RunEvent::Exit`, `on_exit` blocks the main thread on
   `session::shutdown` for at most 3 s (`EXIT_TIMEOUT`). It stops the running workout, shuts
   the trainer down with `disconnect = true` (which sends Reset, see below), meanwhile
   disconnects the heart rate monitor and waits up to 2 s for the records (a record the
   database didn't take by then goes to a file beside it, `Recovery`'s `RecordFallback`,
   imported by the next start's `recover`), and then stops discovery. The main thread is outside the runtime there, so `block_on` is allowed.

Tasks spawned in `setup`, including `spawn_emitters`, use `tauri::async_runtime::spawn`. `setup` runs on the main thread
outside a tokio context, so `tokio::spawn` would panic there. Everywhere else (commands and the
services and tasks they start) uses `tokio::spawn`, which spawns on the caller's runtime: Tauri's
in the app, the test's own runtime in a `#[tokio::test]`, so paused-time tests control it.

## App state

Everything is registered in `setup`. Nothing is `manage`d later (Tauri ignores a second `manage`
of the same type).

| Type | Kind | Set by | Read by |
|---|---|---|---|
| `Slot<DeviceContext>` | lazy, retried | `get_or_create_context` (setup task, any BLE command) | BLE commands |
| `Slot<DeviceDiscovery>` | lazy, retried | `get_or_create_discovery` | `start/stop_device_discovery` |
| `Slot<Trainer>` | replaced / cleared | `connect_to_device` (cleared first, then set) and `disconnect_from_device` (cleared), through `replace_trainer`. The only record of the connected trainer. | ride and workout commands, `get_devices`, device info emitter |
| `Slot<HeartRateMonitor>` | replaced / cleared | `connect_to_heart_rate_monitor` (cleared first, then set) and `disconnect_from_heart_rate_monitor` (cleared), through `replace_heart_rate_monitor`. The only record of the connected monitor. Independent of the trainer slot and the workout. | `get_devices`, device info emitter, `shutdown` |
| `WorkoutState` (`ride/workout.rs`, a `Mutex` inside, and a `watch` of the latest `WorkoutProgress`) | fixed | `select_workout`, `start_workout`, `stop_workout`; the progress by task 8b | workout commands, `stop_running_workout`, task 2b |
| `MeasurementChannel` (a `broadcast` of 64) | fixed | setup; published to by tasks 7 and 15 | task 3 and each workout's recorder subscribe; `connect_to_device` and `connect_to_heart_rate_monitor` hand its sender to the device |
| `RecordingChannel` | fixed | setup; sent to by each recorder (`try_send`) | task 4c |
| `Recordings<WorkoutJournal>` (`ride/recordings.rs`, its `RecorderSetup` and a `Mutex` of the recorders) | fixed | setup; a recorder added by each `start_workout` | `start_workout`, `get_live_recording`, `shutdown` |
| `DiscoveredDeviceChannel` | fixed | setup | `start_device_discovery` |
| `AppErrorChannel` | fixed | setup | `connect_to_device` (the trainer's `ErrorSink`) |
| `WorkoutLibrary` (`velo-store`) | fixed (unavailable instead of missing; a clone of the `Store`'s) | setup (`open_store`) | the library commands |
| `UserProfiles` (`velo-store`) | fixed, like `WorkoutLibrary` | setup (`open_store`) | `get_user_profile`, `save_user_profile` |
| `WorkoutHistory` (`velo-store`) | fixed, like `WorkoutLibrary`; reads and deletes only | setup (`open_store`) | the history commands |
| `Recovery` (`velo-store`) | fixed, like `WorkoutLibrary` | setup (`open_store`) | the exit hook (its `RecordFallback`) |
| `BluetoothStatusChannel` (a `watch`) | fixed | setup; written by `get_or_create_context` and task 5b | `get_bluetooth_status`, `get_usable_context`, `get_or_create_discovery`, task 4b |

### `Slot<T>` (`app/state.rs`)

`Slot<T>` is a `tokio::sync::RwLock<Option<T>>` for services that may be missing (no adapter, no
trainer yet) or replaced (different trainer). `T` is a cheap `Clone` handle (internally `Arc`s),
so `get()` hands out a clone and releases the lock right away.

`get_or_try_init` checks under the read lock, then takes the write lock and checks again before
running `init`. Concurrent callers wait for one `init`, and a failed `init` leaves the slot empty
so the next call retries (covered by tests in `app/state.rs`). `changes()` is a `watch` that
changes after every set or clear, for a task that follows what the slot holds (task 4 follows
the trainer).

### `Trainer` (`ride/trainer.rs`)

A `Trainer` bundles the services for one connected fitness machine:

```
Trainer<P: GattPeripheral = Peripheral>
  fms: FitnessMachineService<P>        ─┐ clones share the same peripheral handle,
  ride_data_provider: RideDataProvider  ├─ link state, control state and `closed` flag
  targets: Arc<TargetWriter>           ─┘ (the writer's task owns the RideController)
  events: broadcast::Sender<TrainerEvent> pauses/resumes on the trainer (task 12)
  token: CancellationToken                parent of the tokens of tasks 7 (ride data) and 10–12
  tasks: Arc<Mutex<Option<TrainerTasks>>> handles of tasks 10–12 (task 7's is in the provider)
```

The fields are private, apart from `targets` for `WorkoutTrainer::from` in `ride/`. The app
layer uses `Trainer`'s methods: `peripheral_id`, `is_connected_to` (`ConnectedDevice`: the
trainer is on this peripheral and its link is up), `connected_peripheral`, `set_target`,
`events` and `shutdown`. Ride data streams from `setup` until `shutdown`. "Is this
discovered device connected?" has one answer, `ConnectedDevices::is_connected(kind, id)`
(`session::connected_devices` reads both slots), for the DEVICES_UPDATED emitter and
`get_devices` alike: a trainer counts only as the trainer, a heart rate monitor only as
the monitor.

`Trainer`, `RideController` and `RideDataProvider` are generic over the peripheral, so tests
run them on `FakePeripheral`. The app uses the default, btleplug's `Peripheral`.
`replace_trainer` and `shutdown` (`app/session/`) are generic over the peripheral as well, and
`connect_trainer` connects through a `DeviceConnector`, so the session's tests run on
`FakePeripheral` too. `DeviceDiscovery` and `shutdown` are generic over a `DeviceEventSource`, and
`DeviceInfo` over its id, so discovery is tested against `FakeDeviceEvents` with numbers as
ids. A `PeripheralId` can't be built in tests.

`Trainer::setup` creates the services, requests control (`RideController::initialize`), and
starts the link supervisor (task 10), which reconnects whenever the link drops, the target
writer (task 11) and the event mapper (task 12). The
whole bundle is stored in `Slot<Trainer>` in one step, so a command never sees a half set up
trainer.

`replace_trainer` (`app/session/devices.rs`) is the only way the slot changes. It stops a running
workout (its controller holds the old `TargetWriter`) and swaps the slot in one step,
`Slot::replace_after`, which holds the slot's write lock while the workout stops. `start_workout`
(`app/session/workouts.rs`) holds the read lock from reading the trainer until the workout runs, so a
workout either starts on the new trainer or is stopped with the old one. Then it calls
`Trainer::shutdown` on the old trainer:
1. Cancel the trainer token (tasks 10–12 and the ride data stream, task 7), first, or they would
   reconnect after the disconnect.
2. Await their handles, 2 s in total (`TASK_STOP_TIMEOUT`), and abort those still running.
3. `fms.close()`: cancel the control point listener and refuse every later `connect` and
   command with `ConnectionError::Closed`, also through `Trainer` clones that commands took
   earlier. Each trainer has its own `FitnessMachineService` (`connect_trainer` creates
   one per call), so a same-peripheral replace doesn't close the new one.
   Before that, when it disconnects (step 4) and Velo has control, it sends Reset (`0x01`)
   once, at most 2 s (`RESET_TIMEOUT`): the trainer leaves ERG and Velo gives up control, so
   another app can take over. Without control there is no target of Velo's to release, and
   requesting control only to reset could take it from another app. This is the only place
   Velo sends Reset: on exit, on `disconnect_from_device` and when switching to another
   trainer.
4. Disconnect, unless the new trainer uses the same peripheral.

## Async runtime and tasks

The backend runs on Tauri's global tokio runtime (multi-threaded). Async commands run as tasks on
it. There is no second runtime. `tokio` is a direct dependency (feature `full`) for `sync`,
`time` and `mpsc`.

### Long-lived and per-feature tasks

| # | Task | Spawned in | Spawn API | Lives until | Stopped by |
|---|---|---|---|---|---|
| 1 | Bluetooth init | `setup` (`lib.rs:92`) | `tauri::async_runtime` | `DeviceContext` created or failed | finishes |
| 1b | Database check | `setup` (`lib.rs`) | `tauri::async_runtime` | the database opened or failed | finishes |
| 2 | APP_ERROR emitter | `setup` → `spawn_emitters` (`app/emitters.rs`) | `tauri::async_runtime` | app exit | channel never closes |
| 2b | WORKOUT_STATUS emitter | `setup` → `spawn_emitters` | `tauri::async_runtime` | app exit | the `watch` sender is never dropped |
| 3 | Measurement emitter (RIDE_DATA, HEART_RATE) | `setup` → `spawn_emitters` | `tauri::async_runtime` | app exit | the broadcast sender is never dropped |
| 4 | DEVICES_UPDATED emitter | `setup` → `spawn_emitters` | `tauri::async_runtime` | app exit | channel never closes |
| 4b | BLUETOOTH_STATUS emitter | `setup` → `spawn_emitters` | `tauri::async_runtime` | app exit | the `watch` sender is never dropped |
| 4c | RECORDING_UPDATE emitter | `setup` → `spawn_emitters` | `tauri::async_runtime` | app exit | channel never closes |
| 5 | Central event loop | `DeviceContext::start_event_listener` (`device_context.rs:348`) | `tokio::spawn` | cancel, or the next start | `CancellationToken` (`select!`) |
| 5b | Adapter state follower | `DeviceContext::watch_adapter_state` → `follow_adapter_state` (`adapter_state.rs`), once per created context | `tokio::spawn` | the adapter's event stream ends (status becomes `unknown`), or the next `watch_adapter_state` | `CancellationToken` (`select!`) |
| 6 | Discovery filter | `DeviceDiscovery::start` (`discovery.rs`) | `tokio::spawn` | cancel or channel close | `CancellationToken` (`select!`) |
| 7 | Indoor Bike Data stream | `RideDataProvider::start_stream` → `FitnessMachineService::get_indoor_bike_data` | `tokio::spawn` | `stop_stream` or `Trainer::shutdown`. Survives link loss: takes the next session's channel and subscribes again after every new link | `CancellationToken` (child of the trainer token, `select!`); the provider keeps the `JoinHandle` |
| 8 | Workout runner | `WorkoutHandle::start` (`velo-workout/src/runner.rs`) | `tokio::spawn` | all segments done, or Stop | `Command::Stop`, then `JoinHandle::abort` after 1 s (`WorkoutHandle::stop`); abort on drop |
| 8b | Per-workout task | `WorkoutState::start` → `follow_workout` (`ride/workout.rs`) | `tokio::spawn` | a terminal phase, or the runner is gone | ends by itself |
| 8c | Workout recorder | `WorkoutState::start` → `Recordings::start` → `WorkoutRecorder::start` (`velo-workout/src/recorder.rs`) | `tokio::spawn` | the record is in the journal (the runner's end, or its events channel closing, ends the recording; after that it retries, waiting 1 s doubling to 60 s) | ends by itself; `Recordings` keeps the handle until then and `session::shutdown` awaits it (`Recordings::finished`) |
| 9 | Notification session (one per link) | `GattLink::adopt_link` (the FMS's) (on connect, or when a link without a session is found) | `tokio::spawn` | reset (connect, disconnect, link down, close), or stream end | `CancellationToken` in `LinkState` (`select!`) |
| 10 | Link supervisor | `Trainer::setup` → `link_supervisor::supervise_link` | `tokio::spawn` | `Trainer::shutdown` | `CancellationToken` (`select!`); `shutdown` awaits it, aborts after 2 s |
| 11 | Target writer | `Trainer::setup` → `TargetWriter::start` (`ride/target.rs`) | `tokio::spawn` | `Trainer::shutdown`, or the `TargetWriter` is dropped | `CancellationToken` (`select!`, also during a write); `shutdown` awaits it, aborts after 2 s |
| 12 | Trainer event mapper | `Trainer::setup` → `forward_events` (`ride/trainer.rs`) | `tokio::spawn` | `Trainer::shutdown` | `CancellationToken` (`select!`); `shutdown` awaits it, aborts after 2 s |
| 13 | Heart rate session (one per link) | `GattLink::adopt_link` (the HRS's; on connect, or when the supervisor finds a link without a session) | `tokio::spawn` | reset (connect, disconnect, link down, close), or stream end | `CancellationToken` in its `LinkState` (`select!`) |
| 14 | Heart rate link supervisor | `HeartRateMonitor::setup` → `link_supervisor::supervise_link` | `tokio::spawn` | `HeartRateMonitor::shutdown` | `CancellationToken` (`select!`); `shutdown` awaits it, aborts after 2 s |
| 15 | Heart rate forwarder | `HeartRateMonitor::setup` → `forward_measurements` (`ride/heart_rate_monitor.rs`) | `tokio::spawn` | `HeartRateMonitor::shutdown` | `CancellationToken` (`select!`); `shutdown` awaits it, aborts after 2 s |

Besides the tasks, `velo-store` runs one OS thread, `velo-db`, that owns the database
connection and runs one job at a time. It starts on the first call and ends when the last
`Store` clone is dropped. A thread that died is replaced on the next call.

Tasks 7, 8, 10–12, 14 and 15 keep their `JoinHandle`s: `HeartRateMonitor::shutdown` awaits 14
and 15, `Trainer::shutdown` awaits 7 and 10–12, and
`WorkoutHandle::stop` awaits 8. Tasks 5, 5b, 6, 8b and 9 are detached and stop cooperatively.

### Synchronization

- Async state uses `tokio::sync::{Mutex, RwLock}` when guards are held across `.await`, and
  `std::sync::Mutex` for small state that is never held across one.
- `DeviceContext` keeps the btleplug `Adapter` without a lock (a cheap `Clone` handle with
  `&self` methods), and `FitnessMachineService` keeps the `Peripheral` the same way. Its
  characteristics are found once in `new`, so they need no lock either. The control point is an
  `Arc<ControlPointClient>`: its response receiver is a `Mutex` held from write to response, so
  procedures run one at a time, and control is an `AtomicBool`. `RideController` and
  `RideDataProvider` hold their own `FitnessMachineService` clone without a lock.
- `FitnessMachineService`'s `GattLink` has two locks. **Lock order: `connecting`, then
  `state`, then the handler's own lock (`NotificationRouter::indoor_bike_data`), which
  `on_link_lost` takes while `state` is held.**
  - `connecting` (tokio `Mutex`) serializes `connect`, `disconnect` and adopting a link, and is
    held across their BLE calls, so task 10, task 7 and a control point command adopting or
    reconnecting at the same time don't reset each other's link state. `is_connected`,
    `subscribe` and `read` never take it.
  - `state` (`std::sync::Mutex`, never held across an await) holds what doesn't survive the
    link: the subscribed characteristics, the session (task 9) with its id and token, and a
    generation that every reset bumps, so a subscribe that finishes after a reset doesn't
    record a subscription for the new link. Task 7's Indoor Bike Data sender is in the
    `NotificationRouter`, tagged with its session id; `GattLink::with_session` opens it while
    `state` is held, and `on_link_lost` drops it, so it ends with the session.
- Every BLE call has a timeout: connect 10 s (`CONNECT_TIMEOUT` in `connectivity.rs`, then a
  best-effort `disconnect`; also for `try_connect_to_device`), `discover_services`
  10 s, subscribe, read, control point write, disconnect and getting the notification stream
  5 s (`GATT_TIMEOUT`), `is_connected` 2 s (then `false`). Creating the `DeviceContext`
  (`Manager::new` and listing adapters) 5 s (`CREATE_TIMEOUT`), so a hanging D-Bus doesn't keep
  `Slot<DeviceContext>` locked. Starting and stopping a scan, getting the adapter's event
  stream and reading its state 5 s (`SCAN_TIMEOUT`).
- Scanning: `DeviceContext`'s `ScanState` counts the callers that need a scan (discovery and
  `get_devices`, which scans 8 s and then ends its scan). The adapter scans from the first start
  to the last stop, so one caller doesn't stop the other's scan. Its `Mutex<usize>` is held
  across the adapter call. The adapter stops scanning when Bluetooth is switched off, so
  task 5b calls `ScanState::restart` when it comes back on: it starts the scan again if it
  has users, without changing them.
- `DeviceDiscovery` holds its token `Mutex` for the whole `start` and `stop`, so a stop waits
  for a start in progress. It is its only lock: `DeviceContext` synchronizes itself.
- The DEVICES_UPDATED emitter (task 4) marks the trainer's device as connected with
  `ConnectedDevices::is_connected`, which uses `Trainer::is_connected_to`: the peripheral id (addresses aren't unique on every platform)
  and `FitnessMachineService::is_link_up` (the link has a session), not `is_connected`, so an
  advertisement costs no D-Bus call. It updates the list on each `DeviceInfo`, when
  `Slot<Trainer>::changes` changes, and when the trainer's `link_up_changes` does: the FMS
  publishes `is_link_up` to a `watch` while it holds the `GattLink`'s `state`, whenever a session starts
  or ends. The heart rate monitor's device is marked the same way, through
  `HeartRateMonitor::is_connected_to`, `Slot<HeartRateMonitor>::changes` and the
  `HeartRateService`'s `link_up_changes`. Each slot is a `Followed` (the slot's changes and
  the current device's `link_up_changes`, through `ConnectedDevice`), whose `changed` is
  cancel safe, since `follow_devices` races both in a `select!`. Discovery already classified
  each device (`DiscoveredDevice::kind`). The loop is `follow_devices`, tested against `FakePeripheral`.
- `HeartRateService` is a `GattLink` too, so it has the same locks, in the same order, and the
  same `closed` flag. Its handler subscribes to Heart Rate Measurement on every adopted link
  and has no lock of its own.
- `GattLink.link` (the FMS's `link_changes`) is a `watch` channel counting new links (connects and adopted
  links). Task 7 waits on it to subscribe again, task 11 to apply the target again.
- The central event loop and the discovery filter forward with `try_send`: a slow consumer drops an
  advertisement instead of stalling all central events.
- Stream lifetimes are controlled with `tokio_util::sync::CancellationToken`s stored in
  `Mutex<Option<CancellationToken>>` (`DeviceDiscovery`) or `RwLock<CancellationToken>`
  (`DeviceContext`). `RideDataProvider`'s are children of the trainer token.

## Channels and events

```mermaid
flowchart LR
    subgraph BLE
        CE[central event loop<br/>task 5]
        FP[discovery filter<br/>task 6]
        IBD[IBD stream<br/>task 7]
    end
    WT[workout runner<br/>task 8]
    WF[per-workout task<br/>task 8b]
    TE[trainer event mapper<br/>task 12]
    TW[target writer<br/>task 11]
    BI[bluetooth init<br/>task 1]
    AS[adapter state follower<br/>task 5b]

    CE -- "DeviceInfo (mpsc 32,<br/>per subscriber)" --> FP
    FP -- "DiscoveredDevice (mpsc 32)" --> E4[DEVICES_UPDATED emitter<br/>task 4]
    IBD -- "Measurement (broadcast 64)" --> E3[measurement emitter<br/>task 3]
    IBD -- "Measurement (broadcast 64)" --> REC[workout recorder<br/>task 8c]
    WT -- "WorkoutEvent (unbounded mpsc)" --> REC
    REC -- "journal calls (velo-db thread)" --> DB[(velo.db)]
    REC -- "LiveUpdate (mpsc 64, try_send)" --> E4c[RECORDING_UPDATE emitter<br/>task 4c]
    E4c -- "recording_update<br/>RecordingUpdate" --> UI
    HRS[heart rate session<br/>task 13] -- "HeartRateMeasurement (broadcast 16)" --> HF[heart rate forwarder<br/>task 15]
    HF -- "Measurement (broadcast 64)" --> E3
    HF -- "Measurement (broadcast 64)" --> REC
    WT -- "Target (watch)" --> TW
    TW -- "AppError (mpsc 32, try_send)" --> E2[APP_ERROR emitter<br/>task 2]
    WT -- "WorkoutStatus (watch)" --> WF
    TE -- "TrainerEvent (broadcast 16)" --> WF
    WF -- "Pause/Resume (try_send)" --> WT
    WF -- "WorkoutProgress (watch), on each status change" --> E2b[WORKOUT_STATUS emitter<br/>task 2b]
    BI -- AppError --> E2
    BI -- "BluetoothStatus (watch),<br/>setup failed" --> E4b[BLUETOOTH_STATUS emitter<br/>task 4b]
    AS -- "BluetoothStatus (watch)" --> E4b
    CMD[pause/resume/stop_workout,<br/>set_workout_intensity] -- "Command (mpsc 8, try_send)" --> WT

    E4 -- "devices_updated<br/>BluetoothDevice[]" --> UI((frontend))
    E3 -- "indoor_bike_data<br/>RideData" --> UI
    E3 -- "heart_rate<br/>HeartRateData" --> UI
    E2 -- "app_error<br/>AppError" --> UI
    E2b -- "workout_status<br/>WorkoutProgressDto" --> UI
    E4b -- "bluetooth_status<br/>BluetoothStatusDto" --> UI
```

| Event (`app/events.rs`) | Name | Payload | Producer |
|---|---|---|---|
| `DEVICES_UPDATED` | `devices_updated` | `Vec<BluetoothDevice>` (trainers and heart rate monitors, by `kind`) | task 4: keeps a `DeviceList` and emits it when a `DiscoveredDevice` changes it, or the trainer's or the heart rate monitor's device connects or disconnects |
| `RIDE_DATA` | `indoor_bike_data` | `RideData` (`{ speed, power, cadence, distance, timestamp }`, each value null when the trainer didn't send it) | task 3, for each trainer `Measurement` on the broadcast |
| `HEART_RATE` | `heart_rate` | `HeartRateData` (`{ heartRate, timestamp }`, `heartRate` null without skin contact) | task 3, for each heart rate `Measurement`, about once a second while a monitor is connected |
| `APP_ERROR` | `app_error` | `AppError` (`{ kind, message }`) | task 2 |
| `WORKOUT_STATUS` | `workout_status` | `WorkoutProgressDto` (`{ phase, elapsedMs, totalMs, targetPower, ftp, intensity }`) | task 2b, on each change of the latest workout's progress: about once a second while it runs, and when it pauses, resumes, finishes or is stopped (also by `replace_trainer`). A `watch` keeps the latest. |
| `RECORDING_UPDATE` | `recording_update` | `RecordingUpdate` (`{ recordingId, seq, tMs, workoutMs, event: { kind, ... } }`) | task 4c, for each event the recorder collects, right away (before any flush). A full channel drops one; the frontend sees the gap in `seq` and fetches `get_live_recording` again. |
| `BLUETOOTH_STATUS` | `bluetooth_status` | `BluetoothStatusDto` (`"on" \| "off" \| "unknown" \| "unavailable" \| "unauthorized"`) | task 4b, on each change. A `watch` keeps only the latest value, so a quick off and on can arrive as just `on`. |

## Data flows

### Device discovery and connection (the UI flow)

```mermaid
sequenceDiagram
    participant UI
    participant Cmd as commands
    participant DC as DeviceContext
    participant FP as DeviceDiscovery task
    participant E as DEVICES_UPDATED emitter
    participant T as Trainer slot

    UI->>Cmd: start_device_discovery
    Cmd->>DC: add_event_listener + start_event_listener (scan, spawn task 5)
    Cmd->>FP: spawn task 6
    DC-->>FP: DeviceInfo (discovered / advertisement)
    FP-->>E: DiscoveredDevice (an FTMS indoor bike or a heart rate monitor, with its kind)
    E->>E: update DeviceList (id, name, address, is_connected)
    E-->>UI: devices_updated (only if the list changed)
    UI->>Cmd: connect_to_device(deviceId)
    Note over Cmd: session::connect_trainer
    Cmd->>T: replace_trainer(None) (stop workout, shut down + disconnect old trainer)
    Cmd->>DC: connect (DeviceConnector: try_connect_to_device, the PeripheralId as text)
    Cmd->>DC: discover_services, then FitnessMachineService::find (FMS + control point)
    Cmd->>Cmd: Trainer::setup(fms) (request control)
    Cmd->>T: replace_trainer(new)
    Note over Cmd: no FMS (unsupportedDevice), services not readable (connection) or setup failed: disconnect_best_effort, return the error
```

### Ride data

`Trainer::setup` starts it (a trainer without Indoor Bike Data is set up all the same, with a
warning) → `RideDataProvider::start_stream` connects if needed →
`FitnessMachineService::get_indoor_bike_data` asks the link's session (task 9) for an Indoor
Bike Data channel (bounded, 32; the session drops records with a warning when it is full),
subscribes to Indoor Bike Data (if needed) and spawns task 7. Task 7 parses each value
(`parse_indoor_bike_data`), merges split records (`IndoorBikeDataAssembler`, §4.19), maps
complete records to a `Measurement` (`trainer_measurement`, `ride/measurement.rs`) and
publishes them to the measurement broadcast, nobody listening being fine. Task 3 stamps each
(ms since the Unix epoch) as `RideData` and emits it as `indoor_bike_data`, which the Workout
page shows (`RideDataDisplay`, `src/ride/`). Each workout's recorder reads the same broadcast,
so recording doesn't depend on the emitter or the wire type.
`Trainer::shutdown` cancels the token. The channel ends with the session. Then
task 7 waits for the next `link` change (or 2 s), asks the new session for a channel, subscribes
again and starts over with a new assembler, so split records aren't merged across a link loss
(§4.18).

### Heart rate monitor

`connect_to_heart_rate_monitor(deviceId)` → `session::connect_heart_rate_monitor`:
`replace_heart_rate_monitor(None)` (shut down and disconnect the old monitor), connect through
the `DeviceConnector`, `discover_services` and `HeartRateService::find` (the Heart Rate
Service and its Heart Rate Measurement), the same `connect_and_set_up` as the trainer's, `HeartRateMonitor::setup`, then
`replace_heart_rate_monitor(new)`. A device without the service is `unsupportedDevice`, and
like a failed discovery or setup it is disconnected again. The trainer slot and the workout
aren't touched, and connecting or replacing the trainer doesn't touch the monitor, so it
stays connected through workouts and trainer changes.

`HeartRateMonitor::setup` takes a receiver of the service's measurements first, connects if
needed and starts a session (task 13): take the notification stream, subscribe to Heart Rate
Measurement, then read the stream, parse each measurement (`heart_rate.rs`) and publish it on a
`broadcast`. If that first subscribe fails, setup fails. Then it starts the link supervisor
(task 14), the same `supervise_link` as the trainer's: every 2 s it adopts a link that has no
session (a new subscribe), and reconnects a dropped link with backoff. Task 15 maps each
measurement to a `Measurement` (`heart_rate_measurement`; no heart rate while the sensor
reports no skin contact, or 0 bpm) and publishes it to the measurement broadcast, beside the
trainer's; task 3 emits it as `heart_rate`. The Workout page
shows it beside the ride data (`RideDataDisplay`). `HeartRateMonitor::shutdown` cancels tasks
14 and 15, waits for them (2 s), closes the service (which ends task 13 and refuses later
connects) and disconnects, unless the new monitor uses the same peripheral.

### Reconnecting

Task 10 runs for as long as the trainer is in the slot, with or without a ride data stream or
workout. It polls `is_connected` every 2 s (btleplug's notification stream doesn't end on link loss
on every platform) and reports each result to the `Link`:
- **Up:** `on_connected`. Without a session (the link came back without `connect`, e.g.
  restored by the OS, or the old stream ended), the FMS adopts the link: reset the link state,
  start a session, bump `link`. Task 7 then subscribes again and task 11 applies the target
  again (A6).
- **Down:** `on_disconnected` resets the link state (ending the session) unless the link is up
  again by the time it holds `connecting`. Then it calls `FitnessMachineService::connect` (which
  adopts the new link and bumps `link`) with a 10 s timeout per attempt, since a connect to a
  switched-off trainer can hang. `connect` itself has the same bound (`CONNECT_TIMEOUT`), and this one is a
second bound for any `Link`. Failed attempts are retried after 1 s, doubling up to 30 s. Control isn't
requested again here: the next control point command does that. The connection is behind the
`Link` trait, so the loop is tested against a fake with paused tokio time.

### Control point

`RideController` → `FitnessMachineService::send_command(ControlPointCommand)`: reconnect if the
link is down (which clears control and subscriptions), adopt the link if it has no session,
subscribe to control point indications and Fitness Machine Status if not done yet on this link,
then `ControlPointClient::send`: request control unless held, write, wait up to 5 s for the
`0x80` response with the same request op code, and map the result code to `ControlPointError`.

Task 9, the link's notification session, reads the peripheral's one `notifications()` stream
and routes by UUID: indications (`0x2AD9`) to `on_indication`, status (`0x2ADA`) to `on_status`
(Reset / Control Permission Lost clear control and bump `ControlPointClient::revocations`), and
Indoor Bike Data (`0x2AD2`) to task 7's channel. Every new link (a connect, or an adopted link)
starts one session, and every reset ends it. When its stream ends, it clears its own session
(not a newer one) and the subscriptions, and control counts as lost. A `ControlNotPermitted` response
re-requests control once and retries.

Targets go through the target writer (task 11), not straight to `RideController`. Callers
(`set_target_power`, the workout) call `TargetWriter::set`, which only updates a `watch` of the
desired `Target` and never waits for BLE. Task 11 calls `RideController::apply` with the latest
desired target (intermediate ones are dropped), with a 20 s timeout. It retries a failure after
1 s, doubling up to 30 s, and reports only the first error of a streak through the `ErrorSink`
(`AppErrorChannel::trainer_errors`, `app/channels.rs`) as `APP_ERROR`. A rejection
(`RideControllerError::is_rejection`: target or op code unsupported, invalid parameter) is
reported and not retried until a new target is set or the link is new. It applies the target again when
`FitnessMachineService::link_changes` changes (every connect) and, for a power target, when
`control_revocations` changes. `Target::Free` sends `release_command`: a flat road in
simulation mode (`0x11`), else resistance level 0, else the minimum power. Never Reset, so
Velo keeps control.

### Workout

```
import_workout(file)  session::import_workout: reads the file once, WorkoutParser: text ->
                      Workout { name, blocks }. Warmup and Cooldown are ramps, MaxEffort a
                      free ride, text events are ignored. Any other element, or a missing
                      or invalid attribute (a power must be a finite number), fails the
                      file (UnsupportedBlock / InvalidAttribute, with the line). Then
                      WorkoutLibrary::import stores it under the SHA-256 of the same
                      bytes, or returns the entry imported from them before
select_workout(id)    session::select_workout: WorkoutLibrary::get (decodes the blocks),
                      then stored in WorkoutState as a Selection (library id, name,
                      blocks) unless a workout is active
start_workout(ftp)    session::start_workout, holding the trainer slot (see Trainer above):
                      rejects ftp 0, no selected workout, then no trainer, then starts
                      the recorder (task 8c: subscribes to the measurements, gets the
                      runner's events channel) and only then
                      WorkoutHandle::start_observed(WorkoutPlan::new(blocks, ftp), the
                      trainer's TargetWriter, the events), through
                      WorkoutTrainer::from(&trainer)
                        └ task 8: segment_at(clock.elapsed()) -> set the segment's Target,
                          adjusted by the intensity (PAUSE_TARGET = Free while paused),
                          sleep until the segment ends (or 1 s for progress), handle
                          Pause/Resume/Stop/SetIntensity in between
                      spawns task 8b, which watches the WorkoutStatus and the
                      trainer's events
pause/resume_workout  clone the command sender under the lock, try_send after releasing it
set_workout_intensity like pause/resume, after rejecting an intensity that would give a
                      target at FTP 0 W (InvalidIntensity). Command::SetIntensity: task 8
                      sets the current segment's adjusted target right away
stop_workout          take the handle out under the lock, then WorkoutHandle::stop: Stop,
                      wait up to 1 s, abort, and set Free either way
```

Recording (task 8c): each measurement and runner event gets the next `seq` and its ms since
the start, goes into the recorder's `RecordBuilder` and a pending list, and the pending list
goes to `WorkoutJournal::append` every second and right after a pause, resume or intensity
change, beside the collecting. While the database fails, the events stay pending (same `seq`s),
the first failure of a streak is an `APP_ERROR` (`storage`), and the recorder calls less often:
1 s after a failure, doubling up to 60 s, and 60 s right away for an error retrying can't fix
(a database from a newer Velo, no app data folder). On the end the recorder writes
the `WorkoutRecord` with `finish`. If the app dies first, the journal holds everything up to the
last flush, and the next start's `Recovery::recover` rebuilds it with the same
`RecordBuilder`. A workout never waits for the database and starts while it is unavailable.

The recorder also sends each event as a `LiveUpdate` (with its workout time) to
`RecordingChannel` the moment it collects it, whether or not the database is up, and never
waits for it. `get_live_recording` asks the latest recorder (`Recordings::live_recording`) for a snapshot over a one-shot reply
(`Snapshots::get`), so the snapshot and its `lastSeq` match; the frontend skips updates up to
`lastSeq` and appends the rest.

The runner has one clock (`Clock`: time banked before the last pause plus time since the
resume, on tokio's `Instant`). Targets change exactly at segment boundaries, which are
absolute offsets from `WorkoutPlan`. When the workout ends, task 8 sets `Target::Free` (a flat
road, see [Control point](#control-point)) and publishes the terminal phase.

The intensity (`Intensity`, `velo-workout/src/intensity.rs`) adjusts each power target as
task 8 sets it: `Offset(w)` adds `w` W, `Percent(p)` takes `p` % (to the nearest watt). The
plan stays as it was built at the FTP, so segment boundaries don't move: a ramp keeps its
steps, shifted by an offset or scaled by a percentage. Every workout starts at
`Percent(100)`. Free rides and the pause target are unaffected, and a change while paused
applies on resume. Low targets can reach 0 W, which `RideController` clamps to the Supported
Power Range if the trainer has one. Only an intensity that leaves a target at FTP at 0 W is
rejected.

Pausing on the trainer pauses the workout. Task 9 passes every Fitness Machine Status to
`ControlPointClient::on_status`, which publishes it on a `broadcast` (`statuses()`, capacity
16). Task 12 maps them to `TrainerEvent`s: Stopped or Paused by the User (`0x02`) and Stopped
by Safety Key (`0x03`) give `PausedByUser`, Started or Resumed by the User (`0x04`) gives
`ResumedByUser`. Task 8b forwards those as `Command::Pause` / `Resume` with `try_send`. There
is one paused state, so a resume on the trainer also ends a pause started in the app. Velo's
own writes aren't notified back to it (§4.17.1), so this can't loop.

Task 8b publishes the workout's progress (`WorkoutProgress`) on every change of the runner's
status to `WorkoutState`'s `watch` (→ `workout_status` as a `WorkoutProgressDto`;
`get_workout_status` reads the latest). The Workout page follows that, not its own buttons, so pauses on the trainer and a
workout stopped by connecting a trainer show up. A runner that was aborted without publishing
an end is published as stopped. Each workout gets a number, and only the latest workout's task
publishes, so one that ends late can't overwrite a newer one. The status is terminal before an
end is published, so `WorkoutHandle::is_active` is already false when the frontend hears it,
and the next `select_workout` / `start_workout` works without `stop_workout`.

The runner only calls `TargetSink::set`, which never blocks. Retries and errors are task 11's
job. The command logic lives in `WorkoutState` (`ride/workout.rs`: `select`, `start`,
`send_command`, `set_intensity`, `stop`), so tests drive it without Tauri. Its errors are
`WorkoutError`, including its own `NoTrainer`, since `ride/` can't use `AppError`. `From<WorkoutError>`
(`app/error.rs`) maps that one to `AppError::NoTrainer`, so the frontend gets `noTrainer`. Runner tests use a
recording sink under paused tokio time.

## Database

`velo-store` keeps the workout library, the rider's profile and the completed workouts in one
SQLite file in the app data folder (`velo.db`, `velo-dev.db` in debug builds). Its modules are
under [Modules](#modules) and a recording's way into it under [Workout](#workout). This section
keeps why it is built this way and what it protects against.

A database problem never panics or exits the app, and never holds a workout up: the error is
reported, the ride goes on, and the call is repeated. If the app dies anyway, the recording up
to the last flush survives, so a hard kill loses about the last second.

### Decisions

| Question | Decision | Why |
|---|---|---|
| Driver | `rusqlite` with `bundled` | SQLite is compiled in, so every platform, mobile included, runs the same version without a system library (needs Rust 1.89). `sqlx` runs its SQLite driver on a thread anyway and needs macros or an offline setup and many more dependencies. `tauri-plugin-sql` runs SQL from the frontend, which spreads database access through the code. |
| Connections | One, owned by the `velo-db` worker thread | SQLite has a single writer anyway, and every access goes through one place. |
| Migrations | Hand-written, tracked with `PRAGMA user_version` | `rusqlite_migration` 2.6 needs Rust 1.95 and rusqlite 0.40, not our 0.41. Ours is about 40 lines and takes a backup (`VACUUM INTO`) before migrating. |
| Stored format | JSON beside a `format_version` column | `serde_json` was already a dependency, the data stays readable, and a one-hour ride is about 150 to 200 KB. |
| Three representations | A domain type, a storage DTO and an IPC DTO for the same data | The frontend never sees a storage DTO, and domain types carry no storage serde attributes, so neither the code nor the IPC contract can change a stored format by accident. (IPC still sends some domain types as they are; see "Structure" in `KNOWN_ISSUES.md`.) |
| Duplicate imports | `source_hash`: SHA-256 of the file's bytes | It doesn't change when the workout is renamed or stored in a new format, unlike a key on the name or on the encoded blocks. |
| Recorded series | Power, cadence, heart rate, speed, distance and target power | An export to Strava, Garmin or intervals.icu needs speed and distance, and they can't be filled in afterwards. |
| Missing values | `None`, and no point in the series | A recorded 0 W or 0 rpm the trainer never sent is wrong data. |
| Short recordings | Kept, however short | The rider deletes them from the history. |
| Riders | One (`user_profile` has only row 1) | Several would be a migration: a `riders` table and a `rider_id` on `completed_workouts`. |
| A completed workout's name | The name as ridden, kept on rename and delete | It records what happened. `workout_id` still links it to the library (`ON DELETE SET NULL`), and a `LEFT JOIN workouts` could show the current name without a schema change. |
| Live charts | The recording itself, streamed (`get_live_recording` plus `recording_update`) | Charts built from `indoor_bike_data` and `heart_rate` would lose their history when the page mounts again, and know nothing of pauses or workout time. |
| Chart time | Workout time (`workoutMs`), computed in Rust | Points line up with the planned blocks, whose offsets are workout time. Storage keeps only `t_ms` and the pauses. |

### What survives a failure

| What happens | What survives |
|---|---|
| The database fails during the ride | Everything: the recorder keeps it in memory and calls again (`RetryPolicy::Background` within a call, the recorder's backoff between calls) |
| A database job panics | Everything: rolled back and repeated |
| A panic in the recorder, a crash, SIGKILL | The journal up to the last flush (about 1 s lost, `tests/kill.rs`), recovered on the next start |
| A power cut | Everything up to the last commit (`synchronous=FULL`) |
| A damaged file | Renamed to `<file>.corrupt-<unix ms>` and reported; a new database takes its place. Never deleted. |
| A database from a newer Velo, or another program's file | Left as it is; the store is unavailable |
| A failed migration | The copy taken just before, `<file>.bak-v<N>`; each migration is its own transaction |
| The database still down at exit | The record, in a fallback file in `<file>.unsaved/`, imported on the next start. If even that can't be written, the journal up to the last flush |

## Error handling

- A library workout stored in a format this Velo can't read (a newer one) still lists, since
  the list reads only columns. Selecting it fails with `storage`, and the row stays as it is.
- Module errors are `thiserror` enums (`BluetoothError`, `ConnectionError`, `SubscriptionError`,
  `ControlPointError`, `RideControllerError`, `WorkoutParserError`, `WorkoutError`,
  `StoreError`) and convert into `AppError` with `?`. `Trainer::setup` only logs a `RideDataProviderError`.
- `AppError` serializes as `{ kind, message }`. `kind` is a stable string the frontend matches on
  (`src/errors.ts`), `message` is the `Display` text including the cause.
- Commands that use Bluetooth (`get_devices`, `start_device_discovery`,
  `connect_to_device`, `connect_to_heart_rate_monitor`) fail right away with `bluetoothOff` while it's off, and with
  `bluetoothUnavailable` (`BluetoothError::PermissionDenied`) while the OS denies access,
  instead of running into a timeout. `unknown` and `unavailable` don't stop them. Other
  adapter failures (scanning, a device that isn't found or doesn't connect) are `bluetooth`,
  failures on the trainer's link `connection`.
- Commands return errors. Spawned tasks have no caller, so they log and, when the user should
  know, send an `AppError` to `AppErrorChannel` (→ `app_error` event).
- Database calls retry transient errors (busy, locked, I/O, disk full, can't open, a panicked
  job or a dead worker) by their `RetryPolicy` and then return `StoreError`, which reaches the
  frontend as `storage`. A panic in a database job is caught and rolled back, so it never ends
  the worker thread (this needs `panic = "unwind"`, pinned in the root `Cargo.toml`).
- `unwrap`/`expect`/`panic!`/`todo!` are denied by clippy outside tests (root `Cargo.toml`,
  `[workspace.lints.clippy]`, for every crate).
  The panic hook is a last resort that logs.

## IPC surface

| Command | `commands/` | Args | Returns | Used by the UI |
|---|---|---|---|---|
| `get_bluetooth_status` | device | – | `BluetoothStatusDto` (latest value; changes come as `bluetooth_status`) | no |
| `get_devices` | device | – | `BluetoothDevice[]` (trainers and heart rate monitors) | yes |
| `start_device_discovery` | device | – | – | yes |
| `stop_device_discovery` | device | – | – | yes |
| `connect_to_device` | device | `deviceId` (`BluetoothDevice.id`; connects and sets up the trainer) | – | yes |
| `disconnect_from_device` | device | – (stops the workout, resets and disconnects the trainer; nothing without one) | – | yes |
| `connect_to_heart_rate_monitor` | device | `deviceId` (`BluetoothDevice.id` of a `heartRateMonitor`; connects and keeps it connected, measurements as `heart_rate`) | – | yes |
| `disconnect_from_heart_rate_monitor` | device | – (disconnects the heart rate monitor; nothing without one) | – | yes |
| `get_connected_fms_device` | device | – | `BluetoothDevice` | no |
| `set_target_power` | trainer (POC) | `power` (returns at once, failures as `APP_ERROR`) | – | no |
| `import_workout` | library | `file` (adds it to the library, or finds it there) | `WorkoutSummary` (`{ id, name, importedAt }`) | yes |
| `list_workouts` | library | – | `WorkoutSummary[]` (by name) | yes |
| `rename_workout` | library | `id`, `name` (trimmed, not empty) | `WorkoutSummary` | yes |
| `select_workout` | library | `id` (the workout `start_workout` runs) | `SelectedWorkout` (`{ id, name, blocks: Block[] }`) | yes |
| `delete_workout` | library | `id` | – | yes |
| `get_user_profile` | profile | – | `UserProfile \| null` (`{ name, weightKg, ftp }`; null before the first save) | yes |
| `save_user_profile` | profile | `profile` (`UserProfile`; the weight is stored to the gram, a weight or FTP of 0 is refused) | `UserProfile` as saved (name trimmed) | yes |
| `start_workout` | workout | `baseFtp` | – | yes |
| `stop_workout` / `pause_workout` / `resume_workout` | workout | – | – | yes |
| `set_workout_intensity` | workout | `intensity` (`{ kind: 'offset' \| 'percent', value }`, applied to each power target) | – | yes |
| `get_workout_status` | workout | – | `WorkoutProgressDto \| null` (latest; changes come as `workout_status`) | yes |
| `get_live_recording` | workout | – | `LiveRecording \| null` (the recording so far and its `lastSeq`, answered by the recorder task so they match; null when no workout records) | yes |
| `list_completed_workouts` | history | – | `CompletedWorkoutSummary[]` (`{ id, workoutName, startedAt, endedAt, end: 'finished' \| 'stopped' \| 'recovered', elapsedMs, pausedMs, workoutMs }`, the latest first, from the columns; not the one recording) | yes |
| `get_completed_workout` | history | `id` | `CompletedWorkoutDetail` (the summary plus `ftp`, `pauses`, `intensities`, `series` as in `LiveRecording`) | yes |
| `delete_completed_workout` | history | `id` (repeatable; a recording one is left alone) | – | yes |

Capabilities: `src-tauri/capabilities/migrated.json` (core, fs read, dialog, shell open, log).
Adding a command end to end: `.claude/skills/add-tauri-command/SKILL.md`.
