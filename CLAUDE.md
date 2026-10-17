# Velo

Desktop app (Tauri v2) for controlling smart bike trainers over Bluetooth LE. It connects to a
trainer via the **Fitness Machine Service (FMS)**, streams ride data (power, cadence, speed) to the
UI, and runs structured workouts (Zwift `.zwo`-style XML, see `assets/workouts/sample.xml`) by
setting target power block by block.

- Backend: Rust in `src-tauri/` (`btleplug` for BLE, `tokio` async, `roxmltree` for workouts)
- Frontend: React 18 + TypeScript + Vite in `src/`, Chakra UI, TanStack Query, React Router 6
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
  lib.rs           app setup: plugins, state init, event emitter tasks, generate_handler! list
  events.rs        event-name constants emitted to the frontend (RIDE_DATA, DEVICE_INFO)
  bluetooth/       BLE discovery/connection (DeviceContext), FMS protocol (fms/: control point,
                   indoor bike data parsing, UUIDs), #[tauri::command]s in commands.rs
  ride/            RideDataProvider (streams IndoorBikeData -> RideData via mpsc channel),
                   RideController (sets target power through the FMS control point)
  workout/         WorkoutParser (XML -> Vec<Block>), WorkoutController (drives RideController),
                   commands.rs (parse/start/stop/pause/resume)
src/
  routing.tsx      routes: /device, /workout (children of App.tsx layout)
  device/          scan + connect UI
  workout/         workout file selection, block visualization (recharts)
  components/ui/   Chakra v3 snippets (provider, color-mode). Migration in progress, see below
```

Data flow: frontend `invoke`s a command, which reads services from `tauri::State`. Services are
registered with `handle.manage(...)`, some lazily (FMS, RideDataProvider, and RideController are only
managed after `init_fms` succeeds). Streaming data goes through tokio `mpsc` channels to an
emitter task in `lib.rs`, which calls `handle.emit(EVENT, payload)`. The frontend `listen`s.

## Current state / gotchas

- **Chakra UI v2 → v3 migration is half done.** `package.json` pins `^2.8.2` and `main.tsx`
  uses the v2 `<ChakraProvider>`, while `src/components/ui/` holds v3 snippets. Ask before
  writing Chakra code that only works in one version.
- **Two react-query packages** are installed. Use `@tanstack/react-query` (v5). `react-query`
  (v3) is legacy and should not be imported.
- Tauri v1 → v2 migration: permissions live in `src-tauri/capabilities/migrated.json`.
- Error handling is inconsistent (`Result<(), ()>`, `Box<dyn Error>`, `String`). See the TODO in
  `lib.rs`. Don't add more `Result<(), ()>`.
- No tests exist yet.
- **Known bugs and spec deviations are tracked in `KNOWN_ISSUES.md`.** Read the relevant section
  before changing an area (the BLE parsing and control point code have several). Remove an
  entry in the same commit that fixes it, and add new ones you find but don't fix.

## Where to find more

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
