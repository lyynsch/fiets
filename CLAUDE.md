# Velo

Desktop app (Tauri v2) for controlling smart bike trainers over Bluetooth LE. It connects to a
trainer via the **Fitness Machine Service (FMS)**, streams ride data (power, cadence, speed) to the
UI, and runs structured workouts (Zwift `.zwo`-style XML, see `assets/workouts/sample.xml`) by
setting target power block by block.

- Backend: Rust in `src-tauri/` (the Tauri app) and two Tauri-free crates in `crates/`:
  `velo-ftms` (FTMS protocol over `btleplug`) and `velo-workout` (`roxmltree` parser, plan,
  runner). `tokio` async throughout.
- Frontend: React 18 + TypeScript + Vite in `src/`, Chakra UI v3, TanStack Query, React Router 6
- Mobile is planned (`#[cfg_attr(mobile, tauri::mobile_entry_point)]` is already in `lib.rs`)

## Commands

Run everything from the repo root. The root `Cargo.toml` is a workspace (`src-tauri`,
`crates/velo-ftms`, `crates/velo-workout`) that also holds the shared clippy lints, so
`target/` and `clippy.toml` live at the root. `cargo test -p velo-ftms` or `-p velo-workout`
builds and tests that crate without Tauri.

| Task | Command |
|---|---|
| Run the app (Vite + Rust, hot reload) | `npm run tauri dev` |
| Type-check + build frontend | `npm run build` |
| Lint frontend | `npm run lint` |
| Check Rust | `cargo check` |
| Lint Rust | `cargo clippy` |
| Rust tests | `cargo test` |

Verify a change with `cargo check` (Rust) or `npx tsc --noEmit` (TS) at minimum. BLE features
can't be exercised without a real trainer. Say so rather than claiming they were tested; the
manual flow is in `how-to-connect.md`.

## Architecture

```
src-tauri/src/
  lib.rs           composition root: plugins, manage(), spawn_emitters, generate_handler! list,
                   exit hook (RunEvent::Exit -> session::shutdown, 3 s limit)
  app/             the app layer, with commands/ the only code that uses Tauri:
                   channels.rs (mpsc channel structs managed as state), emitters.rs (tasks that
                   emit channel messages as events), session.rs (get_or_create_context/
                   _provider, get_usable_context (fails fast while Bluetooth is off),
                   connect_trainer, replace_trainer, stop_running_workout, shutdown),
                   error.rs (AppError, serialized as { kind, message }), state.rs (Slot<T>),
                   events.rs (event-name constants: RIDE_DATA, DEVICE_INFO, APP_ERROR,
                   WORKOUT_FINISHED, BLUETOOTH_STATUS)
  commands/        #[tauri::command]s: device.rs (Bluetooth status, scan, connect, which also
                   sets up the trainer), trainer.rs (POC ride data/power), workout.rs
                   (parse/start/stop/pause/resume)
  bluetooth/       BLE discovery/connection (DeviceContext), adapter_state.rs (BluetoothStatus
                   on/off/unknown/unavailable/unauthorized, followed by a DeviceContext task
                   that also restarts the scan when Bluetooth comes back on),
                   fms_provider.rs (FTMS discovery
                   on top of a DeviceEventSource: DeviceContext in the app), testing.rs
                   (FakeDeviceEvents, tests only)
  ride/            RideDataProvider (streams IndoorBikeData -> RideData via mpsc channel),
                   RideController (sets target power through the FMS control point),
                   TargetWriter (target.rs: desired Target, applied, retried and re-applied
                   after reconnects by one task per trainer),
                   Trainer (FMS + provider + target writer, set up and replaced together;
                   events(): TrainerEvent, pause/resume pressed on the trainer; shutdown
                   awaits its tasks, sends Reset when it disconnects, and closes the FMS,
                   so stale clones can't reconnect),
                   WorkoutState (workout.rs: selected blocks + running WorkoutHandle,
                   select/start/stop/send_command, follow_workout forwards trainer pauses)
crates/
  velo-ftms/       the FTMS client: control point (+ client), indoor bike data parsing,
                   feature, status, advertisement, UUIDs, FitnessMachineService (generic over
                   GattPeripheral), link supervisor, connectivity errors, byte helpers;
                   testing.rs fakes (feature `testing`)
  velo-workout/    target.rs (Target, TargetSink), WorkoutParser (XML -> Vec<Block>),
                   WorkoutPlan (blocks -> target segments at absolute offsets), runner.rs
                   (WorkoutHandle: runner task that sets each segment's Target on a
                   TargetSink, the trainer's TargetWriter in the app); testing.rs
                   RecordingSink (feature `testing`)
src/
  routing.tsx      routes: /device, /workout (children of App.tsx layout)
  device/          scan + connect UI
  workout/         workout file selection, block visualization (recharts)
  components/ui/   Chakra v3 snippets (provider, color-mode), imported via the `@/` alias
  errors.ts        AppError type + errorMessage() for rejected invokes
```

