# Known issues

Bugs and spec deviations that are known but not fixed yet. When you fix one, add a test that
pins the corrected behaviour where possible and delete the entry here in the same commit.

Line numbers were accurate when the entry was written. Search for the quoted code if they
have drifted.

## Bluetooth / FTMS spec deviations

Spec references (§x.y) point to `docs/FTMS_v1.0.pdf`. Background is in
`.claude/rules/bluetooth.md`.

- **Not verified on a trainer.** The control point, status and Indoor Bike Data code follows the
  spec and is tested against byte fixtures and `fliets_ftms::testing::SimulatedTrainer`, but not
  against real hardware yet. Resistance Level is read as s16 per GSS. Check it against captured
  bytes from a trainer that sends it.
- **The speed, incline and cadence commands are never checked.** Fliets sends only power targets
  (checked against Feature `0x2ACC` and clamped to the Supported Power Range) and, to release
  a target, a flat road in simulation mode or the lowest level of the Supported Resistance
  Level Range (`0x2AD6`). `ControlPointCommand` can also build Set Target Speed, Incline and
  Cadence, which nothing sends; whoever uses one first has to check Feature and read its
  Supported Range (golden rule 7). A flat road is sent unchecked while the features are
  unknown, since practically every FTMS smart trainer supports it.

## Heart rate monitor

- **Not verified on a heart rate monitor.** The measurement parser follows GSS and is tested
  against byte fixtures, `HeartRateService` against `FakePeripheral`, but nothing ran on a real
  strap yet. Check that discovery lists it (it must advertise `0x180D`, which the Heart Rate
  Profile only recommends), that `heart_rate` arrives about once a second, that it comes back
  after walking out of range, and how a strap without skin contact reports itself.
- **A trainer that also advertises the Heart Rate Service can't be the heart rate monitor.**
  Discovery lists it only as a trainer, and `connect_to_heart_rate_monitor` refuses the
  trainer's device (`deviceInUse`), as `connect_to_device` refuses the monitor's, so neither
  link drops. Using one peripheral as both would need two `GattLink`s on it, and a device with
  both kinds in the IPC and the UI.

## Bluetooth status

- **Not verified on any platform.** The status (`bluetooth/adapter_state.rs`,
  `DeviceContext::watch_adapter_state`) is unit-tested against scripted states only. Check
  on Linux with `bluetoothctl power off`/`on` and `rfkill block bluetooth`: the
  `bluetooth_status` event, `bluetoothOff` from the commands, and that discovery finds
  devices again after Bluetooth comes back on. That restart calls `start_scan` again; if
  BlueZ kept the discovery session, it answers "already in progress", which is logged as a
  warning and is harmless. The macOS permission check (`unknown_status`, behind
  `cfg(target_vendor = "apple")`) has never been compiled: CI doesn't exist and development
  is on Linux. Build it on a Mac before relying on it.
- **Android never reports the state.** btleplug's droidplug `adapter_state()` always returns
  `Unknown` and sends no `StateUpdate`, so the status stays `unknown` and commands aren't
  stopped while Bluetooth is off. The planned fix, with the mobile work: a Kotlin Tauri plugin
  that reads `BluetoothAdapter` state, listens for `ACTION_STATE_CHANGED`, and also handles
  the runtime permissions (`unauthorized`) and the "turn on Bluetooth" request.
- **Windows reports a disabled radio as `unknown`.** btleplug maps `RadioState::Disabled`
  (switched off by firmware or a hardware switch) to `Unknown`, so the status shows
  `unknown` and commands try anyway. Telling it apart needs the `windows` crate's `Radio`
  API directly.
- **The refresh that catches a removed adapter isn't verified.** Besides its events, the
  state follower reads the state again every 15 s (`REFRESH_INTERVAL`), and a failed setup is
  tried again every 15 s (`session::set_up_bluetooth`). What BlueZ answers for an unplugged
  USB adapter (an error, which reads as `unknown`, or off) hasn't been checked, nor whether
  the adapter's event stream ends then.
