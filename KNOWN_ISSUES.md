# Known issues

Bugs and spec deviations that are known but not fixed yet. When you fix one, add a test that
pins the corrected behaviour where possible and delete the entry here in the same commit.

Line numbers were accurate when the entry was written. Search for the quoted code if they
have drifted.

## Bluetooth / FTMS spec deviations

Spec references (§x.y) point to `docs/FTMS_v1.0.pdf`. Background is in
`.claude/rules/bluetooth.md`.

- **Not verified on a trainer.** The control point, status and Indoor Bike Data code follows the
  spec and is tested against byte fixtures and `fms/testing.rs::SimulatedTrainer`, but not
  against real hardware yet. Resistance Level is read as s16 per GSS. Check it against captured
  bytes from a trainer that sends it.
- Only the power target is checked against Feature (`0x2ACC`) and clamped to its Supported
  Range. Speed, incline, resistance and cadence targets are sent unchecked (golden rule 7).
  That includes `release_command` (`ride_controller.rs`): on a trainer without simulation
  support, it sends resistance level 0 without reading the Supported Resistance Level Range
  (`0x2AD6`). If the trainer rejects it, the target writer retries every 30 s.

## Workout

- **`<Warmup>` and `<Cooldown>` blocks are skipped.** `workout_parser.rs` only knows
  SteadyState, Ramp, IntervalsT and FreeRide (`:68-124`) and logs other elements as unknown.
  Zwift `.zwo` files usually start with a Warmup and end with a Cooldown (both ramps from
  PowerLow to PowerHigh), so those workouts lose their first and last blocks.
- **The frontend doesn't see pauses and resumes made on the trainer.** `WorkoutPage.tsx` keeps
  its own `'running' | 'paused'` state, set only by its own buttons, and the backend emits no
  event when `follow_workout` (`workout/commands.rs`) pauses the workout for the trainer. After
  a pause on the trainer the page still shows "running": Pause does nothing and Resume is
  disabled. The fix is an event with the runner's `WorkoutStatus`.

## Async / lifecycle

- **Stopping a workout for a trainer change can overlap the new trainer's setup.**
  `create_fms_for_connected_device` and `init_fms` call `stop_running_workout` and then
  `Trainer::setup`. `WorkoutHandle::stop` sets `Target::Free` on the *old* trainer's writer,
  whose task runs until `replace_trainer` shuts the old trainer down. On the same peripheral,
  the old and new `ControlPointClient` can then write to the control point at the same time.
  The trainer answers one of them with "Procedure Already In Progress". If that is the new
  trainer's Request Control, setup fails. The old writer only retries. Before T1.3, stop
  aborted the ticker and sent nothing.

- **Lock order inversion in `FitnessMachineService`.** `subscribe` takes `service` →
  `peripheral` → `subscriptions` (`fitness_machine_service.rs:265-285`). `unsubscribe` takes
  `subscriptions` → `service` → `peripheral` (`:296-308`). Both running at once deadlock.
  Latent: `unsubscribe` isn't called yet.
- **`peripheral` is locked across `p.connect().await`** (`fitness_machine_service.rs:189`).
  `is_connected`, `peripheral_id`, `subscribe` and `disconnect` wait for the connect. That
  includes the device list emitter (`lib.rs:246`), `get_fms_devices`, and `replace_trainer`
  (which calls `peripheral_id` on the old trainer). Only the link supervisor bounds its connect
  (10 s). `start_stream`, `RideController::initialize` and the control point path don't.
- **If the control point listener ends while the link stays up, every command times out.** On
  stream end, the task calls `client.on_disconnect()` but leaves `0x2AD9` in `subscriptions`,
  so `ensure_control_point_ready` never starts a new listener (`:481-488`, `:530-533`).
- **A trainer that was shut down can reconnect.** A command that cloned the `Trainer` before
  `replace_trainer` (`set_target_power`, `start_emit_ibd`) still calls `connect()` after
  `shutdown`. That revives the connection, or starts a stream into the shared ride data channel,
  with no supervisor and nothing that stops it. Also, dropping btleplug's `connect` future
  (supervisor cancel, timeout) doesn't abort the OS connect on every platform.
- `link` only counts connects made through `FitnessMachineService::connect`. If the link comes
  back another way (OS reconnect, or a race with `is_connected` at `:181`), the
  subscription/control state isn't reset and the Indoor Bike Data task isn't told to subscribe
  again.
- `FmsProvider::start_fms_discovery` releases the token lock before the listener is started
  (`fms_provider.rs:56`). A `stop` in that window is lost: scanning stays on with a central
  event task whose consumer is gone.
- `Slot::get_or_try_init` holds the write lock while `Manager::new()` runs. If D-Bus hangs,
  every Bluetooth command hangs.
- No exit hook. Closing the window doesn't stop the workout, release control or disconnect, so
  the trainer stays at the last ERG target.
