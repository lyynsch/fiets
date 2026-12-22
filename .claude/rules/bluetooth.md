---
paths:
  - "src-tauri/src/bluetooth/**/*.rs"
  - "src-tauri/src/ride/**/*.rs"
  - "crates/fiets-ftms/**/*.rs"
---

# Bluetooth / Fitness Machine Service (FTMS) guideline

Fiets is an FTMS **Client**: the trainer is the **Server**. The normative source is the FTMS v1.0
spec in `docs/FTMS_v1.0.pdf`; section references below are written **§x.y**. That PDF does
*not* define field data types, resolutions or UUIDs: it defers them to the Bluetooth SIG Assigned
Numbers / GATT Specification Supplement. Values from there are marked **[GSS]**. They aren't in
the repo, so check them against a real trainer's bytes when in doubt.

## Golden rules

1. **Everything is little-endian** (§1.7, §3.2). Always use `from_le_bytes` / `to_le_bytes`.
   That includes 24-bit fields: `b0 | b1 << 8 | b2 << 16`.
2. **Field offsets depend on flags.** A field is present only if its flag bit says so, and every
   later field shifts. Never hard-code offsets. Compute them from the flags and the field sizes.
3. **Bounds-check before indexing.** A notification may be shorter than the flags claim (buggy
   firmware, split records). Return an error / `None` rather than panicking on `data[i]`.
4. **A control point write is not done until the 0x80 response indication arrives.** The GATT
   Write Response only means "procedure started" (§4.16.4). Success is the indicated Result Code.
5. **Request control before any other control point op**, and treat control as lost on
   disconnect, after Reset, or on Fitness Machine Status `0xFF` (§4.16.2.1).
6. **One control point procedure at a time.** Writing while one is pending gets ATT error
   "Procedure Already In Progress" (§4.16.3). Serialize writes and wait for the indication.
7. **Check the Feature characteristic** (§4.3) before using an optional op code or field, and
   read the Supported *X* Range characteristic before sending targets (clamp to min/max/increment).
8. Keep protocol constants in `uuids.rs` / `control_point.rs`, byte helpers in
   `byte_utility.rs` (all in `crates/fiets-ftms/src/`), and **unit-test every parser and payload builder** with literal byte arrays.

## UUIDs [GSS]

| Name | UUID | Properties (§4 Table 4.1) |
|---|---|---|
| Fitness Machine Service | `0x1826` | (primary service) |
| Fitness Machine Feature | `0x2ACC` | Read (M) |
| Indoor Bike Data | `0x2AD2` | Notify (O) |
| Training Status | `0x2AD3` | Read, Notify (O) |
| Supported Speed Range | `0x2AD4` | Read (if speed target supported) |
| Supported Inclination Range | `0x2AD5` | Read (if inclination target supported) |
| Supported Resistance Level Range | `0x2AD6` | Read (if resistance target supported) |
| Supported Heart Rate Range | `0x2AD7` | Read (if HR target supported) |
| Supported Power Range | `0x2AD8` | Read (if power target supported) |
| Fitness Machine Control Point | `0x2AD9` | **Write, Indicate** (O), requires **encryption** |
| Fitness Machine Status | `0x2ADA` | Notify (M if control point exists) |

(Treadmill `0x2ACD`, Cross Trainer `0x2ACE`, Step Climber `0x2ACF`, Stair Climber `0x2AD0` and Rower
`0x2AD1` exist too, but Fiets only handles indoor bikes.)

The control point requires an encrypted link, so the OS may need to pair/bond with the trainer.

## Discovery / advertising (§3.1)

FTMS servers advertise a **Service Data AD** entry for UUID `0x1826`:

| Field | Type | Meaning |
|---|---|---|
| Flags | u8 | bit 0 = Fitness Machine Available |
| Fitness Machine Type | u16 | bit 0 Treadmill, 1 Cross Trainer, 2 Step Climber, 3 Stair Climber, 4 Rower, **5 Indoor Bike** |

The spec's intent is to filter on this *before* connecting. Prefer filtering scan results by
service UUID + Indoor Bike bit over connecting to every peripheral to probe its services.

## Fitness Machine Feature (§4.3), Read, 8 bytes

`[0..4]` Fitness Machine Features (u32), `[4..8]` Target Setting Features (u32).

