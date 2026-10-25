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

## Frontend (PoC)

- **The "Init FMS context" button calls a removed command.** T4.3 removed
  `create_fms_for_connected_device`: `connect_to_device` sets up the trainer itself, so the
  button isn't needed and shows a "Failed to set up the trainer" toast. Delete it and `initFms`
  in `DevicePage.tsx` when the frontend is reworked.

## Workout

- **The frontend doesn't see pauses and resumes made on the trainer.** `WorkoutPage.tsx` keeps
  its own `'running' | 'paused'` state, set only by its own buttons, and the backend emits no
  event when `follow_workout` (`commands/workout.rs`) pauses the workout for the trainer. After
  a pause on the trainer the page still shows "running": Pause does nothing and Resume is
  disabled. The fix is an event with the runner's `WorkoutStatus`.

## Async / lifecycle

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
  events (central event loop, task 5) would catch it. T4.2's steps didn't cover it.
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
