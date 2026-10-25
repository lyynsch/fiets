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
  (`0x2AD6`). If the trainer rejects it, the target writer retries every 30 s.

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

- **A failed service discovery is reported as an unsupported device.**
  `find_fms_in_peripheral` (`velo-ftms/src/fitness_machine_service.rs`) returns `None` when
  `discover_services` fails or times out, the same as for a device without an FMS, and
  `connect_trainer` (`app/session.rs`) turns `None` into `unsupportedDevice`. A trainer whose
  discovery failed once is reported as incompatible. `TrainerConnector::find_fms` would need
  to return the error.
- **`connect_to_device` connects by name.** `try_connect_to_device_by_name` takes the first
  peripheral in `central.peripherals()` whose local name matches, ignoring case. Two trainers
  with the same name can't be told apart, BlueZ's list includes cached devices that are out of
  range, and a device listed without a name ("unknown device") can't be connected. The device
  list is already keyed by `PeripheralId` (`DeviceList`), but `BluetoothDevice` doesn't carry it.
- **`get_fms_devices` marks every device connected on macOS.** Its `is_connected`
  (`commands/device.rs`) compares addresses, and CoreBluetooth reports `00:00:00:00:00:00` for
  every peripheral, so once a trainer is connected, every listed device is. The DEVICE_INFO
  emitter compares `PeripheralId`s instead (`is_trainer_device`, `app/emitters.rs`). It also
  lists every FTMS machine (treadmills, rowers), while discovery keeps only indoor bikes
  (`advertises_indoor_bike`).
- **The discovered devices' `isConnected` goes stale.** The DEVICE_INFO emitter computes it
  only when an advertisement arrives, and `device_info` (`bluetooth/device_context.rs`) drops
  `DeviceConnected`/`DeviceDisconnected`. A connected trainer usually stops advertising, so it
  stays listed as not connected. Devices are never removed from the list either. The frontend
  doesn't show `isConnected` yet.

## Frontend (PoC)

- **The "Init FMS context" button calls a removed command.**
  `create_fms_for_connected_device` is gone: `connect_to_device` sets up the trainer itself, so the
  button isn't needed and shows a "Failed to set up the trainer" toast. Delete it and `initFms`
  in `DevicePage.tsx` when the frontend is reworked.

## Workout

- **The frontend doesn't see pauses and resumes made on the trainer.** `WorkoutPage.tsx` keeps
  its own `'running' | 'paused'` state, set only by its own buttons, and the backend emits no
  event when `follow_workout` (`ride/workout.rs`) pauses the workout for the trainer. After
  a pause on the trainer the page still shows "running": Pause does nothing and Resume is
  disabled. The fix is an event with the runner's `WorkoutStatus`. The same goes for a workout
  that `replace_trainer` (`app/session.rs`) stops because a trainer is connected.
- **The parser drops blocks it can't read, which shifts the workout.** `WorkoutParser`
  skips unknown elements (e.g. `MaxEffort`) and blocks with a missing or invalid attribute
  with only a debug log, and `parse_workout` returns the rest. Every later block then starts
  earlier than in the file, and the frontend isn't told.

## Async / lifecycle

- **A failed trainer setup leaves the FMS's notification session running.** When
  `Trainer::setup` fails (e.g. Request Control is refused), `connect_trainer` disconnects the
  peripheral with `disconnect_best_effort` but never closes the FMS that `RideController::initialize`
  connected. Its session task ends only when the notification stream does, and on BlueZ that
  stream doesn't end on disconnect. Each failed setup leaves one task holding an FMS clone.
  Calling `fms.close()` before disconnecting would end it.
- **A workout can start on a trainer that is being replaced.** `start_workout`
  (`commands/workout.rs`) reads the trainer slot before `WorkoutState::start` takes its lock. If
  `connect_trainer`'s first `replace_trainer(None)` runs in between, the workout starts on the
  shut-down trainer, whose target writer has stopped. The second `replace_trainer` stops it, but
  if the connect fails there is none, and the workout "runs" without setting any target or
  reporting an error.
- **The target writer retries errors that can't go away.** `write_targets` (`ride/target.rs`)
  retries every failure, up to every 30 s, for as long as the target is wanted:
  `PowerTargetUnsupported`, `OpCodeNotSupported` and `InvalidParameter` included.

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
  `DeviceContext::service_data_subs` still holds the provider's sender, so the FMS filter
  (task 6) never sees its channel close. `FmsProvider`'s token stays set, and
  `start_fms_device_listener` returns `Ok` without scanning until
  `stop_fms_device_listener` runs.
