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
- `fitness_machine_service.rs:165`: `uuid != FMC_INDOOR_BIKE_DATA_UUID || uuid != FMC_STATUS_UUID`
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

- **Ride data stream can't start.** `RideDataProvider::intialize` (`ride_data_provider.rs:62`)
  is never called, so `start_stream` always returns `NotInitialized`.
- **Base FTP is ignored.** `start_workout(base_ftp)` (`workout/commands.rs:69`) only logs it.
  `workout_controller.rs:99` scales every block by the hard-coded `DEFAULT_FTP` (180 W).
- `workout_parser.rs`: `ms_to_sec` actually converts seconds to milliseconds
  (`saturating_mul(1_000)`). The result is right, the name is backwards.
- `ride/ride_data.rs:35`: `RideData::from` drops the parsed `distance` (always 0) and sets
  `timestamp: 0`.

## Async runtime / lifecycle

Details and suggested fixes in `docs/ARCHITECTURE_REVIEW.md` §3.

- **A finished workout blocks the next one.** When the workout task ends
  (`workout_controller.rs:151`), `WorkoutAppState.controller` stays `Some` with state
  `Running`, so `start_workout`/`parse_workout` return `AlreadyRunning` until `stop_workout`.
  The UI is never told the workout ended.
- **Discovery rescans per event.** The `DEVICE_INFO` emitter (`lib.rs:201`) calls
  `get_fms_devices` (8 s sleep) for every FMS advertisement. It falls behind, and the
  `send().await`s back up into the central event loop (`device_context.rs:364`).
- **Indoor Bike Data task parses every notification.** `get_indoor_bike_data`
  (`fitness_machine_service.rs:340`) doesn't filter `notification.uuid`. Harmless while only
  IBD is subscribed, wrong as soon as the control point / status are (needed for the control
  point fixes above).
- **Replacing the trainer leaves the old one running.** `connect_to_device` clears
  `Slot<Trainer>` but doesn't stop a running workout (it keeps the old `Arc<RideController>`),
  cancel the old IBD stream, or disconnect the old peripheral.
- **Stream tasks see cancellation only on the next message**
  (`device_context.rs:329`, `fitness_machine_service.rs:334`). `FmsProvider`'s task
  (`fms_provider.rs:73`) only checks its token after the channel closes.
- **Inconsistent lock order in `FitnessMachineService`** (latent deadlock): `send_command`
  holds `has_control` (read) then locks `control_point`/`peripheral`; `request_control` holds
  those and then takes `has_control` (write). Masked today by `RideController`'s mutex.
- `DeviceContext` locks the adapter across `connect()` (`device_context.rs:242`) and
  `find_fitness_machine_service` across probing every peripheral (`fitness_machine_service.rs:57`).
  `start_scan`/`start_event_listener` use `try_lock` and fail spuriously while it's held.

## Frontend

- `src/device/DevicePage.tsx:66`: `listen(...)` is never unlistened, so listeners pile up on
  every mount (twice in StrictMode).
- `DevicePage.tsx:74`: list items have no `key`. Same in `workout/WorkoutBlocks.tsx:12`.
- `APP_ERROR` (`src-tauri/src/events.rs`) isn't listened to yet, so errors from background
  tasks (failed target power during a workout, Bluetooth unavailable at startup) only reach
  the log. Payload is an `AppError` (`src/errors.ts`).