- **The state follower costs a D-Bus call per BlueZ device event.** It has its own
  `central.events()` stream, and btleplug's BlueZ stream looks up the device for every
  device event (advertisements, RSSI), even those the follower drops. While scanning, that
  doubles those lookups. Folding the follower into the central event loop would avoid it,
  but that loop only runs during discovery.

## Discovery and connecting

- **Discovered devices are never removed from the list.** The DEVICES_UPDATED emitter's
  `DeviceList` (`follow_devices`, `app/emitters.rs`) only adds and updates devices, also across
  a stop and restart of discovery. A trainer that was switched off stays listed, and connecting
  to it runs into the connect timeout. What btleplug 0.11 reports (from its source, not
  verified on hardware): BlueZ's `events()` starts with a `DeviceDiscovered` for every device
  BlueZ has cached, in range or not. Later sightings come only as `DeviceUpdated` (an RSSI
  change; CoreBluetooth sends it on rediscovery too), which `discovered_device` ignores. No
  event says a device is gone. A fix would mark a device seen on `DeviceUpdated` and drop it
  after some time without a sighting, but not the connected trainer, which stops advertising.
  How often each platform reports a sighting decides that time, and needs a trainer to measure.
- **Reconnecting at startup is not verified on any device.** The flow
  (`app/session/last_devices.rs`) is tested against `FakeConnector` only. It finds the
  remembered device by its btleplug `PeripheralId`: BlueZ's (the address) should survive a
  restart, CoreBluetooth's UUID is kept per Mac, and whether a device the adapter hasn't seen
  advertising since the start is found within the scan is not checked. A device id that
  changes (a strap with a random address, an Android id) is never found, and the app scans
  for 2 minutes in vain. The device page shows it as looking for the trainer "from last time",
  and then as not found, the same as a device that is switched off.

## Frontend

- **The ride screen hasn't been used on a ride yet.** `src/workout/ride/` was checked against a
  mocked backend in a browser only. Still to try on the bike: whether the values read well from
  the saddle, whether the power tile's colors feel right (`powerDeviation`: within 5 % / 10 %,
  nothing judged for 5 s after a target change) and whether the intensity follows taps quickly
  enough (`intensitySender`: sent after 400 ms without a tap, at least once a second).

## Ride stats

- **Not compared with another tool.** `RideStats` (`crates/fliets-workout/src/stats.rs`) follows
  the usual definitions (normalized power: the fourth-power mean of the 30 s rolling average of
  1 s power; TSS: seconds × NP × IF / (FTP × 3600) × 100) and is unit-tested, but no ride was
  checked against what TrainingPeaks, intervals.icu or Golden Cheetah report for the same file.
  Those differ in how they fill gaps and treat zeros. Fliets holds a value for 3 s, bridges a gap
  of up to 30 s with a straight line (as intervals.icu does; Golden Cheetah bridges up to 90 s
  and fills longer gaps with zeros), leaves a longer gap out, and counts 0 W and 0 rpm in the
  averages, as TrainingPeaks and Golden Cheetah do. A long gap shortens the time TSS counts,
  so Fliets's TSS can be a little lower than a tool that zero-fills or bridges it.

## Database

Why it is built this way, and what it protects against: the Database section of
`docs/ARCHITECTURE.md`.

- **Recording is not verified with a trainer.** The recorder, `WorkoutJournal`, `Recovery` and
  the SIGKILL test (`crates/fliets-store/tests/kill.rs`) run against real SQLite, and the session
  tests against `FakePeripheral`, but no workout has been recorded from a real trainer and
  heart rate monitor yet. Check that the power, cadence, speed, distance and heart rate series
  fill as expected, and that a workout ended by closing the app is recovered on the next
  start.
- **A recording can miss its first measurements when the measurement broadcast lags.** The
  recorder reads the trainer's and the heart rate monitor's measurements from a broadcast
  (`MeasurementChannel`, 64 entries). It keeps receiving while the database is slow, so it
  only falls behind if its task gets no time for half a minute; then it logs "Missed N
  measurements" and those are lost.