Machine features (bits relevant to bikes): 0 Avg Speed, 1 Cadence, 2 Total Distance,
7 Resistance Level, 9 Expended Energy, 10 Heart Rate, 11 MET, 12 Elapsed Time,
13 Remaining Time, 14 Power Measurement.

Target setting features: 0 Speed, 1 Inclination, 2 Resistance, **3 Power**, 4 Heart Rate,
5 Expended Energy, 8 Distance, 9 Training Time, **13 Indoor Bike Simulation**, 14 Wheel
Circumference, 15 Spin Down, 16 Targeted Cadence.

## Indoor Bike Data (§4.9), Notify, ~1 Hz

Layout: `Flags (u16)` followed by the present fields **in the order below**.

| Flag bit | Field | Type [GSS] | Unit / resolution [GSS] |
|---|---|---|---|
| 0 **More Data** (inverted) | Instantaneous Speed: present when bit = **0** | u16 | 0.01 km/h |
| 1 | Average Speed | u16 | 0.01 km/h |
| 2 | Instantaneous Cadence | u16 | 0.5 rpm |
| 3 | Average Cadence | u16 | 0.5 rpm |
| 4 | Total Distance | **u24** | 1 m |
| 5 | Resistance Level | **s16** | unitless, 1 |
| 6 | Instantaneous Power | s16 | 1 W |
| 7 | Average Power | s16 | 1 W |
| 8 | Expended Energy: Total (u16), per Hour (u16), per Minute (u8) | 5 bytes total | kcal |
| 9 | Heart Rate | u8 | bpm |
| 10 | Metabolic Equivalent | u8 | 0.1 |
| 11 | Elapsed Time | u16 | 1 s |
| 12 | Remaining Time | u16 | 1 s |

- Bits 8–15 live in the **second** flags byte. Read flags as `u16::from_le_bytes([d[0], d[1]])`.
- Bit 2 erratum: Table 4.10 in the PDF says "0 = Instantaneous Cadence present". That
  contradicts every other bit and GSS. Treat **1 = present** like the other bits.
- Sentinels "data not available": `0xFFFF` for Total Energy / Energy per Hour, `0xFF` for Energy
  per Minute (§4.9.1.10–12). Map them to `None`.
- **Split records** (§4.1, §4.19): if a record exceeds the ATT MTU it is sent in several
  notifications. All but the last have More Data = 1 (and therefore no Instantaneous Speed). The
  last has More Data = 0. Merge fields across notifications until More Data = 0. Don't treat
  each notification as a full record or default missing fields to 0.
- Convert resolutions with floats (`raw as f32 * 0.01`) or keep raw units end-to-end. Integer
  division (`raw / 100`) throws precision away.

## Training Status (§4.10), Read/Notify

`Flags (u8)` (bit 0 string present, bit 1 extended string → use Read Long), `Status (u8)`, then an
optional UTF-8 string. Status values: 0x01 Idle, 0x02 Warming Up, 0x03 Low Intensity Interval,
0x04 High Intensity Interval, 0x05 Recovery, 0x0B Cool Down, 0x0C Watt Control,
0x0D Manual Mode, 0x0E Pre-Workout, 0x0F Post-Workout (full list: Table 4.13).

## Supported ranges [GSS]

Each is `min, max, minimum increment`:

| Characteristic | Types | Unit |
|---|---|---|
| Power Range `0x2AD8` | s16, s16, u16 | 1 W |
| Resistance Range `0x2AD6` | s16, s16, u16 | 0.1 |
| Inclination Range `0x2AD5` | s16, s16, u16 | 0.1 % |
| Speed Range `0x2AD4` | u16, u16, u16 | 0.01 km/h |
| Heart Rate Range `0x2AD7` | u8, u8, u8 | bpm |

Min/max for power are the device's extremes, independent of current speed (§4.14).

## Fitness Machine Control Point (§4.16)

### Required setup sequence

1. Subscribe to **indications** on `0x2AD9` (write the CCCD). Without it, every write fails with
   ATT error "CCCD Improperly Configured" (§4.16.3).
2. Subscribe to notifications on Fitness Machine Status `0x2ADA`.
3. Write `[0x00]` (Request Control) and wait for indication `[0x80, 0x00, 0x01]`.
4. Optionally `[0x07]` Start/Resume.
5. Send targets, waiting for each response indication before the next write.

