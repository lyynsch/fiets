---
paths:
  - "src-tauri/**/*.rs"
---

# Rust conventions (src-tauri)

## Formatting & style

- rustfmt defaults (4-space indent, no `rustfmt.toml`). Existing files aren't all fmt-clean, so
  format only files you touched (`rustfmt --edition 2021 <file>`) to keep diffs reviewable.
- Doc comments on commands/init functions use the existing `/** ... */` style. Match the file.
- Never `println!`/`eprintln!` outside tests. Use `log::{debug,info,warn,error}!`. Modules define
  a `LOGGER_TARGET` constant; pass it as `target:` when the module has one.

## Errors

- Commands return `Result<T, String>` (or a `Serialize` error enum) so the frontend receives a
  message. Do not add new `Result<(), ()>` commands or swallow errors as `Ok(())`.
- Module error enums are named `{Thing}Error` (e.g. `RideControllerError`, `ControlPointError`).
- No `unwrap()`/`panic!` in command paths or spawned tasks. Log and return an error instead.
  Existing `unwrap()`s on `emit` are known debt; don't copy them.

## Async, state & concurrency

- Async runtime is tokio via `tauri::async_runtime::spawn`. Use `tokio::sync::{Mutex, RwLock}`
  (not `std::sync`) for anything held across `.await`.
- Shared services are wrapped as `Arc<Mutex<T>>` and registered with `handle.manage(...)`.
  `State<'_, T>` panics if `T` was never managed, so check whether the type is managed lazily
  (e.g. after `init_fms`) and handle the "not initialized" case via `handle.try_state::<T>()`.
- Don't hold a state lock across long BLE operations if other commands need the same lock.
- Avoid `Box::leak` (one exists in `workout/commands.rs`, known debt).

## IPC types

- Structs sent to the frontend derive `Serialize` with `#[serde(rename_all = "camelCase")]`
  (see `bluetooth/dto.rs`). Command arguments arrive camelCase from JS and Tauri maps them to
  snake_case parameter names automatically.
- Event names live as constants in `events.rs`. Never inline event-name strings.

## BLE / FMS

- UUIDs belong in `bluetooth/fms/uuids.rs`. Byte parsing helpers belong in `byte_utility.rs`.
- FMS data is little-endian with flag-dependent field presence (`IndoorBikeDataFlags`). Parsing
  code must check flags before reading a field, and it's the best place for unit tests.

## File layout (top-to-bottom reading order)

1. Imports grouped: std, external crates, `crate::`/`super::`. Prefer `use` over inline paths
   when a symbol is used more than once.
2. Constants.
3. The primary public type of the file, then supporting types below it.
4. `impl` blocks: constructors, then public methods, then private helpers. A caller sits above
   the helper it calls.
5. Tests in `#[cfg(test)] mod tests` at the bottom: test cases first, helpers last.
