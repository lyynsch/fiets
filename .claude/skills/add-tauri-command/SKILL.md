---
name: add-tauri-command
description: End-to-end checklist for adding or changing a Tauri command or event in Velo (Rust command, registration, state, capability, TS types and call site). Use whenever a feature needs new frontend<->backend communication.
---

# Add a Tauri command (or event) end to end

Work through every step. Skipping one usually produces a silent runtime failure, not a
compile error.

## Rust

1. **Write the command** in the feature's `src-tauri/src/<feature>/commands.rs`:
   ```rust
   /**
    * <What it does>
    */
   #[tauri::command(async)]
   pub async fn verb_noun(some_arg: u16, handle: AppHandle) -> Result<ReturnType, String> {
       ...
   }
   ```
   - Return `Result<T, String>` (or a `Serialize` error) with a user-readable message.
   - If it needs a service, take `State<'_, T>` or use `handle.try_state::<T>()` when `T` is
     only managed lazily (FMS / RideDataProvider / RideController after `init_fms`).
2. **Return types** derive `Serialize` with `#[serde(rename_all = "camelCase")]`.
3. **Register it** in `generate_handler![...]` in `src-tauri/src/lib.rs`.
4. **Manage any new state** in `.setup(...)` in `lib.rs` (`app.manage(...)`).
5. **Events instead of commands?** For streaming data, add a constant to `events.rs`, push into
   an `mpsc` channel, and emit from a task in `lib.rs` (see `RIDE_DATA`).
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
   errors in the UI.
10. For events: `listen<Payload>(EVENT_NAME, ...)` inside `useEffect` and return the unlisten.
11. `npx tsc --noEmit && npm run lint`

## Finish

12. Run the `ipc-reviewer` agent on the change, or check its list manually.
13. If BLE hardware is required, say the feature is untested at runtime and point at
    `how-to-connect.md`.