### Write format

`Op Code (u8)` + `Parameter` (0–18 bytes, little-endian). Write type: **with response**.

| Op | Procedure | Parameter | Notes |
|---|---|---|---|
| `0x00` | Request Control | none | M |
| `0x01` | Reset | none | M. Resets targets/time and **revokes control** |
| `0x02` | Set Target Speed | u16, 0.01 km/h | |
| `0x03` | Set Target Inclination | s16, 0.1 % | |
| `0x04` | Set Target Resistance Level | u8, 0.1 | |
| `0x05` | **Set Target Power** | **s16, 1 W** | ERG mode, Fiets's main use |
| `0x06` | Set Target Heart Rate | u8, 1 bpm | |
| `0x07` | Start or Resume | **none** | M |
| `0x08` | Stop or Pause | u8: `0x01` Stop, `0x02` Pause | M |
| `0x09` | Set Targeted Expended Energy | u16, kcal | |
| `0x0C` | Set Targeted Distance | u24, 1 m | |
| `0x0D` | Set Targeted Training Time | u16, 1 s | |
| `0x11` | Set Indoor Bike Simulation Parameters | see below | SIM mode |
| `0x12` | Set Wheel Circumference | u16, 0.1 mm | |
| `0x13` | Spin Down Control | u8: `0x01` Start, `0x02` Ignore | success response carries extra data |
| `0x14` | Set Targeted Cadence | u16, 0.5 rpm | |
| `0x80` | Response Code | (server → client only) | |

