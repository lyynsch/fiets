---
paths:
  - "src-tauri/**/*.rs"
  - "crates/**/*.rs"
---

# Rust conventions (src-tauri and crates/)

## Before committing

- Run `devtools/verify_backend.sh` before every commit that touches backend code (`src-tauri/`,
  `crates/`, `Cargo.toml`, `Cargo.lock`) and commit only if it passes. It runs `cargo check`,
  `cargo clippy` and `cargo test` with `--locked`, after checking for the system libraries. If it fails, fix
  the cause instead of committing anyway, and don't skip it because a change looks trivial.
- A clean run doesn't cover BLE behaviour. Say that it wasn't tested on a trainer.

## Formatting & style

- rustfmt defaults (4-space indent, no `rustfmt.toml`). Existing files aren't all fmt-clean, so
  format only files you touched (`rustfmt --edition 2021 <file>`) to keep diffs reviewable.
  rustfmt follows `mod` declarations, so running it on `lib.rs` or a `mod.rs` formats every
  child module too. Don't, unless you mean to.
- Doc comments on commands/init functions use the existing `/** ... */` style. Match the file.
- Never `println!`/`eprintln!` outside tests. Use `log::{debug,info,warn,error}!`. Modules define
  a `LOGGER_TARGET` constant; pass it as `target:` when the module has one.

## Layers

- Only `lib.rs`, `app/` and `commands/` use `tauri`, `AppError`, `Slot`, the channel
  structs and `ipc/`. `bluetooth/` and `ride/` never import from `app/`, `commands/` or
  `ipc/`; they return their own `{Thing}Error` and take callbacks such as `ErrorSink`. The "layering" step of
  `devtools/verify_backend.sh` checks this.
- `crates/fiets-ftms` (FTMS protocol), `crates/fiets-workout` (workout and `Target`),
  `crates/fiets-store` (the SQLite database), `crates/fiets-intervals` (intervals.icu) and
  `crates/fiets-cloud` (the rider's cloud storage for syncing) are
  libraries the app crate depends on. They don't depend on Tauri or on the app crate (the
  compiler enforces the last one). `fiets-ftms` and `fiets-workout` don't depend on each other;
  `fiets-store` may depend on `fiets-workout` (for the types it stores), never on
  `fiets-ftms`. `fiets-intervals` depends on none of them (workouts cross as .zwo text, rides
  as FIT bytes), nor does `fiets-cloud` (sync files cross as bytes); they are the only crates
  that use `reqwest`. Test doubles another crate needs live in
  their `testing` module behind `#[cfg(any(test, feature = "testing"))]`. They are compiled
  outside `cfg(test)` then, so they can't `unwrap` either.
- Crate items are `pub` API now, so the compiler no longer warns about unused `pub` items in
  them. Delete what the app stops using.
- Commands go in `commands/<area>.rs` and stay thin. Logic that combines several services
  (setting up or replacing the trainer) goes in `app/session/`, in the file for its area
  (`devices.rs`, `last_devices.rs`, `workouts.rs`, `shutdown.rs`). intervals.icu's work runs in
  `app/intervals/` (`IntervalsService`), syncing between devices in `app/sync/` (`SyncService`).

## Errors

- Commands return `AppResult<T>` (`app/error.rs`). The frontend receives `{ kind, message }`.
  Don't return `String`, `()`, or `Box<dyn Error>` errors, and don't swallow errors as `Ok(())`.
- Module error enums are named `{Thing}Error` (e.g. `RideControllerError`, `ControlPointError`),
  derive `thiserror::Error` with a user-readable `#[error(...)]` message, and wrap the error
  they came from (`#[from]` or a `String` with its text) instead of dropping it.
- A new module error gets a `#[from]` variant and a `kind()` arm in `AppError`, plus the same
  kind in `AppErrorKind` (`src/errors.ts`).
- No `unwrap()`/`expect()`/`panic!`/`todo!` outside tests. `[workspace.lints.clippy]` in the
  root `Cargo.toml` denies them in every crate (tests are allowed via the root `clippy.toml`).
  Use `?`, `let ... else`, `.get()` instead of indexing untrusted data, and checked/saturating
  arithmetic on values from files or BLE packets.
- A spawned task has no caller to return an error to. Log it, and if the user should know,
  send an `AppError` to `AppErrorChannel` (emitted as `APP_ERROR`). A task below the app layer
  gets an `ErrorSink` callback instead (see `AppErrorChannel::trainer_errors`). Log `emit`
  failures instead of unwrapping them.
- A panic that slips through ends only its task (the app keeps running). The panic hook in
  `lib.rs` logs it. That is a last resort, not error handling.

## Async, state & concurrency

- Async runtime is tokio. Spawn with `tokio::spawn` in commands, services and tasks. Use
  `tauri::async_runtime::spawn` only where no runtime context exists: `setup` in `lib.rs`, what
  it calls (`spawn_emitters` in `app/emitters.rs`), and sync callbacks. Only `tokio::spawn` runs on a test's runtime, so paused-time tests can drive the
  task. Use `tokio::sync::{Mutex, RwLock}` (not `std::sync`) for anything held across `.await`.
