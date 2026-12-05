---
name: add-tauri-command
description: End-to-end checklist for adding or changing a Tauri command or event in Fliets (Rust command, registration, state, capability, TS types and call site). Use whenever a feature needs new frontend<->backend communication.
---

# Add a Tauri command (or event) end to end

Work through every step. Skipping one usually produces a silent runtime failure, not a
compile error.

## Rust

1. **Write the command** in `src-tauri/src/commands/<area>.rs` (`device`, `trainer`, `workout`,
   or a new file listed in `commands/mod.rs`). Commands are the app layer: `bluetooth/`,
   `ride/` and the `crates/` must not use Tauri (`devtools/verify_backend.sh` checks it):
   ```rust
   /**
    * <What it does>
    */
   #[tauri::command(async)]
   pub async fn verb_noun(some_arg: u16, trainer: State<'_, Slot<Trainer>>) -> AppResult<ReturnType> {
       ...
   }
   ```
   - Return `AppResult<T>` (`app/error.rs`). Module errors convert into `AppError` with `?`. A new
     error enum needs a `#[from]` variant + `kind()` arm, and the kind in `src/errors.ts`.
   - If it needs a service, take `State<'_, T>`. Services that can be missing (Bluetooth,
     the trainer) are `Slot<T>`s (`app/state.rs`): `slot.get().await.ok_or(AppError::NoTrainer)?`.
   - Keep it thin. Logic that combines several services (setting up or replacing the trainer)
     goes in `app/session/` (`devices.rs`, `workouts.rs` or `shutdown.rs`).
2. **Argument and return types** go in `src-tauri/src/ipc/<area>.rs`, the only code that uses
   serde: derive `Serialize` (or `Deserialize`, for an argument) with
   `#[serde(rename_all = "camelCase")]`, and convert from the domain type with an explicit
   `From` instead of serializing it as it is. Add a test that pins the JSON.
3. **Register it** in `generate_handler![...]` in `src-tauri/src/lib.rs`.
4. **Manage any new state** in `.setup(...)` in `lib.rs` (`app.manage(...)`), never from a
   command: a second `manage` for the same type is silently ignored. Use a `Slot<T>` if it can
   be missing or replaced at runtime.
5. **Events instead of commands?** For streaming data, add a constant to `app/events.rs`, a
   channel struct and its receiver to `app/channels.rs` (`manage_channels`), and an emitter
   task to `spawn_emitters` in `app/emitters.rs` (see `RIDE_DATA`).
6. **Plugin APIs** (fs, dialog, shell) used from JS need a permission in
   `src-tauri/capabilities/migrated.json`. Plain custom commands don't.
7. `cargo check && cargo clippy`

## TypeScript

8. Add/extend the payload interface in the feature's `*.models.ts` (camelCase fields).
9. Call it:
   ```ts
   import { invoke } from '@tauri-apps/api/core';
   const result = await invoke<ReturnType>('verb_noun', { someArg: 42 });
   ```
   Wrap reads in `useQuery` and writes in `useMutation` (`@tanstack/react-query`). Surface
   errors in the UI with `errorMessage(e)` from `@/errors` (rejections are `AppError`s).
10. For events: `useTauriEvent<Payload>(EVENT_NAME, ...)` or `useLatestEvent<Payload>(EVENT_NAME)`
    from `src/useTauriEvent.ts`, which unlisten on unmount.
11. `npx tsc --noEmit && npm run lint`

## Finish

12. Run the `ipc-reviewer` agent on the change, or check its list manually.
13. If BLE hardware is required, say the feature is untested at runtime and point at
    `how-to-connect.md`.
