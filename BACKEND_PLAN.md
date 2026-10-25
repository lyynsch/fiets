# Backend plan

The work plan for the Rust backend (`src-tauri/`). It comes from an architecture review on
2026-10-17 of `fix/trainer-reconnect` at `315c628`. At that commit, 95 tests pass, `cargo clippy`
is clean, and `cargo check --release` gives 40 warnings. The plan replaces
`docs/ARCHITECTURE_REVIEW.md`, which was out of date and is deleted (T0.1).

**Scope:** backend only. The frontend (`src/`) is a proof of concept, so this plan doesn't
update it. A task may change what a command or event does. If the PoC breaks because of that,
say so in the commit message and leave it. Keep command names and argument keys unless a task
says to change them.

Contents: [How to work through this plan](#how-to-work-through-this-plan) ·
[Status](#status) · [Decisions](#decisions) · [Ground rules](#ground-rules) ·
[Phase 0](#phase-0--groundwork) · [Phase 1: workout](#phase-1--workout) ·
[Phase 2: FTMS link](#phase-2--ftms-link-and-locking) ·
[Phase 3: modules](#phase-3--module-structure) ·
[Phase 4: lifecycle](#phase-4--lifecycle-and-discovery) ·
[Phase 5: tests](#phase-5--test-coverage) · [Testing plan](#testing-plan) ·
[Hardware checklist](#appendix-a--hardware-checklist) ·
[Reference](#appendix-b--reference-facts) · [Session log](#session-log)

---

## How to work through this plan

Each task (`T…`) should fit in one session and end in one commit. Follow these steps in every
session:

1. **Orient.**
   - Run `git status` and `git log --oneline -5`.
   - Read [Status](#status), [Decisions](#decisions), [Ground rules](#ground-rules) and the
     task's own section.
   - Read `CLAUDE.md`, `.claude/rules/rust.md`, and the `KNOWN_ISSUES.md` entries the task
     lists under **Fixes**.
   - Read every file under **Files** before you edit it. Line numbers here were correct at
     `315c628`. If they have drifted, search for the quoted code.
2. **Pick the task.** Take the one the user names. Otherwise take the first `todo` row in
   [Status](#status) whose dependencies are all `done`. If the task needs a decision that is
   still `open`, ask the user first, using the options in [Decisions](#decisions), and write
   their answer there.
3. **Mark it.** Set the task's status to `in progress`.
4. **Do it.** The tests under **Tests** are the acceptance criteria, so write them with the
   code, and test the new behaviour where you can. Use the fakes and conventions in
   [Testing plan](#testing-plan). A task marked *(ask first)* needs the user's go-ahead.
5. **Verify.**
   - `devtools/verify_backend.sh` must pass. It runs check, clippy and test with `--locked`.
   - `cargo check --release` and `cargo check --all-targets` must show 0 warnings (since
     T3.1). Before T3.1 the rule was "no more than before", with T1.1 as the one exception.
6. **Update these in the same change:**
   - This file: set the task to `done`, and add a line to [Session log](#session-log). Record
     anything the next session needs: deviations from the plan, follow-ups, new findings.
   - `KNOWN_ISSUES.md`: delete the entries the task fixed. Add bugs you found but didn't fix.
   - `docs/ARCHITECTURE.md` and the architecture block in `CLAUDE.md`: update them when
     modules, tasks, channels or data flows change. Each task names the sections.
7. **Commit only when the user asks.**
   - Base the work on `fix/trainer-reconnect` until `315c628` is merged into `main`. The plan
     builds on its link supervisor. After the merge, base it on `main`.
   - Use one branch per task unless the user names one: `<type>/<task-id>-<slug>`, for
     example `fix/t1-2-target-writer`.
   - Follow the history's message style (`fix: …`, `refactor: …`, `test: …`) and end with
     the attribution line.
8. **Report.** Say what changed and what the tests showed. Say that BLE behaviour wasn't
   tested on a trainer, unless the user ran the [hardware checklist](#appendix-a--hardware-checklist).

Don't start the next task in the same session unless the user asks. If a task turns out too
big, split it in this file (T1.3a, T1.3b), finish the first part cleanly, and leave the rest as
`todo`.

---

## Status

Status values: `todo`, `in progress`, `done (<short sha>)`, `blocked (<reason>)`.

| ID | Task | Depends on | Status |
|---|---|---|---|
| T0.1 | [Docs groundwork: plan entry point, retire the old review](#t01-docs-groundwork) | – | done (c045b19) |
| T0.2 | [Spawn rule: `tokio::spawn` below the app layer](#t02-spawn-rule) | – | done (e0de08a) |
| T1.1 | [`WorkoutPlan`: blocks → absolute segments (pure)](#t11-workoutplan) | – | done (c1db7c3) |
| T1.2 | [`TargetWriter`: non-blocking, retried, re-applied targets](#t12-targetwriter) | T0.2, T1.1, D2 | done (19ac770) |
| T1.3 | [Workout runner and handle; rewrite the workout commands](#t13-workout-runner) | T1.2, D1 | done (c948151) |
| T1.4 | [Trainer pause/resume pauses the workout](#t14-trainer-pause-and-resume) | T1.3 | done (8c17e06) |
| T2.1 | [`GattPeripheral` seam, `FakePeripheral`, characterization tests](#t21-gattperipheral-seam) | T0.2 | done (a1dab9e) |
| T2.2 | [Lock-free `FitnessMachineService`, timeouts on every BLE call](#t22-lock-free-fitnessmachineservice) | T2.1 | done (e8493f5) |
| T2.3 | [A shut-down trainer stays down](#t23-trainer-lifetime) | T1.2, T2.2 | done (bf1f682) |
| T2.4 | [One notification dispatcher per link; detect OS reconnects](#t24-notification-dispatcher) | T2.2 | done (94b8d14) |
| T3.1 | [Delete dead code and the crate-wide `allow`](#t31-dead-code) | Phases 1–2 | done (ccf1a6b) |
| T3.2 | [App layer: move commands, channels and slot helpers](#t32-app-layer) | T3.1 | done (8792ec1) |
| T3.3 | [Workspace crates *(optional, ask first)*](#t33-workspace-crates) | T3.2 | done (uncommitted) |
| T4.1 | [Exit hook: stop the workout, release ERG, disconnect](#t41-exit-hook) | T1.3, T2.3 | done (6772afd) |
| T4.2 | [Discovery and adapter: races, timeouts, scan handling](#t42-discovery-and-adapter) | T2.2 | done (3037d53) |
| T4.3 | [One connection record *(optional, ask first)*](#t43-one-connection-record) | T3.2 | done (uncommitted) |
| T5.1 | [Parser coverage; Warmup/Cooldown blocks](#t51-parser-coverage) | – | done (35e29ef) |
| T5.2 | [Property tests *(optional, ask first: new dev-dependency)*](#t52-property-tests) | T1.1 | done (uncommitted) |
| T5.3 | [Hardware session and captured fixtures *(needs the user and a trainer)*](#t53-hardware-session) | T1.3, T4.1 | todo |
| T5.4 | [Session tests: connect, replace and shut down the trainer](#t54-session-tests) | T4.3 | done (c73e8a7) |
| T5.5 | [Discovery tests: `FmsProvider` start, stop and filter](#t55-discovery-tests) | T4.2, T5.4 | done (uncommitted) |

Recommended order: T0.x first, then Phase 1, which matters most to riders. Phase 2 can be done
alongside it. T5.1 can be done at any time. Phase 3 comes after Phases 1 and 2, so code isn't
moved just before it is rewritten.

---

## Decisions

### D1: What the trainer does while a workout is paused. **Status: decided** (the user, 2026-10-18: the recommendation, `PAUSE_TARGET = Target::Free`)

The user asked whether the target can be unset. **Not directly.** FTMS has no op code that
clears a target (§4.16.1, Table 4.15). These are the ways to get the trainer out of ERG:

| Option | Op code | Needs (Feature `0x2ACC`, target setting bits) | What the spec says | Downside |
|---|---|---|---|---|
| Reset | `0x01` | nothing; mandatory op code | "set the control parameters to their respective default values (e.g., target speed set to 0, inclination set to 0)", Training Status Idle, time fields 0 (§4.16.2.2) | **Revokes control** (§4.16.2.1): the next target needs Request Control again. The spec doesn't say what "default" means for an indoor bike. It also resets the trainer's session time. |
| Stop or Pause | `0x08` + `0x02` | nothing; mandatory | the trainer only stops updating its time fields (§4.16.2.9) | It says nothing about targets, so it isn't a way to unset one. Trainers probably stay in ERG. |
| Low resistance | `0x04` | bit 2 (resistance) | sets the target resistance level, u8 in steps of 0.1 (§4.16.2.5) | The value is unitless. Pick it from the Supported Resistance Level Range (`0x2AD6`). |
| Flat-road simulation | `0x11` | bit 13 (indoor bike simulation) | wind, grade, Crr, Cw (§4.16.2.18) | It's a new command. Resistance then depends on speed, as on a flat road. |

**Recommendation:** use the same "free" target as D2, `Target::Free`. Resume sends the step's
power target again. If the user prefers, pause can also hold a fixed low power, for example
`Target::Power(0)`, which the trainer clamps to its minimum. That is a one-line change in
`runner.rs` (`PAUSE_TARGET`).

### D2: How to leave ERG for FreeRide blocks, stop and finish. **Status: decided** (the user, 2026-10-18)

There's no "clear target" here either. The options are the same as in D1.

- **FreeRide, stop and finish** set `Target::Free`, which puts the trainer on a flat road:
  Set Indoor Bike Simulation Parameters (`0x11`) with wind 0, grade 0, Crr 0.004 and Cw
  0.51 kg/m, which is `[0x11, 0x00,0x00, 0x00,0x00, 0x28, 0x33]`. Resistance then follows
  speed and the rider uses gears. Velo keeps control, so the next target needs no new Request
  Control.
- **Reset (`0x01`) is sent only when Velo leaves a trainer** ([T4.1](#t41-exit-hook)), where
  giving up control is the point: on app exit and when switching to another trainer, both
  through `Trainer::shutdown` with `disconnect = true`. It is skipped when Velo has no control,
  so it never takes control from another app (the user, 2026-10-24). It is never part of
  `Target::Free`.
- Fallbacks when Feature bit 13 (indoor bike simulation) isn't set:
  1. the minimum resistance level when bit 2 is set;
  2. otherwise a power target at the minimum of the Supported Power Range (0 W when it is
     unknown), which the trainer clamps.
  Unknown features count as bit 13 set, since practically every FTMS smart trainer has it.

All of this lives in one pure function, `release_command(&PowerLimits) -> ControlPointCommand`
(T1.2), so the policy can change later without touching anything else. Check it on a trainer
in [T5.3](#t53-hardware-session).

`sample.xml` has `<FreeRide FlatRoad="0">`. In Zwift, `FlatRoad` picks between a flat road and
following the course. Velo has no course, so it can ignore the attribute.

### D3: Trainer-side pause/stop pauses and resumes the workout. **Status: decided** (the user, in `input.txt`)

- These pause the workout:
  - Fitness Machine Status `0x02` "Stopped or Paused by the User", with either parameter
    (`0x01` stop, `0x02` pause).
  - `0x03` "Stopped by Safety Key".
- `0x04` "Started or Resumed by the User" resumes it.
- Implemented in [T1.4](#t14-trainer-pause-and-resume).
- No feedback loop is possible. §4.17.1 says the trainer notifies a client-made change only to
  the *other* clients, so Velo's own control point writes don't come back as a status.
- Default for an unclear case: there is one paused state. A resume from the trainer also ends
  a pause started in the app. Ask the user if that's not wanted.

### D4: Spawn API. **Status: decided, applied by T0.2**

Use `tokio::spawn` everywhere except the app layer. The reason is in [T0.2](#t02-spawn-rule).
Asking for T0.2 counts as approving it.

---

## Ground rules

These are the target architecture. Every task moves the code toward them, and no task may move
it away.

### Layers and allowed imports

```
lib.rs, app/, commands/    Tauri: State, emit, AppError, Slot, channels      (only layer that uses tauri)
        │
ride/                      Trainer, TargetWriter, RideController, RideDataProvider, RideData
        │
bluetooth/                 platform: DeviceContext (adapter), FmsProvider (discovery)
        │
crates/velo-workout        Target, TargetSink, parser, plan, runner          (no tauri, no btleplug)
crates/velo-ftms           FTMS protocol: link, control point, parsers, supervisor, units,
        │                  connectivity errors, byte utils
btleplug
```

Since T3.3 the bottom two are crates, independent of each other. Before T3.3 they were
`workout/` (above `ride/`, importing `Target` from it) and `bluetooth/fms/`.

- Imports only point **down**. Skipping a layer is fine, for example `ride` using
  `velo_ftms::units`. Nothing imports items defined in `lib.rs`.
- Only `lib.rs`, `app/` and `commands/` use `tauri`, `AppError`, `Slot` and the channel
  structs.
- Lower layers return their own `{Thing}Error` enums.
- A background task in a lower layer reports errors through a callback that the app layer
  passes in (`ErrorSink`, see T1.2). It never imports `AppError`.

These are the violations at `315c628`. T3.2 fixes them unless an earlier task removes them
first:

| File | Imports | Should be |
|---|---|---|
| `bluetooth/commands.rs:5-11` | crate root (`DeviceInfoChannel`, `RideDataChannel`), `ride::trainer`, `workout::commands` | a command in `commands/`, using `app/` |
| `workout/commands.rs:8-14` | crate root (`AppErrorChannel`, `WorkoutFinishedChannel`) | `commands/workout.rs` |
| `bluetooth/device_context.rs:11,19-21` | `tauri::AppHandle` (unused), `AppError`, `Slot`, `ride::ride_data` (unused) | `get_or_create_context` moves to `app/session.rs` |
| `bluetooth/fms/fms_provider.rs:3-4,72` | `AppError`, `Slot`, `tauri::async_runtime` | `get_or_create_provider` moves to `app/session.rs`; `tokio::spawn` (T0.2) |
| `ride/trainer.rs:52` | `tauri::async_runtime` | `tokio::spawn` (T0.2) |
| `workout/workout_controller.rs:2-6` | `crate::error::AppError` | gone with the runner (T1.3) |
| `workout/workout_parser.rs:4` | `tauri::utils::config::parse` (unused) | delete (T3.1) |
| `bluetooth/fms/fitness_machine_service.rs:18` | `device_context::DeviceContext`, used only by `find_fitness_machine_service`, which only `init_fms` uses | delete with `init_fms` (T3.1) |

These cycles exist today: bluetooth → ride → bluetooth, and bluetooth → workout → ride →
bluetooth. Both come from `bluetooth/commands.rs`.

### Async and locking rules

1. **Don't hold a lock across a BLE await.** The exception is a lock that exists to serialize
   that operation: `connecting`, and the control point procedure lock in
   `ControlPointClient`. Never hold `WorkoutState`'s lock or a `Slot` write lock across anything
   that can wait for BLE.
2. **Every BLE call that can hang has a timeout:**
   - connect: 10 s;
   - `discover_services`: 10 s;
   - read and subscribe: 5 s;
   - `Manager::new`: 5 s;
   - control point procedure: 5 s per procedure, which exists already.

   Dropping btleplug's `connect` future doesn't cancel the OS connect on every platform. After
   a connect timeout, call `disconnect()` as a best effort.
3. **Every spawned task has an owner** that can cancel it with a `CancellationToken`. When the
   order matters, as in shutdown, the owner also awaits the task's `JoinHandle`, with a time
   limit.
4. **Commands do short state access only.** Long-running work happens in tasks. Commands talk
   to those tasks with sends that never block: `try_send`, `watch::Sender::send_*`.
5. **Use one lock per struct where you can.** If code must hold two, write the order next to
   the fields and follow it everywhere.
6. **Spawn with `tokio::spawn`** below the app layer (D4, T0.2).

### Target module layout (after T3.2)

```
src-tauri/src/
  lib.rs                 composition root: plugins, manage(), spawn_emitters, handler list, exit hook
  app/
    channels.rs          RideDataChannel, DeviceInfoChannel, AppErrorChannel, WorkoutFinishedChannel
    emitters.rs          the emitter tasks now inline in lib.rs setup
    session.rs           get_or_create_context/_provider, set_up_trainer, replace_trainer,
                         stop_running_workout, shutdown (exit hook)
    error.rs state.rs events.rs   (moved from src/ with git mv)
  commands/
    device.rs            get_fms_devices, start/stop_fms_device_listener, connect_to_device,
                         get_connected_fms_device
    trainer.rs           create_fms_for_connected_device, start_emit_ibd, stop_emit_ibd, set_target_power
    workout.rs           parse/start/stop/pause/resume_workout, WorkoutAppState, WorkoutError
  bluetooth/             device_context.rs, device_list.rs, dto.rs, connectivity.rs, byte_utility.rs, utils.rs
  bluetooth/fms/         advertisement, control_point(_client), feature, fitness_machine_service,
                         gatt.rs (T2.1), fms_provider, indoor_bike_data, link_supervisor,
                         machine_status, units, uuids, testing.rs (cfg(test))
  ride/                  trainer.rs, target.rs (T1.1/T1.2), ride_controller.rs, ride_data(_provider).rs
  workout/               workout_parser.rs, plan.rs (T1.1), runner.rs (T1.3)
```

The plan keeps file names unless a move fixes a dependency direction. Renaming `fms/` to
`ftms/` or `connectivity.rs` to `error.rs` isn't worth the diff.

---

## Phase 0 — Groundwork

### T0.1 Docs groundwork

Goal: make this file the entry point and retire the stale review.

**Files:** `docs/ARCHITECTURE_REVIEW.md`, `docs/ARCHITECTURE.md:5` and `:126`,
`CLAUDE.md:86-87`, `KNOWN_ISSUES.md`, `input.txt`.

**Steps:**
1. Delete `docs/ARCHITECTURE_REVIEW.md`; git history keeps it. Point its two references in
   `docs/ARCHITECTURE.md` to `BACKEND_PLAN.md`. The second one links the "Module separation"
   section; link [Ground rules](#ground-rules) instead.
2. In `CLAUDE.md` "Where to find more", replace the `ARCHITECTURE_REVIEW.md` bullet with
   `BACKEND_PLAN.md`: "backend work plan with status, decisions, ground rules and tasks. Read
   it before restructuring the backend, and follow its session steps when working on a task."
3. `KNOWN_ISSUES.md` has uncommitted additions from the review: the Workout and Async /
   lifecycle sections. Commit them with this file.
4. `input.txt` holds the user's answers, which are now copied into D1–D3. Ask the user
   whether to delete it, and don't commit it.

**Tests:** none, since this is docs only. Check the links with
`grep -rn ARCHITECTURE_REVIEW --include=*.md .`, which should print nothing.

### T0.2 Spawn rule

Goal: tasks below the app layer use `tokio::spawn`. `tauri::async_runtime::spawn` puts a task
on Tauri's global runtime, not on the runtime of the caller. So a
`#[tokio::test(start_paused = true)]` test can't control that task's time, and the call pulls
`tauri` into domain code. Commands and the tasks they start already run inside Tauri's tokio
runtime, so `tokio::spawn` works there.

**Files:** `ride/trainer.rs:52`, `bluetooth/fms/fms_provider.rs:72`,
`.claude/rules/rust.md` (the first bullet of "Async, state & concurrency"),
`docs/ARCHITECTURE.md` ("Async runtime and tasks").

**Steps:**
1. Replace both calls with `tokio::spawn`.
2. Rewrite the rule as: "Async runtime is tokio. Spawn with `tokio::spawn` in commands,
   services and tasks. Use `tauri::async_runtime::spawn` only where no runtime context
   exists: `setup` and sync callbacks in `lib.rs`. Only `tokio::spawn` runs on a test's
   runtime, so paused-time tests can drive the task." Keep the rest of the bullet, the part
   about `tokio::sync` locks.

**Tests:** the existing ones still pass.

---

## Phase 1 — Workout

This phase fixes what riders feel: wrong step lengths, targets that are lost after a failed
write or a reconnect, ERG that is never released, and a stop button that can hang.

### T1.1 WorkoutPlan

Goal: a pure, fully tested description of what the trainer should do when. It has one clock
and absolute offsets, so the step off-by-one can't happen.

**Files:** new `workout/plan.rs`, new `ride/target.rs` (only the `Target` enum for now),
`workout/mod.rs`, `ride/mod.rs`. For reference: `workout/block_instructions.rs`, which has the
power and ramp rules to keep, and `workout/workout_parser.rs` (`Block`).

**API sketch** (adapt it, but keep the semantics):

```rust
// ride/target.rs
/**
 * What the trainer should do: hold a power (ERG), or let the rider ride freely (see D2 in
 * BACKEND_PLAN.md for how "free" is applied).
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /** W */
    Power(u16),
    Free,
}

// workout/plan.rs
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub start: Duration, // from the start of the workout
    pub end: Duration,
    pub target: Target,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkoutPlan {
    segments: Vec<Segment>, // contiguous, no empty segments
}

impl WorkoutPlan {
    pub fn new(blocks: &[Block], ftp: u16) -> WorkoutPlan;
    pub fn segments(&self) -> &[Segment];
    /** End of the last segment, zero for an empty plan. */
    pub fn total(&self) -> Duration;
    /** The segment with start <= elapsed < end, and its index. None at or after the end. */
    pub fn segment_at(&self, elapsed: Duration) -> Option<(usize, &Segment)>; // partition_point
}
```

**Rules:**
- Offsets are absolute. Each block starts where the previous one ends.
- A ramp has `n = 1 + |high_w − low_w| / POWER_STEP_WIDTH` steps, with step width 5 W as
  today. Step `k` of a block of length `d` covers `[d·k/n, d·(k+1)/n)`. Compute in `u128`
  milliseconds, or use checked math, so the steps add up to exactly `d`. The power starts at
  low and moves 5 W per step toward high, in both directions (see `block_instructions.rs:33-55`).
- An interval block gives on/off pairs, `repeat` times. `repeat = 0` gives no segments.
- FreeRide gives `Target::Free`.
- Watts are `floor(ftp × fraction)`, like `multiply_to_u16` today. An `f64 as u16` cast
  saturates and maps NaN to 0. Keep that, and add a comment about it.
- Skip zero-length segments. Sums saturate (`Duration::saturating_add`), and nothing may panic
  on durations from a file.
- Two back-to-back segments with the same target stay separate. The writer coalesces them.

Don't delete `block_instructions.rs` yet. The old controller still uses it until T1.3. Port
its three tests into `plan.rs`.

**Exception to the warnings rule:** `plan.rs` and `Target` are unused until T1.3, so
`cargo check --release` gains a few dead-code warnings. List them in the session log.

**Tests** (the expected values are the corrected behaviour; today's wrong numbers are in
[Appendix B](#appendix-b--reference-facts)):
1. **IntervalsT**: `Interval { repeat: 3, on 30 s @ 1.0, off 120 s @ 0.5 }` at FTP 250 gives,
   in seconds: `[0,30) 250`, `[30,150) 125`, `[150,180) 250`, `[180,300) 125`,
   `[300,330) 250`, `[330,450) 125`.
2. **Tabata**: `Interval { repeat: 8, on 20 s, off 10 s }` gives 16 segments. Effort `k`
   starts at `30·k` s, so effort 8 starts at 210 s. The final recovery is `[230,240)`.
3. **Rising ramp**: 300 s from 0.25 to 0.75 at FTP 180 gives 19 steps, from 45 W to 135 W in
   5 W steps. Step `k` starts at `300_000·k/19` ms, and the last step ends at exactly 300 s.
4. **Falling ramp**: the mirror image, from 135 W down to 45 W.
5. **Sample workout**: build the plan from `assets/workouts/sample.xml`, parsed with
   `WorkoutParser`.
   - The first segment starts at 0, and each one starts where the previous one ends.
   - The total is 3150 s.
   - The FreeRide block is one `Free` segment `[1350 s, 1950 s)`.
6. **`segment_at`**:
   - 0 gives index 0, and 29.999 s still gives index 0.
   - 30 s gives index 1.
   - `total()` gives `None`.
   - An empty plan gives `None` and a total of 0.
7. **Edge cases**:
   - `repeat = 0` and zero-length blocks give no segments.
   - A ramp with low = high gives 1 step.
   - Durations of `u64::MAX` ms and NaN, negative or huge fractions don't panic.

**Fixes:** nothing yet. T1.3 removes the off-by-one entry once the runner uses the plan.

### T1.2 TargetWriter

Goal: the workout sets a *desired* target and never waits for BLE. One task per trainer makes
the trainer match it. That task retries failures, applies the target again after a reconnect
or a loss of control, and drops intermediate values, writing only the latest.

**Depends on:** T0.2, T1.1, and **D2** (how `Target::Free` is applied).

**Files:**
- `ride/target.rs`: the writer, next to `Target`.
- `ride/ride_controller.rs`: `TrainerControl` impl, `release_command`.
- `ride/trainer.rs`: owns the writer.
- `bluetooth/fms/control_point_client.rs`: revocation watch.
- `bluetooth/fms/fitness_machine_service.rs`: expose the link and revocation watches.
- `bluetooth/fms/feature.rs`: feature bits 2 and 13.
- `bluetooth/fms/control_point.rs` and `bluetooth/fms/testing.rs`: op `0x11` (D2).
- `workout/workout_controller.rs`: the temporary adapter below.
- `workout/commands.rs` (`start_workout`), `lib.rs` (`set_target_power`, `init_fms`),
  `bluetooth/commands.rs` (`create_fms_for_connected_device`): call sites of `Trainer::setup`.

**Design:**

```rust
/** Where a workout puts its target. Never blocks: the writer task does the BLE work. */
pub trait TargetSink: Send + Sync + fmt::Debug {
    fn set(&self, target: Target);
}

/** Applies one target to the trainer: `RideController` in the app, a fake in tests. */
#[async_trait]
pub trait TrainerControl: Send + Sync {
    async fn apply(&self, target: Target) -> Result<(), RideControllerError>;
}

/** Receives the first error of each failure streak. The app layer turns it into APP_ERROR. */
pub type ErrorSink = Arc<dyn Fn(RideControllerError) + Send + Sync>;

#[derive(Debug)]
pub struct TargetWriter {
    desired: watch::Sender<Option<Target>>, // None until the first set: nothing is written
}

impl TargetSink for TargetWriter {
    fn set(&self, target: Target) {
        self.desired.send_if_modified(|current| {
            let changed = *current != Some(target);
            *current = Some(target);
            changed
        });
    }
}

impl TargetWriter {
    /** Starts the writer task, which runs until `token` is cancelled. */
    pub fn start(
        control: Arc<dyn TrainerControl>,
        link: watch::Receiver<u64>,        // bumps on every connect
        revocations: watch::Receiver<u64>, // bumps when a status revokes control
        errors: ErrorSink,
        token: CancellationToken,
    ) -> (TargetWriter, JoinHandle<()>);
}
```

The writer task loop, as a sketch:

```rust
let mut applied: Option<Target> = None;
let mut retry_at: Option<Instant> = None;
let mut delay = RETRY_DELAY_MIN;
let mut failing = false;
loop {
    let wanted = *desired.borrow_and_update();
    if let Some(target) = wanted.filter(|t| applied != Some(*t)) {
        let result = tokio::select! {
            _ = token.cancelled() => break,
            result = timeout(WRITE_TIMEOUT, control.apply(target)) => result,
        };
        match result {
            Ok(Ok(())) => { applied = Some(target); retry_at = None; delay = RETRY_DELAY_MIN; /* log "applied again" if failing */ failing = false; }
            Ok(Err(e)) => { if !failing { errors(e) } failing = true; retry_at = Some(Instant::now() + delay); delay = next(delay); }
            Err(_) => { /* same as Ok(Err) with RideControllerError::Timeout */ }
        }
    }
    tokio::select! {
        _ = token.cancelled() => break,
        changed = desired.changed() => if changed.is_err() { break },
        changed = link.changed() => { if changed.is_err() { break } applied = None; retry_at = None; }
        changed = revocations.changed() => {
            if changed.is_err() { break }
            // Free may have been applied with Reset, which revokes control itself. Re-applying it
            // would loop on a trainer that echoes the status.
            if matches!(applied, Some(Target::Power(_))) { applied = None; }
        }
        _ = sleep_until(retry_at.unwrap_or_else(far_future)), if retry_at.is_some() => {}
    }
}
```

- `desired` changes during a write are seen on the next iteration. Only the latest value is
  written.
- **Constants:**
  - `WRITE_TIMEOUT = 20 s`. That is 4 × `RESPONSE_TIMEOUT`: request control, the command, and
    one retry of each. It is a backstop, since the connect inside it is unbounded until T2.2.
  - Retry delay: 1 s, doubling up to 30 s.
- **`ControlPointClient`:** add `revocations: watch::Sender<u64>` and bump it in `on_status`
  when `status.revokes_control()`. Expose it as `pub fn revocations(&self) ->
  watch::Receiver<u64>`.
- **`FitnessMachineService`:** add `pub fn link_changes() -> watch::Receiver<u64>`, which is
  `self.link.subscribe()`, and `pub fn control_revocations()`.
- **`RideController`** implements `TrainerControl`:
  - `Power(w)` calls `set_target_power(w)`.
  - `Free` sends `release_command(&self.power_limits)`.
  - `release_command` is a pure function implementing D2. It never returns Reset, and it
    treats unknown features as simulation supported.
  - Add `RideControllerError::Timeout`. `AppError` needs no change, since the kind stays
    `rideController`.
  - For D2's `0x11`:
    - Add `ControlPointCommand::SetIndoorBikeSimulation { wind_speed: i16, grade: i16, crr: u8, cw: u8 }`
      to the payload code. Its units are 0.001 m/s, 0.01 %, 0.0001 and 0.01 kg/m (§4.16.2.18).
    - Teach `SimulatedTrainer` the op and its 6-byte size.
    - Add `supports_simulation()` and `supports_resistance_target()` to
      `FitnessMachineFeatures` (bits 13 and 2).
- **`Trainer`** gets `pub targets: Arc<TargetWriter>`. `Trainer::setup(fms, ride_data_sender,
  errors: ErrorSink)` starts the writer with a child of one trainer token. The link supervisor
  uses a child of the same token, and `shutdown` cancels it. T2.3 adds awaiting the tasks.
- **App side:** where `Trainer::setup` is called, build the `ErrorSink` from
  `AppErrorChannel`: `try_send(AppError::from(e))`, and log if that fails. Today those are
  `create_fms_for_connected_device` and `init_fms`.
- **`set_target_power` command** (`lib.rs:62`) becomes
  `trainer.targets.set(Target::Power(power))`. It returns at once, and errors arrive as
  `APP_ERROR`. That leaves one writer of targets.
- **Temporary adapter until T1.3:** implement the old `PowerTarget` for `TargetWriter`, so that
  `set_target_power` calls `self.set(Target::Power(p))` and returns `Ok(())`. Pass
  `trainer.targets` to `WorkoutController::new` in `start_workout`. The old ticker then stops
  waiting for BLE and gets retries now. T1.3 deletes the adapter.

**Tests** use paused time and a `FakeControl` that keeps a call log of `(Instant, Target)`,
returns scripted results, and has an optional gate that holds a call until it is released.
1. Nothing is written before the first `set`.
2. **Coalescing**: hold the first call on the gate, then set 100, 150 and 200 W. After the gate
   opens, the calls are `[100, 200]`.
3. Setting the same target twice gives one call.
4. **Retry with backoff**: three failures, then success. The attempts are at 0, 1, 3 and 7 s,
   one error is reported, and nothing is written after the success.
5. **Link change**: after a success, bumping `link` writes the same target again.
6. **Revocation**: bumping `revocations` writes a `Power` target again. After `Free` was
   applied, it writes nothing.
7. **Hung call**: it times out after `WRITE_TIMEOUT`, counts as a failure, and is retried.
8. **Cancel during a hung call**: the task ends promptly. Join it inside `timeout`.
9. `release_command` picks the D2 option for each combination of feature bits, including
   unknown features and an unknown power range, and never returns Reset.
10. `0x11`: the payload bytes, and `SimulatedTrainer` accepting the command.

**Fixes:**
- Delete "A target is sent once per step and never again".
- Rewrite "The tick loop waits for the BLE write" to cover only what's left: the `Burst`
  catch-up and the pause channel, both until T1.3.

**Docs:** `docs/ARCHITECTURE.md` "Long-lived and per-feature tasks", "Control point",
"Workout".

### T1.3 Workout runner

Goal: replace `WorkoutController` with a runner task that owns an explicit state machine,
reads the clock from `WorkoutPlan`, and talks to commands through channels. Commands never hold
the workout lock while they wait.

**Depends on:** T1.2 and **D1** (`PAUSE_TARGET`). If D1 is still open, ask.

**Files:**
- New `workout/runner.rs`.
- Delete `workout/workout_controller.rs` and `workout/block_instructions.rs`.
- `workout/commands.rs`, `workout/mod.rs`.
- `ride/target.rs`: delete the `PowerTarget` adapter.
- `docs/ARCHITECTURE.md` "Workout", `CLAUDE.md` (architecture block and test list).

**Design:**

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase { Running, Paused, Finished, Stopped }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command { Pause, Resume, Stop }

#[derive(Debug, Clone, PartialEq)]
pub struct WorkoutStatus {
    pub phase: Phase,
    pub elapsed: Duration,
    pub total: Duration,
    pub segment: Option<usize>,
    pub target: Option<Target>,
}

/** A started workout. There is no idle state: creating a handle starts the runner. */
pub struct WorkoutHandle {
    commands: mpsc::Sender<Command>,         // capacity COMMAND_BUFFER (8)
    status: watch::Receiver<WorkoutStatus>,
    sink: Arc<dyn TargetSink>,
    task: Option<JoinHandle<()>>,            // aborted on Drop
}

impl WorkoutHandle {
    pub fn start(plan: WorkoutPlan, sink: Arc<dyn TargetSink>) -> WorkoutHandle;
    pub fn status(&self) -> watch::Receiver<WorkoutStatus>;
    /** Running or Paused. */
    pub fn is_active(&self) -> bool;
    /** For commands: clone it under the state lock, send after releasing the lock. */
    pub fn commands(&self) -> mpsc::Sender<Command>;
    /**
     * Sends Stop and waits up to STOP_TIMEOUT (1 s) for the runner, then aborts it. Sets the
     * free target either way, so an aborted runner can't leave ERG on.
     */
    pub async fn stop(mut self);
}

/** Workout time: frozen while paused. Uses tokio's Instant, so paused-time tests drive it. */
struct Clock { banked: Duration, resumed_at: Option<Instant> } // None while paused
// elapsed() = banked + resumed_at.elapsed();  pause(): banked = elapsed(), resumed_at = None
// resume(): resumed_at = Some(now);  deadline(at) = resumed_at + (at - banked)

async fn run(plan: WorkoutPlan, sink: Arc<dyn TargetSink>,
             mut commands: mpsc::Receiver<Command>, status: watch::Sender<WorkoutStatus>) {
    let mut clock = Clock::started();
    let end = loop {
        let Some((index, segment)) = plan.segment_at(clock.elapsed()) else { break Phase::Finished };
        let target = if clock.is_paused() { PAUSE_TARGET } else { segment.target };
        sink.set(target); // idempotent: the writer only writes changes
        status.send_replace(/* phase, elapsed, total, Some(index), Some(target) */);

        // Evaluated even when paused (select! still builds disabled branches), then not polled.
        let wake = clock.deadline(segment.end)
            .map_or(Instant::now() + PROGRESS_INTERVAL, |d| d.min(Instant::now() + PROGRESS_INTERVAL));
        tokio::select! {
            _ = sleep_until(wake), if !clock.is_paused() => {}
            command = commands.recv() => match command {
                Some(Command::Pause) => clock.pause(),   // no-op if paused
                Some(Command::Resume) => clock.resume(), // no-op if running
                Some(Command::Stop) | None => break Phase::Stopped,
            },
        }
    };
    sink.set(Target::Free);
    status.send_replace(/* phase: end, elapsed, total, segment: None, target: Some(Free) */);
}
```

`PROGRESS_INTERVAL` is 1 s. It only refreshes `elapsed` in the status, and targets change
exactly at segment boundaries.

**Commands** (`workout/commands.rs`):
- **State:** `WorkoutAppStateInner { blocks: Vec<Block>, running: Option<WorkoutHandle> }`.
  An "active" check drops a handle that isn't active anymore.
- **Testable logic:** put the logic in plain `async fn`s over `&WorkoutAppState`, the way
  `stop_running_workout` is today. The `#[tauri::command]` wrappers only pull `State` and call
  them, so tests don't need Tauri.
- **`parse_workout`:** parse the file *before* taking the lock. Then lock, return
  `AlreadyRunning` if a workout is active, and store the blocks.
- **`start_workout`:**
  1. Validate the FTP, lock, and check the state as today.
  2. Build the plan with `WorkoutPlan::new(&blocks, ftp)`, then call
     `WorkoutHandle::start(plan, trainer.targets.clone())`.
  3. Spawn the **per-workout task** (app layer). It watches `status`. When the phase becomes
     `Finished` it calls `workout_finished.try_send(())`, and it ends on a terminal phase or a
     closed watch.
  4. Store the handle.

  Because the status is terminal before the event is sent, `is_active()` is already false when
  the frontend hears about it. That fixes the race.
- **`pause_workout` / `resume_workout`:** clone `commands` under the lock, drop the lock, then
  `try_send`.
  - `Closed` → `WorkoutError::NotRunning`.
  - `Full` → log it and return `Ok`. The runner will still process the earlier commands.
- **`stop_workout` / `stop_running_workout`:** take the handle out under the lock, drop the
  lock, then `handle.stop().await`.

**Tests** use paused time and a `RecordingSink` (a `std::sync::Mutex<Vec<(Duration, Target)>>`
with offsets from the start; never held across an await). Each test sets up a runner directly
unless it says otherwise.
1. **IntervalsT**: the targets come at exactly 0, 30, 150, 180, 300 and 330 s, `Free` comes at
   450 s, and the phase is `Finished` at 450 s.
2. **Tabata**: effort 8 at 210 s, the final recovery at 230 s, `Free` at 240 s.
3. **Pause**: in a 30 s segment, pause at 10 s and resume at 70 s.
   - `PAUSE_TARGET` is set at 10 s.
   - The segment target is set again at 70 s.
   - The next segment starts at 90 s.
4. **Elapsed time**: `elapsed` in the status grows by `PROGRESS_INTERVAL` while running and
   stays frozen while paused.
5. **Many presses**: 100 pause/resume `try_send`s in a row never block. Run the sequence inside
   `timeout`. The runner ends in the last commanded phase.
6. **Stop**: `Free` is set, the phase is `Stopped`, and the per-workout task sends no finished
   message. `stop()` returns within `STOP_TIMEOUT`.
7. **Finished message**: when it arrives, `is_active()` is false, with no sleep. This replaces
   the 1 ms sleep in `reports_when_all_blocks_are_done`.
8. **Empty plan**: `Finished` right away, with `Free` set.
9. **Dropped handle**: dropping it ends the runner task.
10. **Command logic** (the plain async fns over `WorkoutAppState`):
    - start while active → `AlreadyRunning`;
    - pause or stop with nothing running → `NotRunning`;
    - stop takes the handle out and leaves no active workout.

**Fixes:** delete these "Workout" entries:
- the off-by-one;
- the rest of "The tick loop waits for the BLE write";
- "`pause_workout`/`resume_workout` hold `WorkoutAppState`";
- the `WORKOUT_FINISHED` race;
- "FreeRide, stop and finish leave the trainer in ERG", now applied per D2. Pause is covered
  by D1.

### T1.4 Trainer pause and resume

Goal: D3. A pause or stop on the trainer pauses the workout, and a resume on the trainer
resumes it.

**Depends on:** T1.3.

**Files:**
- `bluetooth/fms/machine_status.rs`: read the `0x02` parameter.
- `bluetooth/fms/control_point_client.rs`: publish statuses.
- `bluetooth/fms/fitness_machine_service.rs`: `pub fn statuses()`.
- `ride/trainer.rs`: domain events.
- `workout/commands.rs`: the per-workout task from T1.3.
- `docs/ARCHITECTURE.md` "Workout".

**Steps:**
1. Change the status variant to `StoppedOrPausedByUser(Option<StopOrPause>)`. It is `None`
   when the parameter is missing or reserved.
2. In `ControlPointClient`, add `statuses: broadcast::Sender<FitnessMachineStatus>` with
   capacity 16, and send every parsed status from `on_status`.
3. In `ride`, add `pub enum TrainerEvent { PausedByUser, ResumedByUser }` and
   `Trainer::events() -> broadcast::Receiver<TrainerEvent>`. The mapping is:
   - `0x02` (any parameter) and `0x03` → `PausedByUser`;
   - `0x04` → `ResumedByUser`;
   - everything else is ignored.

   Map it with a small task owned by the trainer token, or map on receive. Pick the simpler
   one.
4. The per-workout task also selects on `trainer.events()`:
   - `PausedByUser` → `try_send(Command::Pause)`;
   - `ResumedByUser` → `try_send(Command::Resume)`;
   - `Lagged` → continue;
   - `Closed` → stop listening, but keep watching the status.

**Tests:**
1. Parsing: `[0x02, 0x01]`, `[0x02, 0x02]`, `[0x02]`, `[0x02, 0x07]`.
2. `on_status` publishes to `statuses()` subscribers.
3. **Per-workout task** (paused time, `RecordingSink`):
   - `PausedByUser` → phase `Paused` and `PAUSE_TARGET`;
   - `ResumedByUser` → `Running`;
   - after the workout stops, the task ends.

**Hardware note for T5.3:** some trainers might send `0x02` when the rider stops pedalling. If
so, the workout pauses then too, which is probably wanted. Record what the trainer does.

---

## Phase 2 — FTMS link and locking

### T2.1 GattPeripheral seam

Goal: put `FitnessMachineService` behind a trait, so it can be tested without BLE. There is no
behaviour change in this task. It also adds characterization tests that pin today's behaviour
before T2.2 changes it.

**Depends on:** T0.2.

**Files:**
- New `bluetooth/fms/gatt.rs`.
- `bluetooth/fms/fitness_machine_service.rs`: make it generic.
- `bluetooth/fms/testing.rs`: `FakePeripheral`.
- Call sites that name the type stay as they are, through the default type parameter.

**Design:**

```rust
pub type NotificationStream = Pin<Box<dyn Stream<Item = ValueNotification> + Send>>;

/** The GATT calls the FTMS code needs: btleplug's Peripheral in the app, a fake in tests. */
#[async_trait]
pub trait GattPeripheral: Clone + Send + Sync + fmt::Debug + 'static {
    type Id: Clone + PartialEq + fmt::Debug + Send + Sync; // PeripheralId can't be built in tests
    fn id(&self) -> Self::Id;
    async fn is_connected(&self) -> btleplug::Result<bool>;
    async fn connect(&self) -> btleplug::Result<()>;
    async fn disconnect(&self) -> btleplug::Result<()>;
    async fn subscribe(&self, characteristic: &Characteristic) -> btleplug::Result<()>;
    async fn read(&self, characteristic: &Characteristic) -> btleplug::Result<Vec<u8>>;
    async fn write(&self, characteristic: &Characteristic, data: &[u8], write_type: WriteType) -> btleplug::Result<()>;
    async fn notifications(&self) -> btleplug::Result<NotificationStream>;
}
impl GattPeripheral for btleplug::platform::Peripheral { type Id = PeripheralId; /* forward */ }
```

`FitnessMachineService<P: GattPeripheral = Peripheral>` and `BleControlPoint<P>` become
generic. `get_connected_device()` returns `Option<P>`. Tests can build the btleplug `Service`
and `Characteristic` structs directly, since their fields are public.

**`FakePeripheral`** (in `testing.rs`, sharing state through an `Arc`):
- **Connection:** a connected flag, and a scripted `connect`: `Ok`, `Err`, or "hang until
  released" (`Notify`).
- **Call log:** `Vec<(Instant, Call)>` with `Call::{Connect, Disconnect, Subscribe(Uuid),
  Read(Uuid), Write(Uuid, Vec<u8>), Notifications}`.
- **Reads:** a value per UUID, for Feature and Power Range.
- **Notifications:**
  - each `notifications()` call registers a new channel;
  - `notify(uuid, bytes)` sends to all live ones;
  - `drop_link()` clears the flag and closes them all;
  - `end_streams()` closes them but keeps the link up;
  - `restore_link_silently()` sets the flag without a `connect()` call, like an OS reconnect.
- **Optional control point responder:** answers each write to `0x2AD9` with
  `[0x80, op, 0x01]` through `notify`.

**Characterization tests** with `FitnessMachineService<FakePeripheral>` and paused time:
1. `request_control` writes `[0x00]` and succeeds through the responder.
2. Indoor Bike Data reaches the sender. After `drop_link()` and a `connect()`, it subscribes
   again (two `Subscribe(0x2AD2)` calls) and the data flows again.
3. A split record (More Data = 1) followed by a link loss is not merged with data from the next
   link (§4.18).
4. **Known bug A4**: after `end_streams()` with the link still up, the next command times out.
   Mark it `#[ignore = "KNOWN_ISSUES: control point listener ends while the link stays up"]`.
   T2.2 removes the `ignore` and flips the assertion.

**Fixes:** none. This task adds test infrastructure only.

### T2.2 Lock-free FitnessMachineService

Goal: no lock around immutable handles, one small lock for the per-link state, and timeouts on
every BLE call. This fixes the lock-order inversion, the peripheral lock held across `connect`,
and the control point listener that never restarts.

**Depends on:** T2.1.

**Files:** `bluetooth/fms/fitness_machine_service.rs`, `ride/ride_controller.rs`,
`ride/ride_data_provider.rs`, `ride/trainer.rs`, `bluetooth/commands.rs` (`replace_trainer`,
`is_connected`), `lib.rs` (`is_trainer_device`), `bluetooth/fms/link_supervisor.rs` (move
`CONNECT_TIMEOUT` to the FMS), `bluetooth/connectivity.rs` (new variants).

**Design:**

```rust
pub struct FitnessMachineService<P: GattPeripheral = Peripheral> {
    peripheral: P,                    // a cheap handle, every method takes &self: no lock
    characteristics: Characteristics, // found once in new(): control point, IBD, status,
                                      // features, power range (Option each)
    control_point: Arc<ControlPointClient<BleControlPoint<P>>>,
    // Lock order: `connecting`, then `link_state`. `link_state` is never held across an await.
    connecting: Arc<Mutex<()>>,       // serializes connect and disconnect, may be held across BLE awaits
    link_state: Arc<std::sync::Mutex<LinkState>>,
    link: Arc<watch::Sender<u64>>,    // epoch, bumped on every connect
}

struct LinkState {
    subscriptions: HashSet<Uuid>,
    control_point_listener: Option<(u64, CancellationToken)>, // (listener id, token)
}
```

- **`connect()`:**
  1. Lock `connecting`. If already connected, return `Ok`.
  2. Reset the link state.
  3. Run `timeout(CONNECT_TIMEOUT, peripheral.connect())`.
  4. On timeout, `disconnect()` as a best effort, then return `ConnectionError::Timeout`.
  5. On success, bump `link`.

  The supervisor's own `timeout` stays as a second bound.
- **`is_connected()`:** no lock. Bound it with a 2 s timeout, and treat an error or a timeout
  as `false`.
- **`peripheral_id()`:** sync. Update the callers in `replace_trainer` and
  `is_trainer_device`.
- **`subscribe()`:** look up the characteristic in `characteristics`, then
  `timeout(GATT_TIMEOUT, peripheral.subscribe(c))`, then insert into the set. A duplicate is
  harmless. Delete `unsubscribe`: it isn't used, and it was the other half of the
  inversion.
- **`read()`:** use `GATT_TIMEOUT` (5 s).
- **`find_fms_in_peripheral`:** put a 10 s timeout on `discover_services`.
- **Listener end (A4):** when the notification stream ends, the listener removes `0x2AD9` and
  `0x2ADA` from `subscriptions` and clears `control_point_listener`, but **only if the stored
  id is its own**. The next `ensure_control_point_ready` then starts a new listener.
- **`RideController`:** holds `FitnessMachineService` directly, without its `Mutex`.
- **`RideDataProvider`:**
  - Holds the FMS directly, and holds `Sender<RideData>` without `Arc<Mutex<_>>`.
  - `start_stream` may keep holding its token lock across `connect()`, because that is bounded
    now.
  - Write that limit in a comment: `stop_stream` can wait up to `CONNECT_TIMEOUT`.

**Tests** (FakePeripheral, paused time; wrap every concurrency test in `timeout`, see
[Testing plan](#testing-plan)):
1. While `connect` hangs, `is_connected()`, `peripheral_id()` and `subscribe` on other
   characteristics return.
2. `connect` times out after `CONNECT_TIMEOUT`, then calls `Disconnect`, and returns
   `Timeout`.
3. 20 concurrent `subscribe` calls, together with `connect`, `is_connected` and
   `send_command`, all finish.
4. The T2.1 test 4 without `ignore`: after `end_streams()` the next command starts a new
   listener and succeeds.
5. An old listener that ends after a newer one started doesn't clear the newer one.
6. The T2.1 characterization tests still pass.

**Fixes:** delete these "Async / lifecycle" entries:
- "Lock order inversion";
- "`peripheral` is locked across `p.connect().await`";
- "If the control point listener ends while the link stays up".

Also update the cancel-safety sentence in "A trainer that was shut down can reconnect": it is
mitigated by the disconnect after a timeout, but not yet verified on hardware.

**Docs:** `docs/ARCHITECTURE.md` "Synchronization".

### T2.3 Trainer lifetime

Goal: after `Trainer::shutdown`, nothing reconnects or streams through that trainer, even
through clones taken earlier. Shutdown waits for the trainer's tasks to end.

**Depends on:** T1.2 (the writer is a trainer task) and T2.2.

**Files:** `bluetooth/fms/fitness_machine_service.rs`, `ride/trainer.rs`,
`ride/ride_data_provider.rs`, `ride/target.rs`, `bluetooth/connectivity.rs`.

**Steps:**
1. **Closing the FMS.** Give the FMS a `closed: Arc<AtomicBool>` and a `close()` method that
   sets it and resets the link state.
   - When closed, `connect()` and `ensure_control_point_ready()` return
     `ConnectionError::Closed` (new variant).
   - Each `Trainer` has its own FMS instance, including on a same-peripheral replace, so the
     flag isn't shared by mistake.
2. **Task handles.** `get_indoor_bike_data` returns its `JoinHandle`, and `RideDataProvider`
   keeps it. `Trainer` keeps the supervisor's and the writer's handles. Use plain
   `JoinHandle`s; a `TaskTracker` would need tokio-util's `rt` feature.
3. **`shutdown(disconnect)` order:**
   1. Cancel the trainer token: supervisor, writer, IBD.
   2. Await each handle with a 2 s limit, and abort it if it doesn't end.
   3. `fms.close()`.
   4. Release, or disconnect as today.

**Tests** (FakePeripheral):
1. After `shutdown`, a clone's `connect()` and `send_command()` fail with `Closed`, and the
   fake logs no `Connect`.
2. In the call log, no `Connect` comes after the `Disconnect`. All task handles are finished
   when `shutdown` returns.
3. `shutdown(false)` (same peripheral) logs no `Disconnect`.
4. `shutdown` returns within its limit when a task hangs.

**Fixes:** delete "A trainer that was shut down can reconnect" if only the hardware check of
the cancel-safety sentence is left. In that case, move that sentence to the "Not verified on a
trainer" entry.

### T2.4 Notification dispatcher

Goal: one notification stream per link, routed by UUID, instead of two tasks that each filter
the same stream. Also detect a link that came back without Velo's `connect()`.

**Depends on:** T2.2.

**Files:** `bluetooth/fms/fitness_machine_service.rs`, `bluetooth/fms/link_supervisor.rs`
(the `Link` trait), `ride/ride_data_provider.rs`.

**Design:**
- **Per-link session.** On every successful connect, and on an adopted link (below), start
  one session task.
  1. It calls `peripheral.notifications()` once.
  2. It routes:
     - `0x2AD9` → `client.on_indication`;
     - `0x2ADA` → `client.on_status`;
     - `0x2AD2` → a bounded per-link IBD channel (32), with `try_send`, logging when it is
       full.
  3. It ends on stream end, reset, disconnect or close.
  4. Its token lives in `LinkState`.

  This replaces `start_control_point_listener` and the stream in `indoor_bike_data_stream`.
- **IBD task.** It reads the current session's channel and starts a fresh assembler for each
  session (§4.18).
- **A6, a link restored by the OS.** Add `async fn on_connected(&self)` to `Link`. The
  supervisor calls it when a check finds the link up. The FMS implementation is a no-op if a
  session exists. Otherwise it resets the link state, starts a session and bumps `link`, so
  the IBD task subscribes again and the writer applies the target again.

**Tests:**
1. `Notifications` is called once per connect.
2. Indications, status and IBD all reach the right consumer.
3. `restore_link_silently()` followed by a supervisor tick bumps the epoch. IBD subscribes
   again, and a writer `FakeControl` sees the target again.
4. The session ends on `drop_link()`.

**Fixes:** delete "`link` only counts connects made through `FitnessMachineService::connect`".

**Docs:** `docs/ARCHITECTURE.md` "Ride data", "Reconnecting", "Control point".

---

## Phase 3 — Module structure

### T3.1 Dead code

Goal: no hidden warnings. Today `#![cfg_attr(debug_assertions, allow(dead_code,
unused_imports))]` (`lib.rs:3`) hides 40 warnings in debug builds.

**Depends on:** Phases 1 and 2, which delete or rewrite much of the affected code.

**Steps:**
1. Remove the attribute. Then run `cargo check --all-targets` and `cargo check --release`, and
   fix every warning.
2. Delete what nothing uses. At `315c628` that was:
   - `ride/ride_session.rs`;
   - `TrainingSessionStatus` (`fitness_machine_service.rs:52`);
   - `TextEvent` (`workout_parser.rs:29`);
   - `init_fms` (`lib.rs:73`, also in `generate_handler!`), together with
     `find_fitness_machine_service` and `is_indoor_bike` if nothing else uses them;
   - the `lazy_static` dependency (`Cargo.toml`, plus `Cargo.lock` through `cargo`);
   - the unused imports `cargo` lists.
3. **`DeviceContext.manager`:** keep it. Dropping the btleplug `Manager` might end the
   platform session, and that isn't verified. Rename it `_manager` with that comment.
4. **Protocol enums that mirror the spec** (`StopOrPause`, `SpinDownControl`,
   `ControlPointError::NoControl`, …): keep the ones that have tests. Give the rest a targeted
   `#[allow(dead_code)]` with a one-line reason. Never use a crate-wide allow.
5. **Unused `RideController` methods** (incline, speed, cadence, resistance, start, stop,
   pause, resume): delete them unless a decided task uses them. D2 uses resistance as a
   fallback.

**Tests:** both checks show 0 warnings, and verify passes.

### T3.2 App layer

Goal: enforce the [layers](#layers-and-allowed-imports). Commands and orchestration move up,
and nothing below the app layer knows about Tauri.

**Depends on:** T3.1.

**Steps.** Use `git mv` when a whole file moves, so history follows it.
1. Create `app/channels.rs` from the channel structs in `lib.rs:93-113`.
2. Create `app/emitters.rs` (`spawn_emitters`) from the emitter tasks in `lib.rs` setup.
3. Create `app/session.rs` from these:
   - `get_or_create_context` (`device_context.rs:31`);
   - `get_or_create_provider` (`fms_provider.rs:18`);
   - `replace_trainer` (`bluetooth/commands.rs:177`);
   - `stop_running_workout`;
   - the "stop workout → `Trainer::setup` → replace" sequence from
     `create_fms_for_connected_device`, as `set_up_trainer`.
4. Move `error.rs`, `state.rs` and `events.rs` into `app/`.
5. Create `commands/device.rs`, `commands/trainer.rs` and `commands/workout.rs` from
   `bluetooth/commands.rs`, the commands in `lib.rs` and `workout/commands.rs`.
   `WorkoutAppState` and `WorkoutError` go to `commands/workout.rs`.
6. **Enforce it:** add a "layering" step to `devtools/verify_backend.sh` that fails when one of
   these finds anything:

   ```bash
   grep -rnE '\btauri\b|crate::(app|commands)\b' src-tauri/src/{bluetooth,ride,workout}
   ```

   Comments mentioning Tauri are allowed. Match `use tauri` and `tauri::` if the plain
   pattern is too broad.
7. **Docs:**
   - `CLAUDE.md`: the architecture block and the "Data flow" paragraph.
   - `docs/ARCHITECTURE.md`: "Modules", "Dependencies between modules" (redraw it) and
     "Layers". Here "Layers" stops being "(intended)".
   - `.claude/skills/add-tauri-command/`: where commands live now.

**Tests:** the IPC names in `generate_handler!` don't change. Move the tests with their code.
Verify passes, including the new layering step.

### T3.3 Workspace crates

*(optional, ask first)*

Goal: let the compiler enforce the layering and build protocol and workout tests without
Tauri.

- Move `bluetooth/fms` with `byte_utility` and `connectivity` into a `velo-ftms` crate.
- Move `workout` (parser, plan, runner) and `Target` into a `velo-workout` crate.
- `src-tauri` depends on both. The root `Cargo.toml` is already a workspace.

Only do this if the user wants it. It's a large diff for a structure that T3.2's grep check
already protects.

**Decided** (the user, 2026-10-24): do it.

---

## Phase 4 — Lifecycle and discovery

### T4.1 Exit hook

Goal: closing the app stops the workout, takes the trainer out of ERG, and disconnects.

**Depends on:** T1.3 and T2.3.

**Files:** `lib.rs` (the run loop), `app/session.rs` (or the files T3.2 hasn't moved yet),
`ride/trainer.rs`.

**Steps:**
1. Build with `tauri::Builder::default()…build(tauri::generate_context!())`, then
   `app.run(|handle, event| …)`.
2. On `RunEvent::Exit`, run
   `tauri::async_runtime::block_on(timeout(EXIT_TIMEOUT /* 3 s */, session::shutdown(handle)))`.
   That runs on the main thread, outside the runtime, so `block_on` is allowed there.
3. `session::shutdown`:
   1. Stop the running workout (`handle.stop()`, which sets `Free`).
   2. Take the trainer out of its slot and shut it down with `disconnect = true`.
   3. Stop discovery.
4. **`Trainer::shutdown`** with `disconnect = true`, after it cancels the writer: send Reset
   (`0x01`) once directly through the control point, limited to 2 s. Per D2 this is the only
   place Velo sends Reset. It takes the trainer out of ERG and gives up control, so another
   app can take over.

**Tests:**
1. With FakePeripheral, `Trainer::shutdown` writes Reset before `Disconnect`.
2. It still returns within its limit when the trainer doesn't answer.
3. Manual, in T5.3: close the window during a workout, and the trainer leaves ERG.

**Fixes:** delete "No exit hook".

### T4.2 Discovery and adapter

Goal: fix the races and unbounded waits in discovery and adapter setup.

**Depends on:** T2.2.

**Files:** `bluetooth/fms/fms_provider.rs`, `bluetooth/device_context.rs`, `lib.rs` (the
device-info emitter) or `app/emitters.rs`.

**Steps:**
1. **`FmsProvider::start_fms_discovery` race** (`fms_provider.rs:56`):
   - Hold one `Mutex<Option<CancellationToken>>` for the whole start. Starting is short:
     `events()` plus `start_scan`, bounded to 5 s.
   - `stop_fms_discovery` waits for a start in progress, then stops it.
2. **`DeviceContext::start_scan` / `stop_scan`** (`:163-209`) check and then act. Replace that
   with one `Mutex<bool>` held across the adapter call, bounded to 5 s.
3. **`get_devices`** (`:215`) starts a scan, sleeps 8 s and never stops the scan. Stop the
   scan afterwards if this call started it. Keep the 8 s window, since the PoC
   `get_fms_devices` relies on it.
4. **Device-info emitter** (`lib.rs:245-246`): it calls `get_connected_device()`, which means a
   D-Bus `is_connected` call for every advertisement. Compare `peripheral_id()` (sync since
   T2.2) and use a connected flag the FMS caches from its link state.
5. **`try_create_context`**: put a 5 s timeout on `Manager::new()` (A8).
6. **`try_connect_to_device_by_name`** (`:265`): put `CONNECT_TIMEOUT` on its `connect`.

**Tests:**
- btleplug's `Adapter` isn't behind a trait, so test what you can as pure logic. For example,
  pull a small scan-state struct out of the start/stop logic and test it with paused time.
- Write in the session log which steps were checked only by reading the code.

**Fixes:** delete the `FmsProvider::start_fms_discovery` entry and the
`Slot::get_or_try_init` / `Manager::new()` entry.

### T4.3 One connection record

*(optional, ask first)*

`Slot<ConnectedFmsDevice>` (set by `connect_to_device`) and `Slot<Trainer>` (set by
`create_fms_for_connected_device`) both record "the connected device". The option is to let
`connect_to_device` also set up the trainer and drop `ConnectedFmsDevice`. That changes the IPC
flow, so ask first. The PoC frontend calls both commands in sequence.

**Decided** (the user, 2026-10-24): do it and remove `create_fms_for_connected_device`. The PoC's
"Init FMS context" button breaks, and the frontend isn't changed (out of scope).

---

## Phase 5 — Test coverage

### T5.1 Parser coverage

**Depends on:** nothing, so it can be done at any time.

**Files:** `workout/workout_parser.rs`.

**Steps:**
1. Parse `<Warmup>` and `<Cooldown>` as `Block::Ramp`, from PowerLow to PowerHigh, in both
   directions. Zwift `.zwo` files use them for their first and last blocks. Then delete that
   `KNOWN_ISSUES.md` entry.
2. **Pin behaviour with tests:**
   - one test per block type, with all its fields;
   - a block with a missing or invalid attribute is skipped (today's behaviour);
   - `Repeat="300"` doesn't fit `u8`, so the block is skipped;
   - `Power="-1"` and `Power="NaN"` parse;
   - a huge `Duration` saturates (`sec_to_ms`).
3. **Golden test:** `sample.xml` gives exactly 9 blocks, with the expected kinds and
   durations.
4. Keep ignoring `textevent` (out of scope).

### T5.2 Property tests

*(optional, ask first: new dev-dependency)*

Add `proptest` as a dev-dependency and test these:
- **Never panic on arbitrary bytes:** `parse_indoor_bike_data`, `parse_response`,
  `parse_status`, `parse_features`, `parse_supported_power_range`, the advertisement parser.
- **`WorkoutPlan` invariants over random blocks:**
  - the segments are contiguous;
  - the total equals the sum of the block durations;
  - ramp powers move monotonically toward the end value;
  - `segment_at` agrees with a linear scan.

### T5.3 Hardware session

*(needs the user and a trainer)*

**Depends on:** T1.3 and T4.1, so the checklist covers the new behaviour.

**Steps:**
1. Run the [hardware checklist](#appendix-a--hardware-checklist) with the user.
2. Record the results, including D1/D2 behaviour, `0x02` on stopping pedalling, and macOS
   connect cancel-safety, in the session log and in `KNOWN_ISSUES.md`.
3. Turn the captured bytes into fixtures for Indoor Bike Data, control point responses and
   status, and check Resistance Level as s16. Then update or delete the "Not verified on a
   trainer" entry.

### T5.4 Session tests

**Depends on:** T4.3, where `connect_to_device` started setting up the trainer.

Goal: test `app/session.rs` without BLE. `connect_trainer`, `replace_trainer` and `shutdown`
had no tests, because they took btleplug types: `Slot<Trainer>` is
`Slot<Trainer<Peripheral>>`, and connecting went through `DeviceContext`.

**Files:** `app/session.rs`, `bluetooth/device_context.rs`, `commands/workout.rs`,
`crates/velo-ftms/src/testing.rs`.

**Steps:**
1. Make `replace_trainer` and `shutdown` generic over the trainer's `GattPeripheral`. The
   default type parameter of `Trainer` keeps the call sites as they are.
2. Add `TrainerConnector` (`bluetooth/device_context.rs`): connect to a device by name and
   find its FMS. `DeviceContext` implements it, and `connect_trainer` takes one.
3. Make `disconnect_best_effort` generic over `GattPeripheral`, so a fake records it.
4. Add `FakePeripheral::with_id`. Every fake has the same id, so two fakes count as one
   peripheral otherwise.
5. Add `WorkoutAppStateInner::set_running` (`cfg(test)`), so tests can put a running workout
   into the state.

**Tests** (`FakePeripheral`, a `FakeConnector` in `session.rs`'s test module, paused time):
- `stop_running_workout` stops the workout and clears it.
- `replace_trainer`: another peripheral resets and disconnects the old one and stops the
  workout. The same peripheral keeps the link and the new trainer's control.
- `connect_trainer`: sets up the trainer; a reconnect shuts the old trainer down before it
  connects; a failed connect, a device without an FMS and a failed setup each return the
  error, disconnect the device and leave no trainer.
- `shutdown` stops the workout, resets and disconnects the trainer and empties the slot.
- Pin "An exit during `connect_to_device` can leave the new link up" with an ignored test.

Not covered: `get_or_create_context`/`_provider` and the `FmsProvider` part of `shutdown`. They
need a real adapter, since `DeviceContext` can't be built without one.

### T5.5 Discovery tests

**Depends on:** T4.2 (the start/stop race fix, checked only by reading the code) and T5.4.

Goal: test `FmsProvider` without an adapter. It held a `DeviceContext`, and its `DeviceInfo`
carries btleplug's `PeripheralId`, which tests can't build (its field is `pub(crate)` on
Linux, and its serde form differs per platform).

**Files:** `bluetooth/fms_provider.rs`, `bluetooth/device_context.rs`, `bluetooth/mod.rs`,
`bluetooth/testing.rs` (new), `app/session.rs`.

**Steps:**
1. `DeviceInfo<Id = PeripheralId>`, like `DeviceList<K>`. The app keeps the default.
2. `DeviceEventSource` (`device_context.rs`): add, start and stop the event listener.
   `DeviceContext` implements it, and `FmsProvider<E: DeviceEventSource = DeviceContext>`
   holds one. The provider's `Mutex` around the context goes: start and stop already
   serialize on `token`, so it was never contended.
3. `session::shutdown` is generic over the provider's source.
4. `FakeDeviceEvents` in `bluetooth/testing.rs` (`cfg(test)`), shared by the provider's and
   the session's tests.

**Tests** (paused time):
- Only indoor-bike advertisements reach the handler. A full handler drops infos without
  blocking, and later ones still arrive.
- A second start is a no-op. A failed start returns the error, and the next start tries again.
- A stop ends forwarding and stops the listener once. A stop without a start does nothing.
- A stop during a start waits for it, then stops (the T4.2 race). A start after a stop works.
- `session::shutdown` stops discovery.

---

## Testing plan

### Layers

| Layer | What | How | Tasks |
|---|---|---|---|
| Pure | `WorkoutPlan`, parser, byte parsers, `release_command`, status parsing, `PowerLimits` | `#[test]` | T1.1, T1.2, T1.4, T5.1, T5.2 |
| Async with fakes | runner (`RecordingSink`), `TargetWriter` (`FakeControl`), link supervisor (`FakeLink`, exists), `ControlPointClient` (`SimulatedTrainer`, exists), `FmsProvider` (`FakeDeviceEvents`) | `#[tokio::test(start_paused = true)]` | T1.2, T1.3, T1.4, T5.5 |
| Protocol integration | `FitnessMachineService<FakePeripheral>`: IBD, listener/dispatcher, reconnect, timeouts, shutdown | paused time + `timeout` around concurrency | T2.1–T2.4, T4.1 |
| Command logic | `WorkoutState` methods (`ride/workout.rs`), session fns over `Slot<Trainer>` | `#[tokio::test]` | T1.3, T3.2, T5.4 |
| Hardware | the checklist below | manual, with the user | T5.3 |

Command-level IPC tests with Tauri's `test` feature (`tauri::test::mock_builder`) aren't
planned. The commands become thin wrappers, and the error serialization is already tested in
`error.rs`. Add them only if a bug shows up in the wrapper layer.

### Conventions

- **Paused time:** `#[tokio::test(start_paused = true)]`, and tasks spawned with
  `tokio::spawn` (T0.2). Never sleep in real time.
- **Deadlock guard:** wrap every concurrency test as
  `timeout(Duration::from_secs(60), async { … }).await.expect("deadlock or hang")`. With
  paused time, the runtime jumps to the timeout as soon as every task is blocked, so a
  deadlock fails fast instead of hanging the suite.
- **Known-bug tests:** `#[ignore = "KNOWN_ISSUES: <entry title>"]`. The task that fixes the
  bug removes the `ignore`. Then verify stays green while the bug is pinned.
- **Where fakes live:** fakes for protocol code go in `bluetooth/fms/testing.rs`
  (`#[cfg(test)]`): `SimulatedTrainer`, `FakePeripheral`. Fakes used by one module stay in its
  test module: `FakeLink`, `FakeControl`, `RecordingSink`. Move one to a shared
  `#[cfg(test)] mod testing` in its layer once a second module needs it.
- **Control point tests** use `SimulatedTrainer`. It checks op codes and parameter sizes. Teach
  it any new op code you add.
- **Test layout:** follow `.claude/rules/rust.md`, with cases first and helpers last.
  `unwrap()` is allowed in tests.

### Coverage gaps at `315c628`

- `FitnessMachineService`: 0 tests (T2.1–T2.4).
- `RideDataProvider`, `Trainer` setup and shutdown, `replace_trainer`: 0 tests (T2.3, T4.1).
- Timing inside workout blocks: only block boundaries are tested (T1.1, T1.3).
- Discovery (`FmsProvider`, `DeviceContext`): 0 tests (T4.2, partly).
- Parser: the sample file only checks "not empty" (T5.1).

---

## Appendix A — Hardware checklist

Run it with the connect flow in `how-to-connect.md` and logging at debug level. Capture
traffic during steps 2–6: on Linux with `sudo btmon -w velo.snoop`, on macOS with
PacketLogger.

1. **Connect.** Connect and set up the trainer. The log shows "Supported power range" and the
   features.
2. **ERG steps.** Run a workout with three 60 s SteadyState steps (150/200/150 W).
   - The trainer changes at each boundary, within 1–2 s.
   - The log shows one control point write per change.
3. **Link loss.** In the middle of a step, switch the trainer off for 10 s, then on again.
   - The supervisor reconnects.
   - The writer applies the target again within about 2 s of the reconnect.
   - The workout clock doesn't jump.
   - The UI gets one `APP_ERROR` for the outage, not one per retry.
4. **FreeRide, stop, finish.** Check FreeRide, stop and finish: the trainer leaves ERG as
   decided in D2. Pedal at different cadences, and resistance should follow speed, not hold
   watts.
5. **Pause in the app.** Pause and resume in the app. Check the D1 behaviour while paused, and
   that the target comes back on resume.
6. **Trainer button and safety key** (D3), if the trainer has them.
   - Pause or stop on the trainer pauses the workout, and resume on the trainer resumes it.
   - Also record whether stopping pedalling sends `0x02`.
7. **Closing the app.** Close the window in the middle of a workout. The trainer leaves ERG and
   disconnects (T4.1).
8. **Another app has control.** Connect another app (e.g. Zwift) first, so it holds control.
   Velo reports "Control Not Permitted" once, and doesn't spam errors or fight for control in
   a tight loop.
9. **macOS only.** Switch the trainer off and start a connect. After the timeout, the connect
   is cancelled: no late reconnect happens 30 s later.
10. **Fixtures.** Save Indoor Bike Data, control point and status bytes as test fixtures
    (T5.3). Check the Resistance Level field against the trainer's display.

---

## Appendix B — Reference facts

### What the current ticker does

This was measured with a standalone copy of the tick loop in `workout_controller.rs`, before
T1.3:

| Workout | Plan | Current ticker |
|---|---|---|
| IntervalsT 3×(30 s @ 250 W / 120 s @ 125 W) | 30/120 s per pair, 450 s total | 31 s / 121 s per step. The last 125 W step gets 115 s. |
| Ramp 300 s, 45 → 135 W (19 steps) | 15.79 s per step | 16 s per step. The last step starts at 288 s and gets 12 s. |
| Tabata 8×(20 s / 10 s) | effort 8 at 210 s, final recovery 230–240 s | 21 s / 11 s per step. Effort 8 starts at 224 s and lasts 16 s, and the final recovery is never sent. |

Cause: the step countdown (`i2.duration < TICK_INTERVAL_MS`, `workout_controller.rs:156`)
and the block countdown (`elapsed_ms >= total_duration`, `:166`) are separate clocks. Block
boundaries are on time, and that's all the current tests check.

### Spec facts the plan relies on

All references are to `docs/FTMS_v1.0.pdf`, which is gitignored. Download it as described in
`CLAUDE.md`.

- **§4.16.2.1:** control "remains valid until the connection is terminated, the notification
  of the Fitness Machine Status is sent with the value set to Control Permission Lost …, or
  the Reset procedure … is initiated by the Client." So control must be requested again after
  every reconnect, and targets must be written again (T1.2).
- **§4.16.2.2, Reset:** "set the control parameters to their respective default values (e.g.,
  target speed set to 0, inclination set to 0)", Training Status Idle, time fields 0.
- **§4.16.2.9, Stop or Pause:** it only stops the time fields. It says nothing about targets.
- **§4.16.2.18:** Indoor Bike Simulation Parameters. The parameter is wind speed (s16, 0.001
  m/s), grade (s16, 0.01 %), Crr (u8, 0.0001) and Cw (u8, 0.01 kg/m).
- **§4.17, status op codes:**
  - `0x01` Reset;
  - `0x02` Stopped or Paused by the User, whose parameter is `0x01` stop or `0x02` pause
    (Table 4.16);
  - `0x03` Stopped by Safety Key;
  - `0x04` Started or Resumed by the User;
  - `0xFF` Control Permission Lost.
- **§4.17.1:** a change made by the user on the trainer is notified to all clients. A change
  made by a client is notified to the *other* clients only.
- **§4.18:** a record split across notifications must not be merged across a link loss.
- The spec doesn't say what happens to targets on disconnect.

### Baseline at `315c628`

- `cargo test`: 95 passed.
- `cargo clippy`: clean.
- `cargo check --release`: 40 warnings, all dead code and unused imports.
- `src-tauri/src`: about 5,700 lines.
- `FitnessMachineService` is 620 lines.

---

## Later, not planned

Write these up as tasks only if the user asks for them:

- A `WORKOUT_STATUS` event with progress (phase, elapsed, segment, target) for a future UI. The
  runner's `watch<WorkoutStatus>` from T1.3 already holds the data.
- Start and stop the trainer's own training session (`0x07` / `0x08`) together with the
  workout.
- `textevent` messages.
- The Training Status characteristic (`0x2AD3`).

---

## Session log

One line per session, newest last: date, task, short sha (or "uncommitted"), and notes for the
next session.

- 2026-10-17 — Review and plan written (this file). `KNOWN_ISSUES.md` got the "Workout" and
  "Async / lifecycle" sections and the Warmup/Cooldown entry. Uncommitted. The next step is
  T0.1.
- 2026-10-18 — T0.1, uncommitted, on `chore/update-backend-plan`. Steps 3 and 4 were already
  done by the user: `ee98ce8` committed this file and `KNOWN_ISSUES.md`, and `input.txt` was
  gone. Deleted `docs/ARCHITECTURE_REVIEW.md` and repointed `docs/ARCHITECTURE.md` and
  `CLAUDE.md`. The link check still matches this file, which names the deleted review in its
  intro and in T0.1; nothing else does. `315c628` is merged into `main` (`d9b55a4`), so base
  later tasks on `main`.
- 2026-10-18 — T0.1 committed as `c045b19`.
- 2026-10-18 — T0.2, uncommitted. `ride/trainer.rs` and `fms_provider.rs` now use
  `tokio::spawn`. Both run inside async commands, so a runtime context exists. Only the five
  `setup` spawns in `lib.rs` still use `tauri::async_runtime`. D4 is now decided. Updated
  `.claude/rules/rust.md` and the task table and setup notes in `docs/ARCHITECTURE.md`.
  95 tests pass, clippy is clean, `cargo check --release` gives 40 warnings (unchanged).
- 2026-10-18 — T0.2 committed as `e0de08a`. PR #14 merged the plan, T0.1 and T0.2 into `main`
  (`e86f2bd`). Later tasks branch from `main`.
- 2026-10-18 — T1.1, uncommitted, on `refactor/t1-1-workout-plan`. Added `ride/target.rs`
  (`Target`) and `workout/plan.rs` (`WorkoutPlan`, `Segment`, `POWER_STEP_WIDTH`). 11 tests,
  106 in total. Deviations: only two of the three `block_instructions.rs` tests are ported.
  The zero-step-width test is dropped, since the step width is now a non-zero constant and a
  zero divisor would fail to compile. A private `watts()` replaces `multiply_to_u16`, with its
  own test. `cargo check --release` gives 46 warnings,
  40 + 6 dead code, all removed by T1.3: `Target`, `POWER_STEP_WIDTH`, `Segment`,
  `WorkoutPlan`, its associated items, `watts`. `block_instructions.rs` stays until T1.3.
- 2026-10-18 — T1.1 committed as `c1db7c3`, merged into `main` with PR #15.
- 2026-10-18 — T1.2, uncommitted, on `fix/t1-2-target-writer`. `TargetWriter`, `TargetSink`,
  `TrainerControl`, `ErrorSink` in `ride/target.rs`; `release_command` and `FLAT_ROAD` in
  `ride_controller.rs`; op `0x11`; feature bits 2 and 13; `ControlPointClient::revocations`;
  `FitnessMachineService::link_changes` / `control_revocations`. 123 tests (17 new).
  `cargo check --release`: 46 warnings, as before. `Target` is used now, and `Target::Free`
  is never constructed until T1.3. Deviations:
  - Removed `Trainer.ride_controller`. Nothing read it once `set_target_power` and the
    workout went through the writer. The writer's task holds the controller.
  - The writer skips a write while backing off. Only a new desired target or a link change
    clears the backoff. A revocation doesn't, so a trainer that keeps reporting revocations
    can't make the writer spin.
  - `release_command` sends resistance level 0 as the "minimum", without reading `0x2AD6`.
    Added to the KNOWN_ISSUES entry on unchecked targets.
  - `RideControllerError::Timeout` needs no new `AppErrorKind`: it maps to `rideController`.
  - Follow-up for T2.4: when `apply` itself reconnects, the link bump makes the writer apply
    the same target once more. That's harmless, one extra write.
  - Frontend: `set_target_power` now resolves before the write. Failures arrive as `APP_ERROR`.
- 2026-10-18 — T1.2 committed as `19ac770`, merged into `main` with PR #16. D1 decided: the
  recommendation (`PAUSE_TARGET = Target::Free`).
- 2026-10-18 — T1.3, uncommitted, on `fix/t1-3-workout-runner`. New `workout/runner.rs`
  (`WorkoutHandle`, `Clock`, `Phase`, `Command`, `WorkoutStatus`). Deleted
  `workout_controller.rs` (with the `PowerTarget` adapter, which lived there, not in
  `target.rs`) and `block_instructions.rs`. Command logic is in plain async fns
  (`select_blocks`, `start`, `send_command`, `stop`), and `report_finished` is the per-workout
  task. 128 tests: 13 new, 8 old ones deleted with their files. `cargo check --release`: 38
  warnings, down from 46. Notes:
  - `start_workout` no longer takes `AppErrorChannel`: the writer reports target errors.
  - `Clock::deadline` uses `checked_add`, so a plan with absurd durations from a file can't
    overflow `Instant`. That has its own test.
  - The test deadlock guard is 1 h of paused time, not 60 s, since the workouts run on the
    same clock (IntervalsT takes 450 s).
  - The "many presses" test goes through `send_command`. 100 presses in a row fill the
    channel (8), the rest are dropped with a warning, and nothing blocks.
  - New KNOWN_ISSUES entry: `stop_running_workout` sets `Free` on the old trainer, which can
    collide with the new trainer's Request Control on the same peripheral. Candidates to fix
    it: T2.3 or T4.3.
- 2026-10-18 — T1.3 committed as `c948151`, merged into `main` with PR #17.
- 2026-10-18 — T1.4, uncommitted, on `feat/t1-4-trainer-pause`. Phase 1 is complete with it.
  `FitnessMachineStatus::StoppedOrPausedByUser(Option<StopOrPause>)`,
  `ControlPointClient::statuses()` (broadcast, 16), `FitnessMachineService::statuses()`,
  `TrainerEvent` and `Trainer::events()`. The mapping runs in a small task on the trainer
  token (`forward_events`), since `events()` has to return a plain `broadcast::Receiver`.
  `report_finished` became `follow_workout`, which also forwards trainer events with
  `try_send`. `RecordingSink` moved to `workout/testing.rs`, now that the runner and the
  command tests both use it. 135 tests (7 new). `cargo check --release`: 37 warnings, down
  from 38. Not checked on a trainer: whether it sends `0x02` when the rider stops pedalling
  (T5.3 note). New KNOWN_ISSUES entry: the PoC frontend doesn't see pauses made on the
  trainer, since no event carries the workout status.
- 2026-10-22 — T1.4 committed as `b95befb`, squash-merged into `main` as `8c17e06` with PR #18.
- 2026-10-22 — T2.1, uncommitted, on `refactor/t2-1-gatt-peripheral-seam`. New `fms/gatt.rs`
  (`GattPeripheral`, `NotificationStream`), `FitnessMachineService<P = Peripheral>` and
  `BleControlPoint<P>`, `FakePeripheral` and `fitness_machine_service()` in `fms/testing.rs`.
  138 tests (3 new, plus 1 ignored for A4: it fails with `Timeout(RequestControl)`, so T2.2
  only removes the `ignore`, no assertion to flip). `cargo check --release`: 37 warnings,
  unchanged. Deviations:
  - `GattPeripheral::Id` also needs `Display`, since the connect error log prints the id.
  - `unsubscribe` isn't in the trait: nothing calls it, and a trait method only for it added a
    warning. It sits in an `impl FitnessMachineService<Peripheral>` block until T2.2 deletes it.
  - The bounds name the trait as `gatt::GattPeripheral`. Importing it would make btleplug's
    `connect`/`id`/... ambiguous on `Peripheral` in the discovery functions.
  - Test 1 pins the whole call sequence of a first `request_control`: Connect, Notifications,
    Subscribe(`0x2AD9`), Subscribe(`0x2ADA`), Write(`0x2AD9`, `[0x00]`).
  - `FakePeripheral` starts disconnected. `disconnect()` acts like `drop_link()`.
- 2026-10-22 — T2.1 committed as `f1e2126`, squash-merged into `main` as `a1dab9e` with PR #19.
- 2026-10-22 — T2.2, uncommitted, on `fix/t2-2-lock-free-fms`. `FitnessMachineService` holds
  the peripheral and a `Characteristics` struct without locks, `connecting` (tokio) and
  `link_state` (std, never across an await), in that lock order. `unsubscribe` is deleted.
  `CONNECT_TIMEOUT` moved to the FMS (`pub`), and the supervisor imports it. New variants:
  `ConnectionError::Timeout`, `SubscriptionError::Timeout`, `ReadError::Timeout`. Three
  KNOWN_ISSUES entries removed, and the cancel note in "A trainer that was shut down can
  reconnect" updated. 143 tests (5 new, A4 no longer ignored). `cargo check --release`: 36
  warnings, down from 37. Deviations and notes:
  - `LinkState` also has a `generation`, bumped on every reset. A subscribe that finishes
    after a reset doesn't record its subscription for the new link. Without it, a subscribe
    racing a reconnect could leave Indoor Bike Data marked as subscribed when it isn't.
  - Also bounded, beyond the plan's list: the control point write (5 s, `WriteFailed("timed
    out")`), `disconnect` (5 s), and getting the notification stream (5 s). On BlueZ the
    latter adds a D-Bus match rule, so it can hang too.
  - `disconnect` takes `connecting` as well, so it waits for a running connect (at most
    `CONNECT_TIMEOUT`).
  - `peripheral_id` and `release` are sync now. `is_trainer_device` (`lib.rs`) compares the id
    and then asks `is_connected`.
  - Not changed: `find_fitness_machine_service` still connects without a timeout. Only
    `init_fms` uses it, and T3.1 deletes both.
  - Test 5 drives `on_listener_end` directly, since a cancelled listener can't be made to see
    its stream end first. Checked by removing the id check: the test fails then.
  - For T5.3: after the listener's stream ends on a live link, the next command subscribes to
    `0x2AD9` and `0x2ADA` again. BlueZ should accept a second StartNotify from the same client.
    Check it on hardware.
- 2026-10-22 — T2.2 committed as `56e92a7`, squash-merged into `main` as `e8493f5` with PR #20.
- 2026-10-22 — T2.3, uncommitted, on `fix/t2-3-trainer-lifetime`. `FitnessMachineService::close`
  (an `Arc<AtomicBool>` shared by clones) makes `connect` and commands fail with the new
  `ConnectionError::Closed`. `get_indoor_bike_data` returns its `JoinHandle`, and
  `RideDataProvider` keeps it. `Trainer` keeps the handles of the supervisor, the writer and the
  event mapper. `shutdown`: cancel, await (2 s in total, then abort), close, disconnect. 147
  tests (4 new). `cargo check --release`: 36 warnings, unchanged. Deviations:
  - `Trainer`, `RideController` and `RideDataProvider` are generic over `GattPeripheral`
    (default `Peripheral`), so the tests can run `Trainer::setup` and `shutdown` on
    `FakePeripheral`.
  - `ControlPointError::ConnectionError` became `Connection(#[from] ConnectionError)`, so a
    command on a closed FMS reports `Closed` (and other connect failures their cause).
    `ConnectionError` now derives `PartialEq, Eq`.
  - `release()` is deleted: `close()` does the same reset and also sets the flag.
  - The ride data stream's token is a child of the trainer token. A stream that a stale clone
    starts while `shutdown` runs is then cancelled too.
  - The 2 s limit is for all tasks together, not 2 s each.
  - Test 4 adds a task that ignores its token to the trainer's list, since all real trainer
    tasks stop on cancel (the writer also during a write).
  - Checked by removing `close()` from `shutdown`: the clone test fails then.
  - KNOWN_ISSUES: "A trainer that was shut down can reconnect" is replaced with a narrower
    entry. A connect that `shutdown` cancels may still complete in the OS, and `disconnect()`
    returns early while the link is down. That's a real gap, not only a hardware check, so it
    stays under "Async / lifecycle".
- 2026-10-22 — T2.3 committed as `1d78b02` on `fix/t2-3-trainer-lifetime`, not pushed yet.
- 2026-10-22 — T2.4, uncommitted, on `fix/t2-4-notification-dispatcher` (branched from
  `1d78b02`). One notification session per link (`Session` in `LinkState`, task `run_session`)
  routes `0x2AD9`, `0x2ADA` and `0x2AD2` by UUID. It replaces `start_control_point_listener`
  and the Indoor Bike Data task's own stream. The IBD task asks the session for a bounded
  channel (32, `try_send`) with `indoor_bike_data_channel` and starts a new assembler per
  session. `Link` gained `on_connected` and `on_disconnected`. 154 tests (7 new, 1 rewritten
  from the T2.2 listener test). `cargo check --release`: 36 warnings, unchanged. Deviations:
  - Every session start goes through `adopt_link`: reset, session, bump `link`. That includes
    the lazy starts (a command, or the IBD task, finding no session after the stream ended).
    Otherwise a lazy start after an OS reconnect would leave the supervisor nothing to adopt,
    and the writer would never apply the target again. `ensure_session` takes `connecting`, so
    adopting is serialized with connect and disconnect.
  - `Link::on_disconnected`, called when a check finds the link down. It resets the link state
    unless the link is up again under `connecting`. Without it, a link the OS restores between
    the check and `connect` would keep the old session (`connect` returns early when already
    connected).
  - `connect` on an already connected peripheral adopts the link when there is no session. That
    is the usual path in the app: discovery connects before `Trainer::setup`.
  - `SubscriptionError::Connection(#[from] ConnectionError)`, since getting a channel can need a
    new session.
  - KNOWN_ISSUES: the A6 entry is narrowed, not deleted. A drop and OS reconnect within one 2 s
    check still goes unnoticed if the stream doesn't end on link loss. The adapter's
    connect/disconnect events would fix it (T4.2).
  - Checked by making `on_connected` a no-op: the FMS adoption test and the supervisor-only
    trainer test fail. The trainer test with a ride data stream passes anyway, since the IBD
    task adopts the link itself after 2 s.
- 2026-10-22 — T2.3 squash-merged into `main` as `bf1f682` with PR #21.
- 2026-10-22 — T2.4 squash-merged into `main` as `94b8d14` with PR #22. Phase 2 is complete.
- 2026-10-22 — T3.1, uncommitted, on `refactor/t3-1-dead-code`. The crate-wide `allow` is gone.
  `cargo check --release` and `cargo check --all-targets`: 0 warnings, down from 36. 153 tests
  (1 deleted with `IndoorBikeDataAssembler::reset`). Step 5 of the session steps now asks for 0.
  - Deleted: `ride/ride_session.rs`, `TrainingSessionStatus`, `TextEvent`, `init_fms` with
    `find_fitness_machine_service` and `is_indoor_bike` (the PoC frontend never called
    `init_fms`), `lazy_static`, and the unused imports. Two rows of the layering table are fixed
    with them: `workout_parser.rs` and `device_context.rs` no longer import `tauri`, and the FMS
    no longer imports `DeviceContext`. `device_context.rs` still uses `AppError` and `Slot` (T3.2).
  - `RideController`: deleted incline, speed, cadence, resistance, start, stop, pause and resume.
    `release_command` builds `SetTargetResistance` itself, so D2's fallback didn't need the
    method. Also deleted `RideControllerError::Unknown` and `SettingTargetError`; the target
    writer's `FakeControl` fails with `NotInitialized` instead.
  - Also deleted: `Slot::clear` (`replace(None)` does it), `IndoorBikeDataAssembler::reset` and
    its test (T2.4 starts a new assembler per session), `convert_to_bytes_u16/_i16`,
    `FakePeripheral::timed_calls` with the call log's timestamps. `WorkoutPlan::segments` is
    `#[cfg(test)]`.
  - Targeted `#[allow(dead_code)]`, each with a reason: 7 `ControlPointCommand` variants (`Reset`
    for T4.1), `SpinDownControl`, `FmsServiceData::is_available` (§3.1, tested),
    `FakePeripheral::set_value` and `ConnectBehaviour::Fail` (fake API for later tests).
  - Deviation: `ControlPointError::NoControl` is deleted, not allowed. It isn't a spec value and
    nothing returns it; `ControlNotPermitted` covers a refused Request Control.
  - `DeviceContext.manager` is `_manager`, with the comment from step 3.
  - `workout_parser.rs` still isn't rustfmt-clean. Left as is to keep the diff small.
- 2026-10-22 — T3.1 committed as `249706c` on `refactor/t3-1-dead-code`, PR #23 open.
- 2026-10-24 — T3.1 squash-merged into `main` as `ccf1a6b` (#23).
- 2026-10-22 — T3.2, uncommitted, on `refactor/t3-2-app-layer` (branched from `249706c`, since
  PR #23 isn't merged yet). New `app/` (`channels.rs`, `emitters.rs`, `session.rs`, and
  `error.rs`, `state.rs`, `events.rs` moved there) and `commands/` (`device.rs` moved from
  `bluetooth/commands.rs`, `workout.rs` moved from `workout/commands.rs`, new `trainer.rs`).
  `lib.rs` keeps only the composition root. IPC names in `generate_handler!` are unchanged.
  The layering grep finds nothing, and verify has a new "layering" step. 153 tests, unchanged.
  `cargo check --release`: 0 warnings. Deviations and notes:
  - The layering grep is wider than the plan's: `\btauri\b|\b(app|commands)::`. The plan's
    `crate::(app|commands)\b` misses grouped imports (`use crate::{\n    app::...}`), the
    style this codebase uses. Checked with a probe file in `ride/`: the step fails.
  - `app::session` imports `commands::workout::WorkoutAppState` for `stop_running_workout`,
    and `commands/` imports `app/`. Both are the app layer, so that's allowed, but it is a
    cycle between the two modules. `WorkoutAppStateInner::take_running` keeps the field private.
  - `ConnectedFmsDevice` lives in `app/session.rs` (set by `commands/device.rs`, read by
    `commands/trainer.rs`). T4.3 may fold it into one connection record.
  - `manage_channels` (`app/channels.rs`) creates the channels inside `setup` and manages the
    senders. `run()` no longer creates them before the builder.
  - The Bluetooth init task stays in `lib.rs` `setup`. It is no emitter, and moving it alone
    into `session.rs` would add a second `tauri::async_runtime` site outside `setup`.
  - `session.rs` has no `shutdown` yet. T4.1 adds it with the exit hook.
  - Docs: `CLAUDE.md`, `docs/ARCHITECTURE.md` (modules, dependency graph redrawn, "Layers" no
    longer "intended", setup, task table, IPC table, which also had the stale count of 15
    commands; it is 14 since T3.1), `.claude/rules/rust.md` (new "Layers" section, spawn rule),
    the `add-tauri-command` skill, the agents, `KNOWN_ISSUES.md`, and three path comments in
    the frontend (`App.tsx`, `WorkoutPage.tsx`, `errors.ts`).
- 2026-10-24 — T3.2 squash-merged into `main` as `8792ec1` (#24).
- 2026-10-24 — T4.1, uncommitted, on `fix/t4-1-exit-hook`. `lib.rs` builds the app and runs it
  with an exit hook: on `RunEvent::Exit`, `on_exit` blocks on `session::shutdown` for at most
  `EXIT_TIMEOUT` (3 s). `session::shutdown` is `replace_trainer(None)` (stops the workout, then
  `Trainer::shutdown(true)`) plus `stop_fms_discovery`. `Trainer::shutdown` sends Reset after
  stopping its tasks and before `close`/disconnect, at most `RESET_TIMEOUT` (2 s). 156 tests
  (3 new). `cargo check --release` and `--all-targets`: 0 warnings. Not tested on a trainer:
  closing the window during a workout is in T5.3. Deviations and notes:
  - Reset is skipped without control (new `FitnessMachineService::has_control`). Then no
    target of Velo's is active, and `send_command` would request control first, which could
    take it from another app. Tested.
  - `Trainer::shutdown(true)` also runs when `connect_to_device` replaces the trainer, so
    switching trainers now resets the old one too.
  - The user approved both on 2026-10-24. D2 records them.
  - The time limits nest: tasks 2 s, then Reset 2 s, then disconnect, inside the 3 s exit limit.
    With tasks that hang, Reset gets only the remaining second.
  - New fake API: `FakePeripheral::stop_answering_control_point`.
  - A peripheral connected without a trainer isn't disconnected on exit. Added to
    `KNOWN_ISSUES.md` for T4.3.
  - Docs: `CLAUDE.md`, `docs/ARCHITECTURE.md` (module tree, App setup step 7, the Reset step in
    `Trainer::shutdown`), `KNOWN_ISSUES.md`.
- 2026-10-24 — T4.1 squash-merged into `main` as `6772afd` (#25).
- 2026-10-24 — T4.2, uncommitted, on `fix/t4-2-discovery-and-adapter`. 162 tests (6 new, all
  for `ScanState`). `cargo check --release` and `--all-targets`: 0 warnings. Not tested with a
  real adapter or trainer. Per step:
  1. `FmsProvider.token` is one tokio `Mutex`, held for the whole start and stop; the token is
     set only after the listener started. Lock order `token`, then `device_context`. Checked by
     reading only (`FmsProvider` needs a btleplug adapter).
  2. **Deviation:** `ScanState` is a `Mutex<usize>` counting users, not a `Mutex<bool>`. With
     a bool, step 3's "stop the scan if this call started it" breaks discovery: when
     discovery starts while `get_devices` scans, it finds the scan running, and
     `get_devices` then stops it under discovery. Now the adapter scans from the first start
     to the last stop. The lock is held across the adapter call, which is bounded by
     `SCAN_TIMEOUT` (5 s). A failed start adds no user. A failed stop still removes one.
     `start_scan`/`stop_scan` are private now (only `DeviceContext` called them). Tested with
     paused time against closures.
  3. `get_devices` ends its scan after the 8 s window (`GET_DEVICES_SCAN_TIME`). Covered through
     `ScanState`, and the call itself checked by reading only.
  4. The emitter uses `FitnessMachineService::is_link_up` (the link has a session), the old
     private `has_session`, now public and used everywhere. Existing session tests cover it.
  5. `try_create_context` bounds `Manager::new` and listing adapters together by
     `CREATE_TIMEOUT` (5 s). Reading only.
  6. `try_connect_to_device_by_name` bounds `connect` by `CONNECT_TIMEOUT`, then disconnects
     as a best effort (5 s), and returns `ConnectionError::Timeout`. `CONNECT_TIMEOUT` moved to
     `bluetooth/connectivity.rs`, since `bluetooth/` must not import `fms/`. Reading only.
  - Also bounded: the adapter's `events()` in `start_event_listener` (`SCAN_TIMEOUT`).
  - Not done: the KNOWN_ISSUES entry about a link that drops and comes back within one
    supervisor check named T4.2 as a candidate, but no step covers it. Still open.
  - Docs: `docs/ARCHITECTURE.md` (Synchronization, task table line numbers), `KNOWN_ISSUES.md`
    (two entries deleted), `CLAUDE.md` (test list).
- 2026-10-24 — T4.2 squash-merged into `main` as `3037d53` (#26).
- 2026-10-24 — T5.1, uncommitted, on `test/t5-1-parser-coverage`. `<Warmup>` and `<Cooldown>`
  parse as `Block::Ramp` (PowerLow to PowerHigh, as written, in either direction). The frontend
  already handles `ramp`, so there is no IPC change. `Block` derives `PartialEq` for the tests.
  The sample test is now a golden test (9 blocks, kinds, durations and powers). New tests: one
  per block type, Warmup/Cooldown in both directions, missing or invalid attributes skipped
  (also negative and fractional durations), `Repeat="300"` skipped, `Power="-1"` and `"NaN"`
  parse, huge durations saturate, top-level `textevent` and unknown elements ignored. 172
  tests (10 new). The file is still not rustfmt-clean. Left as is to keep the diff small.
- 2026-10-24 — T5.1 squash-merged into `main` as `35e29ef` (#27).
- 2026-10-24 — T5.2, uncommitted, on `test/t5-2-property-tests`. The user gave the go-ahead
  for the optional tasks. `proptest` 1.9 is a dev-dependency without default features
  (`std` only, so no `fork`/`timeout` deps). 1.10+ would bump `bitflags` and serde in the
  lockfile, so it is locked at 1.9.0, which adds only 3 packages. The properties sit in each
  module's test module: Indoor Bike Data parses exactly when the body is as long as its flags
  need (sizes from §4.9.1), and the assembler, `parse_response` and `parse_status` never panic
  on arbitrary bytes; Feature and service data parse exactly from 8 and 3 bytes; a parsed
  power range is ordered and `clamp` lands in it, on the increment grid. `WorkoutPlan`:
  contiguous non-empty segments (also with hostile durations and powers), total equals the sum
  of block durations, ramp steps move 5 W at a time from the start value toward the end value
  and stop within one step of it, and `segment_at` agrees with a linear scan, also at every
  boundary and 1 ms before it. Mutating `segment_at` to `s.end < elapsed` or dropping an IBD
  field fails them. 184 tests (12 new). Proptest saves failing cases in
  `src-tauri/proptest-regressions/`; commit those files if one ever shows up.
- 2026-10-24 — T5.2 squash-merged into `main` as `b594b45` (#28).
- 2026-10-24 — T4.3, uncommitted, on `refactor/t4-3-one-connection-record`. The user chose to
  remove `create_fms_for_connected_device` (Decision under T4.3). New
  `session::connect_trainer` (called by `connect_to_device`): `replace_trainer(None)`, connect,
  find the FMS, `Trainer::setup`, `replace_trainer(new)`. A device without an FMS or with a
  failed setup is disconnected again (`device_context::disconnect_best_effort`, which the
  connect timeout path now uses too), so `Slot<Trainer>` is the only record of a connection.
  Deleted: `ConnectedFmsDevice` and its slot, `set_up_trainer`, the command, and `Slot::set`
  (no callers left; its test went with it). 13 commands. KNOWN_ISSUES: deleted "stopping a
  workout for a trainer change can overlap the new trainer's setup" (the old trainer is now
  fully shut down, Reset and disconnect included, before the new connect) and "on exit, a
  peripheral without a trainer isn't disconnected". Added: the PoC's "Init FMS context" button
  calls the removed command, and an exit during `connect_to_device` can leave the new link
  up. No unit test: `connect_trainer` needs btleplug's `DeviceContext`, which has no seam.
  183 tests (one fewer). `how-to-connect.md` drops the init step. Docs: `docs/ARCHITECTURE.md`
  (module tree, startup, app state, connect sequence, IPC table), `CLAUDE.md`.
- 2026-10-24 — T4.3 squash-merged into `main` as `0c2dc20` (#29).
- 2026-10-24 — T3.3, uncommitted, on `refactor/t3-3-workspace-crates`. The user chose to do it.
  Files moved with `git mv`, so history follows them.
  - `crates/velo-ftms`: all of `bluetooth/fms/` except `fms_provider.rs`, plus
    `byte_utility.rs` (private), `connectivity.rs` and `utils.rs` (private). Modules are flat
    (`velo_ftms::control_point`, ...). `fms_provider.rs` stays in the app as
    `bluetooth/fms_provider.rs`, because it is built on `DeviceContext`.
  - `crates/velo-workout`: `workout_parser`, `plan`, `runner`, `testing`, plus a new `target.rs`
    with `Target` and `TargetSink` from `ride/target.rs`. `TargetWriter`, `TrainerControl` and
    `ErrorSink` stay in `ride/target.rs`, since they need `RideControllerError`. So `ride`
    imports `Target` from the workout crate, and the two crates don't know each other. The
    layer diagram in Ground rules is updated.
  - Test doubles: `testing` is `#[cfg(any(test, feature = "testing"))]`, and `src-tauri` turns
    on the `testing` feature in its dev-dependencies. Clippy's test exemption doesn't cover
    the feature build, so `RecordingSink` locks with `unwrap_or_else(PoisonError::into_inner)`.
  - Clippy lints moved to `[workspace.lints.clippy]` in the root `Cargo.toml`, and
    `clippy.toml` moved to the root. Each crate sets `[lints] workspace = true`.
  - `WorkoutParser` derives `Default`: as public API it hit `new_without_default`.
  - `src-tauri` dropped `roxmltree`, `tokio-stream` and `proptest`, now unused there. Lockfile:
    only the two path crates added.
  - `verify_backend.sh`: the layering grep covers `bluetooth/` and `ride/`, and a second grep
    checks that `crates/` don't mention tauri.
  - Same 183 tests: 53 app, 93 velo-ftms, 37 velo-workout.
    `cargo test -p velo-ftms -p velo-workout` builds without Tauri.
  - Follow-ups:
    - `pub` items in the crates no longer get dead-code warnings, so unused API can hide there.
    - `chrono`, `enum-iterator`, `enum-map` and `num-traits` were already unused in
      `src-tauri/Cargo.toml`. Left as is.
  - Docs: `CLAUDE.md`, `docs/ARCHITECTURE.md` (module tree, graph, layers, line refs),
    `.claude/rules/rust.md` and `bluetooth.md` (paths and scopes), the rust-backend agent, the
    add-tauri-command skill, `KNOWN_ISSUES.md` (one path).
- 2026-10-25 — T5.4, uncommitted, on `chore/improve-test-coverage` (the user's branch). The
  user asked how to test `app/session.rs`, then for this task.
  - `replace_trainer` and `shutdown` are generic over the peripheral. `connect_trainer` takes a
    `TrainerConnector` (new, in `bluetooth/device_context.rs`, implemented by `DeviceContext`)
    and `name: &str`. `disconnect_best_effort` is generic and logs the peripheral id instead
    of the address. `try_connect_to_device_by_name` takes `&str` and calls
    `ApiPeripheral::connect` by path, since `GattPeripheral` is in scope there now and has a
    `connect` too.
  - `FakePeripheral::with_id`. The stale `allow(dead_code)` on `ConnectBehaviour::Fail` is
    gone: a session test uses it now.
  - `WorkoutAppStateInner::set_running` (`cfg(test)`).
  - 9 new tests and 1 ignored known-issue test: 63 app tests pass (1 ignored), 193 in total.
    The ignored one fails on its slot assertion with `--ignored`. 30 repeated runs of the
    session tests were green. Each of these mutations of `session.rs` failed at least one
    test: no shutdown before connecting, no disconnect without an FMS or after a failed
    setup, always or never disconnecting the old trainer, not stopping the workout.
  - Finding: `connect_trainer` empties the slot before it connects, so the same-peripheral
    branch of `replace_trainer` only runs when two `connect_to_device` calls overlap. It is
    tested on `replace_trainer` directly.
  - The ordering inside `replace_trainer` (workout stopped before the trainer shuts down)
    isn't observable through the fake: a target set after the shutdown reaches no task. The
    tests check that the workout ends and nothing is written after the Reset.
  - Docs: `CLAUDE.md` (test list), `docs/ARCHITECTURE.md` (module tree, testing note,
    connect sequence), `KNOWN_ISSUES.md` (pointer to the pinned test).
- 2026-10-25 — T5.4 committed as `c73e8a7`.
- 2026-10-25 — T5.5, uncommitted, on `chore/improve-test-coverage`. The user asked how to test
  `fms_provider.rs`, then for this task.
  - `DeviceInfo<Id = PeripheralId>`. `DeviceEventSource` (`device_context.rs`) has
    `add_listener`, `start_listening` and `stop_listening`, so delegating to `DeviceContext`'s
    `*_event_listener` methods doesn't read like recursion. `FmsProvider<E>` holds `E`
    directly: the trait requires `Clone`, like `GattPeripheral`. The provider's
    `Mutex<DeviceContext>` is gone, and with it the "token, then device_context" lock order.
    Its private `add_sender` was inlined.
  - `session::shutdown` is generic over the provider's source, which closes the gap T5.4 left
    there. `get_or_create_context`/`_provider` are still untested (they need an adapter).
  - `bluetooth/testing.rs` (`cfg(test)`): `FakeDeviceEvents` and `StartBehaviour`, shared by
    the provider's and the session's tests.
  - 9 new tests: 72 app tests pass (1 ignored), 202 in total. 30 repeated runs were green.
    Each of these mutations failed at least one test: no already-running check, a stop that
    doesn't wait for a start (the T4.2 race, so it is now covered), no cancel on stop, the
    token set before the start succeeds, no indoor-bike filter, a blocking send to the
    handler, a shutdown that doesn't stop discovery.
  - New in `KNOWN_ISSUES.md`: discovery can look started after the adapter's event stream
    ended. From reading the code only, and it's unverified whether the stream ever ends.
  - Docs: `CLAUDE.md` (architecture block, test list), `docs/ARCHITECTURE.md` (module tree,
    testing note, task table line refs, lock note, token storage, which was stale for
    `FmsProvider` and `RideDataProvider`).
- 2026-10-25 — Bluetooth status, outside the task list (the user asked for it), on
  `feat/bluetooth-status` off `main`, squash-merged by PR. Backend only, the frontend comes next.
  - New `BluetoothStatus` (`bluetooth/dto.rs`: on, off, unknown, unavailable, unauthorized)
    in a `watch` (`BluetoothStatusChannel`), emitted as `bluetooth_status` (task 4b) and read
    by the new `get_bluetooth_status` command. `DeviceContext::watch_adapter_state` sets it
    and starts the follower (task 5b, `adapter_state.rs`); a failed setup sets `unavailable`,
    or `unauthorized` for the new `ConnectionError::PermissionDenied`.
  - Follow-ups done in the same change: the follower restarts the scan when Bluetooth comes
    back on (`ScanState::restart`), and `get_fms_devices`, `start_fms_device_listener` and
    `connect_to_device` fail fast with the new `AppError::BluetoothOff` (kind `bluetoothOff`,
    added to `src/errors.ts`) or with `PermissionDenied` (`session::check_usable`).
  - Platform work: BlueZ's `adapter_state` reports a failed query as off, so an off is
    confirmed with `adapter_info`. Apple: `objc2-core-bluetooth` (target dependency, the
    version btleplug uses) asks for the permission when the state is unknown, and
    `src-tauri/Info.plist` adds `NSBluetoothAlwaysUsageDescription`, without which macOS
    kills the bundled app when it uses Bluetooth. Android and Windows gaps are in
    `KNOWN_ISSUES.md` ("Bluetooth status").
  - Not run on hardware or on macOS/Windows; the Apple code has never been compiled.
