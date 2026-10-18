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

## Workout

- **A target is sent once per step and never again.** `workout_controller.rs:151` sets
  `is_new_instruction = false` whether `set_target_power` succeeded or not, so a failed write
  isn't retried. After a reconnect, control is gone (§4.16.2.1) and nothing sends the target
  again until the next step. In a 5 min SteadyState, one timeout means 5 min at the wrong load.
- **Each step inside a block lasts one tick too long, and the block cuts off the last one.**
  The step countdown (`i2.duration < TICK_INTERVAL_MS`, `:156`) and the block countdown
  (`elapsed_ms >= total_duration`, `:166`) are two separate clocks. IntervalsT 3×(30 s/120 s)
  runs 31 s/121 s, and the last recovery gets 115 s. Tabata 8×(20 s/10 s): the 8th effort starts
  14 s late and lasts 16 s, and the final recovery is never sent. Ramp steps run 16 s instead of
  15.8 s. Block boundaries themselves are on time.
- **FreeRide, stop and finish leave the trainer in ERG at the last target.** FreeRide sends
  nothing (`// TODO unset target power`, `:141`). In `assets/workouts/sample.xml`, the 600 s
  FreeRide runs at 50 % FTP. Pause also keeps the target.
- **The tick loop waits for the BLE write.** The clock stops while `set_target_power` is
  pending: up to 4 × 5 s for the control point, and with no limit when it has to reconnect
  (`ensure_control_point_ready` → `connect()` has no timeout). `interval`'s default `Burst`
  then fires the missed ticks back to back. Pause/resume messages wait in a channel with
  capacity 2.
- **`pause_workout`/`resume_workout` hold `WorkoutAppState` across `send().await`**
  (`commands.rs:153`, `:164`). If the ticker is stuck in a BLE call and the channel is full
  (3 presses), `stop_workout` and `connect_to_device` (via `stop_running_workout`) wait for the
  lock too. Stop is what would abort the stuck ticker. On macOS a connect to a switched-off
  trainer doesn't time out, so this lasts until the trainer is back.
- `WORKOUT_FINISHED` is sent before the task ends, so `is_finished()` can still be false when
  the frontend reacts. The test `reports_when_all_blocks_are_done` sleeps 1 ms to work around it.
- **`<Warmup>` and `<Cooldown>` blocks are skipped.** `workout_parser.rs` only knows
  SteadyState, Ramp, IntervalsT and FreeRide (`:68-124`) and logs other elements as unknown.
  Zwift `.zwo` files usually start with a Warmup and end with a Cooldown (both ramps from
  PowerLow to PowerHigh), so those workouts lose their first and last blocks.

## Async / lifecycle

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
