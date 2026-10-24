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
  event when `follow_workout` (`commands/workout.rs`) pauses the workout for the trainer. After
  a pause on the trainer the page still shows "running": Pause does nothing and Resume is
  disabled. The fix is an event with the runner's `WorkoutStatus`.

## Async / lifecycle

- **Stopping a workout for a trainer change can overlap the new trainer's setup.**
  `create_fms_for_connected_device` calls `stop_running_workout` and then `Trainer::setup`.
  `WorkoutHandle::stop` sets `Target::Free` on the *old* trainer's writer, whose task runs until `replace_trainer` shuts the old trainer down. On the same peripheral,
  the old and new `ControlPointClient` can then write to the control point at the same time.
  The trainer answers one of them with "Procedure Already In Progress". If that is the new
  trainer's Request Control, setup fails. The old writer only retries. Before T1.3, stop
  aborted the ticker and sent nothing.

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
  events (central event loop, task 5) would catch it. Candidate: T4.2.
- `FmsProvider::start_fms_discovery` releases the token lock before the listener is started
  (`fms_provider.rs:56`). A `stop` in that window is lost: scanning stays on with a central
  event task whose consumer is gone.
- `Slot::get_or_try_init` holds the write lock while `Manager::new()` runs. If D-Bus hangs,
  every Bluetooth command hangs.
- On exit, a peripheral picked with `connect_to_device` but without a trainer set up yet isn't
  disconnected: `session::shutdown` only shuts the trainer down. Nothing holds it in ERG, but
  the link may stay up until the OS drops it. T4.3's connection record would cover it.
