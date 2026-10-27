# Known issues

Bugs and spec deviations that are known but not fixed yet. When you fix one, add a test that
pins the corrected behaviour where possible and delete the entry here in the same commit.

Line numbers were accurate when the entry was written. Search for the quoted code if they
have drifted.

## Bluetooth / FTMS spec deviations

Spec references (§x.y) point to `docs/FTMS_v1.0.pdf`. Background is in
`.claude/rules/bluetooth.md`.

- **Not verified on a trainer.** The control point, status and Indoor Bike Data code follows the
  spec and is tested against byte fixtures and `velo_ftms::testing::SimulatedTrainer`, but not
  against real hardware yet. Resistance Level is read as s16 per GSS. Check it against captured
  bytes from a trainer that sends it.
- Only the power target is checked against Feature (`0x2ACC`) and clamped to its Supported
  Range. Speed, incline, resistance and cadence targets are sent unchecked (golden rule 7).
  That includes `release_command` (`ride_controller.rs`): on a trainer without simulation
  support, it sends resistance level 0 without reading the Supported Resistance Level Range
  (`0x2AD6`). If the trainer rejects it, the error is reported once and the trainer stays at
  its last target.

## Heart rate monitor

- **Not verified on a heart rate monitor.** The measurement parser follows GSS and is tested
  against byte fixtures, `HeartRateService` against `FakePeripheral`, but nothing ran on a real
  strap yet. Check that discovery lists it (it must advertise `0x180D`, which the Heart Rate
  Profile only recommends), that `heart_rate` arrives about once a second, that it comes back
  after walking out of range, and how a strap without skin contact reports itself.
- **Connecting one device as the other kind can drop its link for a moment.** The connect
  commands don't check the other slot. `connect_to_device` on the heart rate monitor's device
  finds no FMS and disconnects it, and `connect_to_heart_rate_monitor` on the trainer's device
  does the same if it has no Heart Rate Service. The other supervisor reconnects within about
  2 s. The UI picks the command by the device's `kind`, so it doesn't happen from there, but a
  trainer that also advertises the Heart Rate Service is listed only as a trainer and can't be
  used as the monitor.
- **An exit during `connect_to_heart_rate_monitor` can leave the new link up**, as for
  `connect_to_device` (see "Async / lifecycle"): `shutdown` only sees the monitor once it is in
  its slot.

## Bluetooth status

- **Not verified on any platform.** The status (`bluetooth/adapter_state.rs`,
  `DeviceContext::watch_adapter_state`) is unit-tested against scripted states only. Check
  on Linux with `bluetoothctl power off`/`on` and `rfkill block bluetooth`: the
  `bluetooth_status` event, `bluetoothOff` from the commands, and that discovery finds
  devices again after Bluetooth comes back on. That restart calls `start_scan` again; if
  BlueZ kept the discovery session, it answers "already in progress", which is logged as a
  warning and is harmless. The macOS permission check (`unknown_status`, behind
  `cfg(target_vendor = "apple")`) has never been compiled: CI doesn't exist and development
  is on Linux. Build it on a Mac before relying on it.
- **Android never reports the state.** btleplug's droidplug `adapter_state()` always returns
  `Unknown` and sends no `StateUpdate`, so the status stays `unknown` and commands aren't
  stopped while Bluetooth is off. The planned fix, with the mobile work: a Kotlin Tauri plugin
  that reads `BluetoothAdapter` state, listens for `ACTION_STATE_CHANGED`, and also handles
  the runtime permissions (`unauthorized`) and the "turn on Bluetooth" request.
- **Windows reports a disabled radio as `unknown`.** btleplug maps `RadioState::Disabled`
  (switched off by firmware or a hardware switch) to `Unknown`, so the status shows
  `unknown` and commands try anyway. Telling it apart needs the `windows` crate's `Radio`
  API directly.
- **An `unavailable` status only changes when a Bluetooth command runs.** After a failed
  setup (bluetoothd not running, no adapter), nothing retries on its own, so the status stays
  `unavailable` after the problem is gone until the next scan or connect.
- **A removed adapter isn't noticed.** BlueZ sends no state change when a USB adapter is
  unplugged, and whether the adapter's event stream ends then (or when bluetoothd restarts)
  isn't verified. If it doesn't end, the status keeps its last value. Re-reading the state
  every 10 to 30 s would catch it.
- **The state follower costs a D-Bus call per BlueZ device event.** It has its own
  `central.events()` stream, and btleplug's BlueZ stream looks up the device for every
  device event (advertisements, RSSI), even those the follower drops. While scanning, that
  doubles those lookups. Folding the follower into the central event loop would avoid it,
  but that loop only runs during discovery.

## Discovery and connecting

