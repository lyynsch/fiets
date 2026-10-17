# Known issues

Bugs and spec deviations that are known but not fixed yet. When you fix one, add a test that
pins the corrected behaviour where possible and delete the entry here in the same commit.

Line numbers were accurate when the entry was written. Search for the quoted code if they
have drifted.

## Bluetooth / FTMS spec deviations

Spec references (§x.y) point to `docs/FTMS_v1.0.pdf`. Background is in
`.claude/rules/bluetooth.md`.

### Control point never works on compliant trainers

- `src-tauri/src/bluetooth/fitness_machine_service.rs:172`: `subscribe` only accepts NOTIFY, and
  the control point (INDICATE) is never subscribed. Per §4.16.3, a server rejects control point
  writes with "CCCD Improperly Configured" when indications aren't enabled.
- `fitness_machine_service.rs:240` and `:272`: control is marked as granted, and commands are
  logged as successful, as soon as the GATT write returns. The `0x80` response indication and
  its Result Code (§4.16.2.22) are never read. Needs a "write and await response" function with
  a timeout that maps Result Codes to `ControlPointError`.
- `has_control` is never reset on disconnect, Reset (`0x01`), or Fitness Machine Status
  `0xFF` "Control Permission Lost" (§4.16.2.1, §4.17).

### Wrong status UUID (fix both lines together)

- `src-tauri/src/bluetooth/fms/uuids.rs:27`: `FMC_STATUS_UUID` is `0x2ad2` (Indoor Bike Data).
  Must be `0x2ADA`.
- `fitness_machine_service.rs:156`: `uuid != FMC_INDOOR_BIKE_DATA_UUID || uuid != FMC_STATUS_UUID`
  only works today because both UUIDs are equal. After the UUID fix it rejects every
  characteristic. Must be `&&`.

### Indoor Bike Data parsing

- `src-tauri/src/bluetooth/byte_utility.rs:23`: `get_as_u32` assembles 24-bit values
  big-endian. FTMS is little-endian (§1.7), so Total Distance is wrong.
- `byte_utility.rs:6`: `1 << pos % 7` maps bit 7 (Average Power) onto bit 0 (More Data). Use
  `1 << pos`.
- `src-tauri/src/bluetooth/fms/indoor_bike_data.rs`: only the first flags byte is read. Flags
  are u16, and bits 8–12 (energy, heart rate, MET, elapsed/remaining time) are ignored.
- `indoor_bike_data.rs:50`: Resistance Level is read as 1 byte. The GATT Specification
  Supplement defines s16, so Instantaneous/Average Power are read one byte off whenever a
  trainer includes resistance. Verify against captured bytes from a real trainer.
- `indoor_bike_data.rs:173`: speed `/ 100` truncates to whole km/h.
- No bounds checks: a short notification panics on `data[idx]`.
- Split records (More Data = 1, §4.19) are treated as full records, and missing fields become 0.

### Control point payloads

- `src-tauri/src/bluetooth/fms/control_point.rs:79` + `src-tauri/src/ride/ride_controller.rs:111,116`:
  Start/Resume (`0x07`) sends an extra parameter byte. The spec defines none. Remove
  `FMS_START_OP_CODE` / `FMS_RESUME_OP_CODE`.
- `control_point.rs:66`: Spin Down (`0x13`) is sent without its required u8 parameter
  (`0x01` Start / `0x02` Ignore).

### Discovery

- `fitness_machine_service.rs:39`: connects to every known peripheral to probe for FTMS. §3.1
  intends clients to filter on the advertised service data (Indoor Bike bit 5) before
  connecting.

## App / IPC

- **Workout commands not registered.** `parse_workout`, `start_workout`, `stop_workout`,
  `pause_workout` and `resume_workout` (`src-tauri/src/workout/commands.rs`) are missing from
  `generate_handler!` (`src-tauri/src/lib.rs:279`), and `WorkoutAppState` is never `manage`d.
  `src/workout/WorkoutSelection.tsx:32` calls `parse_workout`, so it fails at runtime.
- **State type mismatch.** `lib.rs` manages a plain `RideController`, but
  `workout/commands.rs` reads `State<Mutex<RideController>>`. This panics as soon as the workout
  commands are registered.
- `workout/commands.rs:82`: `Box::leak` of the `AppHandle` on every workout start.
- `lib.rs:57,63,69,83`: commands return `Result<(), ()>` and report failures as `Ok(())`, so the
  frontend never sees errors.
- `lib.rs:164`, `:249`: `panic!` if Bluetooth init fails, e.g. with no adapter.
  `lib.rs:259`: `emit(...).unwrap()` inside a spawned task.

## Frontend

- `src/device/DevicePage.tsx:56`: `listen(...)` is never unlistened, so listeners pile up on
  every mount (twice in StrictMode).
- `DevicePage.tsx:64`: list items have no `key`.
- Chakra UI v2 → v3 migration is unfinished. `package.json` and `main.tsx` are on v2, while
  `src/components/ui/` holds v3 snippets.
- `react-query` (v3) is still a dependency next to `@tanstack/react-query` (v5). Remove it.