- Manage all state in `setup`. `handle.manage` silently ignores a second call for the same
  type, so never call it from a command. A service that can be missing or replaced goes in a
  `Slot<T>` (`app/state.rs`). Commands take `State<'_, Slot<T>>` and turn an empty slot into an
  `AppError` (`slot.get().await.ok_or(AppError::NoTrainer)?`).
- `handle.state::<T>()` panics when `T` isn't managed. Prefer `State<'_, T>` command arguments.
- Don't hold a state lock across long BLE operations if other commands need the same lock.
- Avoid `Box::leak`.

## Database (`crates/fiets-store`)

- Only `fiets-store` uses `rusqlite`, SQL or the stored formats (`verify_backend.sh` checks
  the first). The rest of the code gets domain types and `StoreError`, never a connection or
  a storage DTO. Why it is built this way: the Database section of `docs/ARCHITECTURE.md`.
- Every access goes through `Database::read`/`write` (`database.rs`): one transaction per
  call, on the `fiets-db` worker thread, retried by a `RetryPolicy` (`Interactive` for
  commands, `Background` for the recorder). Don't open a second connection.
- A write op may run more than once (a commit that failed with an I/O error may have gone
  through), so make it idempotent: `ON CONFLICT ... DO NOTHING`, an insert-or-update, an
  `UPDATE` of one row.
- Fiets has been released (v0.1.0 shipped schema version 1), so riders have databases to
  keep: a released schema is never edited, and neither is the fixture
  `tests/fixtures/fiets.v1.db`. A change is a migration to the next version (hand-written, one
  transaction, a backup copy of the file first), tested from a fixture database of every older
  version (`tests/fixtures/fiets.v<N>.db`, opened in `lib.rs`'s tests). Migrations are the
  `MIGRATIONS` in `schema.rs` (version 2: syncing, released with v0.2.0, fixture
  `fiets.v2.db`; version 3: the built-in workouts' link). Once version 3 is released, add a
  `fiets.v3.db` fixture before the next migration.
- A new synced table, or a new column in one, needs its entity or group in
  `sync/tables.rs` (with `since` its schema version, and a migration that replaces the
  triggers) and its write in `sync/merge.rs`; otherwise its changes stay on the device. Never
  add a column to an existing group: a device on an older release reads the group's values by
  position and would drop them. A peer's field this version doesn't know stays in the clock,
  so the migration that adds its column takes it from there.
- A stored format is a frozen `mod vN` storage DTO in `codec/`, separate from the domain type:
  every field and variant has an explicit `rename` (not the Rust name, not camelCase), and
  structs use `deny_unknown_fields`. A released `vN` is never edited: the `v1`s and their
  golden files are released. Blocks are stored in the lowest version that can hold them
  (`StoredBlocks::of`), so older devices in a sync read what they can. A change is a new version
  that the previous one converts into on read; rows aren't rewritten in bulk. Each version has
  a golden file in `tests/fixtures/` that must keep decoding.
- The database lives in the app data folder, which the bundle identifier (`dev.fiets` in
  `tauri.conf.json`) decides. Changing it makes every rider's data look lost unless the old
  folder is moved along. Debug builds use `fiets-dev.db`, so `tauri dev` never touches the
  real file.
- A recording's `distance_m` is the trainer's total as reported, and a trainer may start again
  from 0 after a reconnect. A ride's distance is the sum of the series' increases, not its last
  value minus its first.
- Test against real SQLite files in a temp dir and in real time, not under paused tokio time.

## IPC types

- Every type sent to or received from the frontend lives in `src-tauri/src/ipc/`, the only
  code besides `AppError` that uses serde (`verify_backend.sh` checks it). A domain type never
  goes over the wire as it is: the wire type mirrors it (`IntensityDto` for `Intensity`) and
  converts from it with an explicit `From` (or into it, for a command argument), so renaming a
  domain type or variant breaks the build instead of the frontend. `fiets-ftms` and
  `fiets-workout` have no serde at all.
- Wire structs derive `Serialize` with `#[serde(rename_all = "camelCase")]` (see
  `ipc/device.rs`). Command arguments arrive camelCase from JS and Tauri maps them to
  snake_case parameter names automatically. A test pins each type's JSON.
- Event names live as constants in `app/events.rs`. Never inline event-name strings.

## BLE / FMS

- Protocol details (byte order, field layouts, control point) are in `.claude/rules/bluetooth.md`.
- UUIDs belong in `crates/fiets-ftms/src/uuids.rs`. Byte parsing helpers belong in its
  `byte_utility.rs`.

## File layout (top-to-bottom reading order)

1. Imports grouped: std, external crates (including `fiets_ftms` and `fiets_workout`),
   `crate::`/`super::`. Prefer `use` over inline paths
   when a symbol is used more than once.
2. Constants.
3. The primary public type of the file, then supporting types below it.
4. `impl` blocks: constructors, then public methods, then private helpers. A caller sits above
   the helper it calls.
5. Tests in `#[cfg(test)] mod tests` at the bottom: test cases first, helpers last.