- **The fallback file at exit is only logged.** When the database doesn't take a record within
  2 s of exiting, `session::shutdown` writes it beside the database (`fliets.db.unsaved/`) and
  logs a warning; the app is closing, so nobody sees it. If even that write fails (the folder
  isn't writable, the disk is full), only the journal up to the last flush is left. The exit
  path is tested against `MemoryJournal` and the files against a temp dir, not by closing the
  real app while the database is down.
- **A recording in progress when the file is set aside reaches the database only at exit.**
  A job that finds the file damaged sets it aside and the next job starts a new database, but
  the recording's row went with the old file. The recorder's appends and its finish then fail
  with `RecordingNotFound` (not transient, so it calls every 60 s) and the record stays in
  memory; at exit it goes to the fallback file, which the next start imports. `finish` could
  insert the row itself, but that changes the `RecordingJournal` contract `MemoryJournal`
  shares. Found by reading the code.

## Async / lifecycle

- **A connect that `shutdown` cancels may still complete in the OS.** `Trainer::shutdown`
  cancels the link supervisor, which drops a running `connect`. Dropping btleplug's connect
  future doesn't cancel the OS connect on every platform, and `disconnect()` returns early
  while the link is down. So the link can come up after the shutdown, with nothing owning it.
  `FitnessMachineService::connect` calls `disconnect()` after its own `CONNECT_TIMEOUT`, which
  should cancel the OS connect there. Neither case is verified on hardware.
- **A link that drops and comes back within one supervisor check can go unnoticed.** The
  supervisor polls `is_connected` every 2 s. If btleplug's notification stream doesn't end on
  link loss (it doesn't on every platform), the session survives, and a link the OS restores
  before the next check is taken for the old one. Subscriptions and control are then stale:
  Indoor Bike Data stops until the next link change, and the next command gets Control Not
  Permitted and requests control again. The adapter's `DeviceDisconnected`/`DeviceConnected`
  events (central event loop, task 5) would catch it.
- **A connect that takes longer than the exit waits can leave its link up.** `session::shutdown`
  closes both device slots and waits up to 2 s (`CONNECTS_LIMIT`) for a connect in progress,
  which then shuts its device down (Reset for a trainer) instead of setting it. One that takes
  longer is still running when the exit hook's 3 s end the process, and the OS drops the link
  then. A trainer only gets a target after setup, so it isn't left in ERG.

## intervals.icu

- **Not verified against intervals.icu.** The client (`crates/fliets-intervals/src/client.rs`)
  follows the OpenAPI spec at `https://intervals.icu/api/v1/docs` and the forum's API and OAuth
  threads, and is tested against JSON samples and `FakeIntervals`, but no call has reached the
  real service. Check, with a real account: the token exchange (`/api/oauth/token` with
  `code_verifier` and no secret), that listing events with `ext=zwo` carries
  `workout_file_base64` (on the event or in its `workout`; else each workout is downloaded on
  its own, one call each), the upload response's activity id, that `paired_event_id` marks the
  plan done, and that `PUT` of an event changes only the fields sent.
- **Fliets has no OAuth client id yet.** Apply at `https://intervals.icu/oauth/apply` with the
  redirect URI `http://127.0.0.1/intervals/callback` (the forum says the port of a 127.0.0.1
  redirect is ignored, so the listener takes any free one; not verified), and build with
  `FLIETS_INTERVALS_CLIENT_ID`. Until intervals.icu approves the app, signing in fails. An app
  starts at 100 API calls a day per rider: a sync is one call, plus one per change.
- **The keychain isn't there everywhere.** On Linux the token needs a Secret Service (GNOME
  Keyring, KWallet); without one, connecting fails with the keychain's error. The `keyring`
  crate has no Android backend, which the mobile work has to add.
- **A plan's workout changed in Fliets outside the synced days isn't pushed.** The sync looks at
  plans from two weeks back to half a year ahead, plus those linked to listed events or moved.
  A library edit of a workout planned further away reaches intervals.icu once the plan comes
  into that range.
- **An event changed from a ride to another sport deletes its plan in Fliets,** as Fliets can't run
  it any more. A ride already done for it stays.
- **Plans from intervals.icu can't be saved to the library,** nor edited in the editor: their
  workout is the plan's own copy.