- **Discovered devices are never removed from the list.** The DEVICES_UPDATED emitter's
  `DeviceList` (`follow_devices`, `app/emitters.rs`) only adds and updates devices, also across
  a stop and restart of discovery. A trainer that was switched off stays listed, and connecting
  to it runs into the connect timeout. What btleplug 0.11 reports (from its source, not
  verified on hardware): BlueZ's `events()` starts with a `DeviceDiscovered` for every device
  BlueZ has cached, in range or not. Later sightings come only as `DeviceUpdated` (an RSSI
  change; CoreBluetooth sends it on rediscovery too), which `discovered_device` ignores. No
  event says a device is gone. A fix would mark a device seen on `DeviceUpdated` and drop it
  after some time without a sighting, but not the connected trainer, which stops advertising.
  How often each platform reports a sighting decides that time, and needs a trainer to measure.

## Frontend (PoC)

- **The "Init FMS context" button calls a removed command.**
  `create_fms_for_connected_device` is gone: `connect_to_device` sets up the trainer itself, so the
  button isn't needed and shows a "Failed to set up the trainer" toast. Delete it and `initFms`
  in `DevicePage.tsx` when the frontend is reworked.
- **The live chart can keep cancelling its own snapshot fetch.** Until `get_live_recording` has
  answered, every `recording_update` makes `useLiveRecording` (`src/workout/useLiveRecording.ts`)
  call `invalidateQueries`, which by default cancels the running fetch and starts a new one.
  With a long recording (a large snapshot) and several updates a second, the snapshot may never
  arrive. Found by reading the code. A fix: keep the updates that come in while the fetch runs
  and apply those after its `lastSeq`, or pass `cancelRefetch: false`.
- **The live chart doesn't show what comes next.** `RecordingChart`
  (`src/workout/RecordingChart.tsx`) draws the power, the heart rate and the target the workout
  has set so far, but not the planned blocks still ahead. The points carry `workoutMs` and the
  blocks' offsets are workout time, so the blocks can go on the same axis.

## Database

Why it is built this way, and what it protects against: the Database section of
`docs/ARCHITECTURE.md`.

- **An error reported during setup can be lost.** The database check task (`lib.rs`) usually
  finishes within milliseconds of setup, which is likely before the webview has registered its
  `app_error` listener (`App.tsx`), and Tauri drops events nobody listens to yet. So a damaged
  file that was set aside, a foreign file or a database from a newer Velo may only show up in
  the log. The Bluetooth init task has the same problem. Found by reading the code, not
  verified. A fix: keep the errors from before the first listener and replay them, or have the
  frontend ask for them once it has mounted.
- **Recording is not verified with a trainer.** The recorder, `WorkoutHistory`, recovery and
  the SIGKILL test (`crates/velo-store/tests/kill.rs`) run against real SQLite, and the session
  tests against `FakePeripheral`, but no workout has been recorded from a real trainer and
  heart rate monitor yet. Check that the power, cadence, speed, distance and heart rate series
  fill as expected, and that a workout ended by closing the app is recovered on the next
  start.
- **A recording can miss its first measurements when the measurement broadcast lags.** The
  recorder reads the trainer's and the heart rate monitor's measurements from a broadcast
  (`MeasurementChannel`, 64 entries). It keeps receiving while the database is slow, so it
  only falls behind if its task gets no time for half a minute; then it logs "Missed N
  measurements" and those are lost.