(`0x0A` steps, `0x0B` strides and `0x0E`–`0x10` heart-rate-zone arrays don't apply to bikes.)

**Simulation parameters** (`0x11`, §4.16.2.18), 6 bytes:
wind speed s16 (0.001 m/s), grade s16 (0.01 %), Crr u8 (0.0001), Cw u8 (0.01 kg/m).

### Response indication (§4.16.2.22)

`[0x80, request_op_code, result_code, ...response_parameter]`

| Result | Meaning |
|---|---|
| `0x01` | Success |
| `0x02` | Op Code not supported |
| `0x03` | Invalid Parameter (bad format or **out of supported range**) |
| `0x04` | Operation Failed (e.g. Start while already started, Stop while stopped) |
| `0x05` | Control Not Permitted (request control first, or another client has it) |

Spin Down success adds `target speed low (u16, 0.01 km/h)`, `target speed high (u16)`.

Implementation pattern: one async "send and await response" function that holds a lock across
write + wait, matches `request_op_code` to what was sent, applies a timeout, and maps the
result code to a `ControlPointError` variant. Callers never treat a plain write `Ok` as success.

A new op that contradicts a running one (e.g. target speed during spin down) aborts the previous
one (§4.16.2.22). Don't assume both stay active.

## Fitness Machine Status (§4.17), Notify

`Op Code (u8)` + parameter. Server → client notifications of state changes made by the user,
the safety key, or other clients:

| Op | Meaning | Parameter |
|---|---|---|
| `0x01` | Reset | none |
| `0x02` | Stopped/Paused by user | u8 (`0x01` stop / `0x02` pause) |
| `0x03` | Stopped by safety key | none |
| `0x04` | Started/Resumed by user | none |
| `0x05` / `0x06` / `0x07` / `0x08` | Target speed / incline / resistance / **power** changed | same types as the control point op |
| `0x12` | Simulation parameters changed | 6-byte array |
| `0x14` | Spin Down status | u8: 1 requested, 2 success, 3 error, 4 stop pedaling |
| `0x15` | Targeted cadence changed | u16, 0.5 rpm |
| `0xFF` | **Control Permission Lost** | none: clear `has_control`, re-request before next op |

## Time-sensitive data (§4.18)

Indoor Bike Data, Training Status and Machine Status aren't buffered by the server. After
reconnecting, expect gaps. Drop a partially received split record on link loss.

## Heart Rate Service (HRS 1.0) [GSS]

Fiets is an HRS **Client** for a heart rate monitor, beside the trainer. The HRS spec and GSS
aren't in the repo either.

| Name | UUID | Properties |
|---|---|---|
| Heart Rate Service | `0x180D` | (primary service). A heart rate sensor should advertise it (HRP §3.1.1), which is how discovery finds it |
| Heart Rate Measurement | `0x2A37` | **Notify** (M). The only characteristic Fiets uses |
| Body Sensor Location | `0x2A38` | Read (O), unused |
| Heart Rate Control Point | `0x2A39` | Write (O, resets Energy Expended), unused |

**Heart Rate Measurement** layout: `Flags (u8)` followed by the present fields in this order:

| Flag bit | Meaning |
|---|---|
| 0 | Heart Rate Value format: 0 = **u8**, 1 = **u16** (bpm) |
| 1–2 | Sensor Contact: bit 2 = supported, bit 1 = detected (`0b10` no contact, `0b11` contact, `0b0x` not supported) |
| 3 | Energy Expended present: u16, kJ |
| 4 | RR-Intervals present: the rest of the value, u16 each, 1/1024 s, oldest first (one or more) |

- Little-endian, like FTMS.
- Straps without skin contact often send 0 bpm or the last value with contact = `0b10`. Fiets
  reports no heart rate then (`HeartRateMeasurement::current_heart_rate`).
- Subscriptions don't survive the link (the CCCD resets for an unbonded device), so subscribe
  again on every new link.

## Where this lives in the code

The protocol is the `fiets-ftms` crate (`crates/fiets-ftms/src/`, Tauri-free). Discovery
(`src-tauri/src/bluetooth/discovery.rs`) and the app's devices in `src-tauri/src/ride/` use it:
the `Trainer` (`RideDataProvider`, `RideController`, `TargetWriter`) and the `HeartRateMonitor`.

- Control point: `ControlPointCommand` (typed parameters, `to_payload`) and response parsing in
  `control_point.rs`. `ControlPointClient` (`control_point_client.rs`) implements the
  "send and await response" pattern and tracks control. `FitnessMachineService` wires it to BLE
  (`BleControlPoint`) and routes indications/status to it.
- Feature, Supported Power Range and Supported Resistance Level Range: parsed in
  `feature.rs`, read by `RideController` on `initialize` (`TargetLimits`), which clamps power
  targets to the power range and picks how to release a target (flat road, lowest
  resistance level or minimum power, in that order). A workout's resistance is a share of the
  settable range (`SupportedResistanceRange::level_at`), never sent without a range.
- Heart Rate Service: `heart_rate.rs` (measurement parser) and `heart_rate_service.rs`
  (`HeartRateService`: subscribes on every link and publishes measurements). The app's
  `HeartRateMonitor` (`src-tauri/src/ride/`) uses it.
- Both services sit on a `GattLink` (`gatt_link.rs`): connecting and disconnecting, one
  notification session per link, the link's subscriptions, `is_link_up`, and the `Link` for
  the link supervisor. A service only supplies a `SessionHandler` (what to subscribe to on
  every link, where notifications go, what to forget when the link is lost). Put a new GATT
  service on it instead of copying the link handling.
- Tests: `testing.rs::SimulatedTrainer` is a spec-checking control point server behind the
  `ControlPointTransport` trait. Test new control point behaviour against it.
  `FitnessMachineService<FakePeripheral>` (also `testing.rs`) tests the GATT side: subscribing,
  notification routing, link loss and reconnects. Other crates' tests get both through the
  `testing` feature.

## Known deviations in the current code

- **The speed, incline and cadence commands are never checked.** Fiets sends only power
  targets (checked against Feature `0x2ACC` and clamped to the Supported Power Range) and, to
  release a target, a flat road in simulation mode, else the lowest level of the Supported
  Resistance Level Range (`0x2AD6`), else the minimum of the Supported Power Range
  (`release_command` in `src-tauri/src/ride/ride_controller.rs`). `ControlPointCommand` can also build Set Target Speed,
  Incline and Cadence, which nothing sends; whoever uses one first has to check Feature and
  read its Supported Range (golden rule 7). A flat road is sent unchecked while the features
  are unknown, since practically every FTMS smart trainer supports it.

Bugs and deviations seen on real trainers are listed in `KNOWN_ISSUES.md` under "Bluetooth /
FTMS". Check that list before changing BLE code, and update it when you fix or find one.