Data flow: frontend `invoke`s a command (`commands/`), which reads services from `tauri::State`
and leaves orchestration across services (connecting, setting up or replacing the trainer) to
`app/session.rs`. Everything is managed once in `setup`. Services that may be missing or replaced live in a `Slot<T>`:
`DeviceContext` and `FmsProvider` (created on first use, retried if Bluetooth is unavailable),
and `Trainer` (set by `connect_to_device`, the only record of the connected device).
Streaming data goes through tokio `mpsc` channels (the Bluetooth status through a `watch`,
which `get_bluetooth_status` also reads) to an
emitter task (`app/emitters.rs`), which calls `handle.emit(EVENT, payload)`. The frontend
`listen`s. Only `lib.rs`, `app/` and `commands/` may use Tauri or `AppError`;
`devtools/verify_backend.sh` checks that `bluetooth/` and `ride/` don't. The crates in
`crates/` can't see the app crate at all, and the same script checks they don't depend on
Tauri.

## Current state / gotchas

- **Chakra UI is v3.** Many examples online are v2 (`colorScheme`, `isDisabled`, `spacing`,
  `<FormControl>`, `as={...}`). Use the v3 API (`colorPalette`, `disabled`, `gap`, `Field.Root`,
  `asChild`). Color mode comes from `next-themes` via `src/components/ui/color-mode.tsx`.
- TanStack Query is `@tanstack/react-query` (v5). The legacy v3 `react-query` package is gone.
- Tauri v1 → v2 migration: permissions live in `src-tauri/capabilities/migrated.json`.
- Commands return `AppResult<T>` (`app/error.rs`). Module errors are `thiserror` enums that convert
  into `AppError` with `?`. The frontend reads `errorMessage(e)` from `src/errors.ts`.
  Background tasks report errors as the `APP_ERROR` event. `cargo clippy` denies
  `unwrap`/`expect`/`panic!` outside tests.
- Unit tests cover error, state, workout parser, workout plan, ride data, the workout runner
  and `WorkoutState` (against a recording `TargetSink`, paused tokio time), the target writer
  (against a fake `TrainerControl`), the link
  supervisor (reconnect/backoff against a fake `Link`), scan start/stop/restart counting
  (`device_context.rs::ScanState`), following the adapter's on/off state
  (`bluetooth/adapter_state.rs`), the session (`app/session.rs`: connecting, replacing and
  shutting down the trainer, against `FakePeripheral` and a fake `TrainerConnector`), FTMS
  discovery (`FmsProvider` against `bluetooth::testing::FakeDeviceEvents`), and the
  FTMS protocol (`crates/velo-ftms`: Indoor Bike Data, control point payloads/responses,
  status, advertisement, byte helpers). Control point behaviour is tested against
  `velo_ftms::testing::SimulatedTrainer`, a spec-checking server double behind the
  `ControlPointTransport` trait. Use it for new control point tests instead of BLE.
  `FitnessMachineService` is generic over `GattPeripheral` (`velo-ftms/src/gatt.rs`) and is
  tested against `velo_ftms::testing::FakePeripheral` (link drops, notifications, call log).
  The app crate's tests reach the fakes through the `testing` feature (dev-dependencies).
  `proptest` property tests (in the modules' own test modules) cover the FTMS byte parsers
  (no panics on arbitrary bytes, length rules) and `WorkoutPlan` invariants.
- **Known bugs and spec deviations are tracked in `KNOWN_ISSUES.md`.** Read the relevant section
  before changing an area. Remove an
  entry in the same commit that fixes it, and add new ones you find but don't fix.

## Where to find more

- `docs/ARCHITECTURE.md`: backend modules, app state, async tasks and channels, data flows
- `BACKEND_PLAN.md`: backend work plan with status, decisions, ground rules and tasks. Read
  it before restructuring the backend, and follow its session steps when working on a task.
- `.claude/rules/`: coding conventions, scoped to Rust or frontend files
- `.claude/rules/bluetooth.md`: FTMS protocol guideline (byte order, Indoor Bike Data layout,
  control point, status), plus where the current code deviates from the spec
- `docs/FTMS_v1.0.pdf`: the Fitness Machine Service spec itself. It is Bluetooth SIG
  proprietary, so it's gitignored and not in the repo. Download "Fitness Machine Service 1.0"
  from https://www.bluetooth.com/specifications/specs/ and save it at that path. If it's
  missing, rely on `.claude/rules/bluetooth.md` and say when a detail can't be verified.
- `.claude/agents/`: subagents (rust-backend, react-frontend, ipc-reviewer)
- `.claude/skills/add-tauri-command/`: checklist for adding a command end to end
- `docs/TAURI_REACT_BEST_PRACTICES.md`: long-form background (large, read sections on demand)
- `docs/velo.drawio.png`: architecture diagram