- **The fallback file at exit is only logged.** When the database doesn't take a record within
  2 s of exiting, `session::shutdown` writes it beside the database (`velo.db.unsaved/`) and
  logs a warning; the app is closing, so nobody sees it. If even that write fails (the folder
  isn't writable, the disk is full), only the journal up to the last flush is left. The exit
  path is tested against `MemoryJournal` and the files against a temp dir, not by closing the
  real app while the database is down.
- **Damage found while the app runs isn't handled until the next start.** Opening runs
  `PRAGMA quick_check` and sets a damaged file aside. A job that hits `SQLITE_CORRUPT` later
  only fails (not retried), and every later call fails the same way until the app restarts and
  opening sets the file aside.
- **A database call has no deadline.** `Database::attempt` (`velo-store/src/database.rs`) waits
  for the worker's answer without a timeout, and `RetryPolicy` only limits how often a failed
  call is repeated. A command queued behind a slow job waits as long as that job takes: the
  first open (`quick_check`, and the `VACUUM INTO` backup before migrating a big file), a 5 s
  busy wait, a stalled file system. `RetryPolicy::Interactive` promises a quick answer but
  doesn't enforce it. Found by reading the code. A fix: a timeout on each Interactive attempt,
  returned as a transient error (the job still completes on the worker).
- **Recovery reads and removes the fallback files on a runtime thread.**
  `WorkoutHistory::import_unsaved` calls `UnsavedRecords::read_all` and `remove` (`std::fs`)
  inside the async `recover`, which blocks a tokio worker meanwhile. The files are small and it
  runs once at startup, so it's cheap today. `spawn_blocking`, or a job on the `velo-db` worker,
  would keep it from turning into a stall. (`keep` at exit runs inside `block_on` on the main
  thread, which is fine.)

## Async / lifecycle


- **Stopping and starting a workout within about a second can briefly set the new one free.**
  `WorkoutState::stop` (`ride/workout.rs`) takes the handle out under the lock but awaits
  `WorkoutHandle::stop` after releasing it, so a `start_workout` in between starts a new runner
  on the same `TargetWriter`. The old runner's end and `WorkoutHandle::stop` then both set
  `Target::Free`, which overrides the new workout's target until its runner sets it again, at
  most 1 s later. The new recording's target series doesn't show the gap. `replace_trainer`
  doesn't have this problem: it holds the trainer slot while it stops the workout. Found by
  reading the code. A fix: a stopping state in `WorkoutStateInner` that `start` rejects or
  waits for.
- **A connect that `shutdown` cancels may still complete in the OS.** `Trainer::shutdown`
  cancels the link supervisor, which drops a running `connect`. Dropping btleplug's connect
  future doesn't cancel the OS connect on every platform, and `disconnect()` returns early
  while the link is down. So the link can come up after the shutdown, with nothing owning it.
  `FitnessMachineService::connect` calls `disconnect()` after its own `CONNECT_TIMEOUT`, which
  should cancel the OS connect there. Neither case is verified on hardware.
- **A link that drops and comes back within one supervisor check can go unnoticed.** The
  supervisor polls `is_connected` every 2 s. If btleplug's notification stream doesn't end on
  link loss (it doesn't on every platform), the session survives, and a link the OS restores
  before the next check is taken for the old one. Subscriptions and control are then stale:
  Indoor Bike Data stops until the next link change, and the next command gets Control Not
  Permitted and requests control again. The adapter's `DeviceDisconnected`/`DeviceConnected`
  events (central event loop, task 5) would catch it.
- **An exit during `connect_to_device` can leave the new link up.** `session::shutdown` runs
  `replace_trainer(None)`, but a `connect_trainer` that is still connecting or setting up
  isn't in the slot yet, so nothing shuts it down. The 3 s exit limit ends the process anyway,
  and the OS drops the link then. A trainer only gets a target after setup, so it isn't left
  in ERG. Pinned by the ignored test `an_exit_during_a_connect_leaves_no_trainer_and_no_link`
  in `app/session.rs`.
- **Discovery can look started after the adapter's event stream ended.** Found by reading
  the code. Whether btleplug's `central.events()` stream ever ends (e.g. when bluetoothd
  restarts) isn't verified. If it does, the central event loop (task 5) stops, but
  `DeviceContext::service_data_subs` still holds discovery's sender, so the discovery filter
  (task 6) never sees its channel close. `DeviceDiscovery`'s token stays set, and
  `start_device_discovery` returns `Ok` without scanning until
  `stop_device_discovery` runs.

## Structure

Separation-of-concerns debt found in a review. Nothing is broken by it; fix an entry when its
area changes anyway.

- **Recording depends on the UI's event path.** The recorder's measurements come from the
  RIDE_DATA and HEART_RATE emitter tasks (`spawn_emitters`, `app/emitters.rs`), which convert
  the IPC payloads (`Measurement::from(&RideData)`, `ride/ride_data.rs`) and send them to
  `MeasurementChannel`. So the wire type's shape is tied to what recording needs, the path from
  the trainer to the recorder can't be tested without Tauri, and a panic in an emitter task
  stops recording too. A fix: the trainer's and the heart rate monitor's streams publish
  `Measurement`s to the broadcast themselves, the emitters and the recorder subscribe side by
  side, and `RideData` is made from the domain value instead of the other way round.
- **IPC types live in three places, and some are domain types.** `WorkoutProgress`
  (`ride/workout.rs`) and `ride/recording_dto.rs` are wire types in `ride/`, the library,
  history and profile ones are in `commands/`, and `commands/history.rs` borrows from
  `ride::recording_dto`. `Intensity`, `Phase` and `Block` derive serde in `velo-workout` and go
  over the wire as they are, so renaming a variant there changes the IPC contract without a
  compile error on either side. The store already keeps its formats apart (frozen `v1` DTOs per
  codec). A fix: one module that owns every wire type, explicit conversions, and no serde in
  `velo-workout`. `WorkoutError`'s `Serialize` derive is unused: `AppError` serializes itself.
- **`WorkoutHistory` has four jobs.** It is the history's read model (list, get, delete), the
  recorder's `RecordingJournal`, crash recovery, and the file-based `RecordFallback`
  (`velo-store/src/workout_history.rs`). The commands that hold it can call `begin`, `append`
  and `finish`, which they must never do, and `std::fs` code sits in the SQL repository. A fix:
  a read/delete `WorkoutHistory`, a journal type, and a `Recovery` that owns `UnsavedRecords`,
  all sharing the `Database`.
- **`WorkoutState` also keeps the recorders for shutdown.** Besides the selection, the runner,
  the progress and following the trainer's pauses, it holds every recorder until its record is
  saved (`recorders`, `recordings_finished` in `ride/workout.rs`). That is the records'
  lifecycle, not running a workout. A small `Recordings` type beside it would keep
  `WorkoutState` about the workout.
- **`app/session.rs` holds every flow that spans services:** the Bluetooth context and
  discovery, connecting and replacing the trainer and the heart rate monitor, importing and
  selecting workouts, starting a workout, and shutting down, about 365 lines before its tests.
  Splitting it by area (`session/devices.rs`, `session/workouts.rs`, `session/shutdown.rs`)
  keeps the commands thin without one large module.
