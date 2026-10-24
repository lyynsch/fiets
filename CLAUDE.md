# Velo

Desktop app (Tauri v2) for controlling smart bike trainers over Bluetooth LE. It connects to a
trainer via the **Fitness Machine Service (FMS)**, streams ride data (power, cadence, speed) to the
UI, and runs structured workouts (Zwift `.zwo`-style XML, see `assets/workouts/sample.xml`) by
setting target power block by block.

- Backend: Rust in `src-tauri/` (`btleplug` for BLE, `tokio` async, `roxmltree` for workouts)
- Frontend: React 18 + TypeScript + Vite in `src/`, Chakra UI v3, TanStack Query, React Router 6
- Mobile is planned (`#[cfg_attr(mobile, tauri::mobile_entry_point)]` is already in `lib.rs`)

## Commands

Run everything from the repo root. The root `Cargo.toml` is a workspace with `src-tauri` as its
only member, so `target/` lives at the root.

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
                   _provider, connect_trainer, replace_trainer, stop_running_workout,
                   shutdown),
                   error.rs (AppError, serialized as { kind, message }), state.rs (Slot<T>),
                   events.rs (event-name constants: RIDE_DATA, DEVICE_INFO, APP_ERROR,
                   WORKOUT_FINISHED)
  commands/        #[tauri::command]s: device.rs (scan, connect, which also sets up the
                   trainer), trainer.rs (POC ride data/power), workout.rs
                   (parse/start/stop/pause/resume, WorkoutAppState)
  bluetooth/       BLE discovery/connection (DeviceContext), FMS protocol (fms/: control point,
                   indoor bike data parsing, UUIDs)
  ride/            RideDataProvider (streams IndoorBikeData -> RideData via mpsc channel),
                   RideController (sets target power through the FMS control point),
                   TargetWriter (target.rs: desired Target, applied, retried and re-applied
                   after reconnects by one task per trainer),
                   Trainer (FMS + provider + target writer, set up and replaced together;
                   events(): TrainerEvent, pause/resume pressed on the trainer; shutdown
                   awaits its tasks, sends Reset when it disconnects, and closes the FMS,
                   so stale clones can't reconnect)
  workout/         WorkoutParser (XML -> Vec<Block>), WorkoutPlan (blocks -> target segments at
                   absolute offsets), runner.rs (WorkoutHandle: runner task that sets each
                   segment's Target on the trainer's TargetWriter)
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
Streaming data goes through tokio `mpsc` channels to an
emitter task (`app/emitters.rs`), which calls `handle.emit(EVENT, payload)`. The frontend
`listen`s. Only `lib.rs`, `app/` and `commands/` may use Tauri or `AppError`;
`devtools/verify_backend.sh` checks that `bluetooth/`, `ride/` and `workout/` don't.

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
  and command logic (against a recording `TargetSink`, paused tokio time), the target writer
  (against a fake `TrainerControl`), the link
  supervisor (reconnect/backoff against a fake `Link`), scan start/stop counting
  (`device_context.rs::ScanState`), and the
  FTMS protocol (`bluetooth/fms/`: Indoor Bike Data, control point payloads/responses, status,
  advertisement, byte helpers). Control point behaviour is tested against
  `fms/testing.rs::SimulatedTrainer`, a spec-checking server double behind the
  `ControlPointTransport` trait. Use it for new control point tests instead of BLE.
  `FitnessMachineService` is generic over `GattPeripheral` (`fms/gatt.rs`) and is tested
  against `fms/testing.rs::FakePeripheral` (link drops, notifications, call log).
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
