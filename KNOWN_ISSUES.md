# Known issues

Bugs and spec deviations that are known but not fixed yet. When you fix one, add a test that
pins the corrected behaviour where possible and delete the entry here in the same commit.

The entries that say "not verified" are checked by the hardware test script,
`docs/HARDWARE_TEST.md`.

Line numbers were accurate when the entry was written. Search for the quoted code if they
have drifted.

## Bluetooth / FTMS spec deviations

Spec references (§x.y) point to `docs/FTMS_v1.0.pdf`. Background is in
`.claude/rules/bluetooth.md`.

- **A Thinkrider trainer's Supported Resistance Level Range is 3 bytes.** It sends
  `[01, C8, 01]` (min 1, max 200, increment 1, a byte each) instead of three 16-bit values, so
  reading the range fails with a warning and a resistance trainer isn't released to its lowest
  level. ERG mode doesn't need it. Accepting the short form means guessing its units.
- **Not verified on a trainer.** The control point, status and Indoor Bike Data code follows the
  spec and is tested against byte fixtures and `fiets_ftms::testing::SimulatedTrainer`, but not
  against real hardware yet. Resistance Level is read as s16 per GSS. Check it against captured
  bytes from a trainer that sends it.
- **The speed, incline and cadence commands are never checked.** Fiets sends only power targets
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

## Android

- **Tried on one phone only (a Pixel 9a, 2026-12-05).** Working there: the permission dialog,
  scanning, connecting a trainer (a Thinkrider) and a heart rate monitor, Request Control and
  Indoor Bike Data. Not tried yet: a ride, the state following Bluetooth on/off, the page clear
  of the system bars and the keyboard, the token surviving a restart, signing in, and importing
  a `.zwo` from the file picker. How to look at the logs: "Debugging on Android" in
  `README.md`.
- **btleplug's Android backend needs working around.** Its `subscribe` writes the notification
  value to the CCCD even for a characteristic that only indicates, so `fiets-ftms`'s `gatt.rs`
  writes the indication value after it (without it the trainer never answered the control
  point). A failed call leaves its Java exception pending, which ends the app at the thread's
  next call into Java, so `DeviceContext` clears it (`cleared`); calls `fiets-ftms` makes don't,
  and a scan is only started while Bluetooth is on and allowed, as it throws otherwise.
- **The debug APK needs a JDK 21.** Gradle fails to configure `buildSrc` under JDK 25.
- **btleplug's Java half is compiled from the Cargo registry.** `app/build.gradle.kts` asks
  `cargo metadata` where btleplug and jni-utils are and adds their Java sources, so the Gradle
  build needs `cargo` on the PATH and the crates downloaded.
- **Nothing keeps a ride going in the background.** The screen stays on during a ride
  (`app/screen.rs`), but only while Fiets is in front: when the rider switches apps or locks
  the phone, Android may throttle or stop Fiets, as there is no foreground service.
- **The Android project is held at the Android Gradle Plugin 8.** Tauri CLI 2.13 generates it
  for AGP 9, which the Tauri 2.4-era plugins' Android libraries don't build with
  (`tauri-plugin-fs`: `targetSdk` in a library). Moving to AGP 9 means updating `tauri` and
  its plugins first.
- **The version is a placeholder.** Android refuses `0.0.0`, so `tauri.conf.json` says `0.0.1`
  until the first release picks one.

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
- **Android doesn't offer to turn Bluetooth on.** `BluetoothPlugin.kt` reports the state and
  asks for the permissions, but while Bluetooth is off the rider turns it on themselves
  (`BluetoothAdapter.ACTION_REQUEST_ENABLE` would ask).
- **Android asks for the permissions once per run.** `PlatformBluetooth::request_access` asks
  at the first setup only, so the retry every 15 s doesn't show the dialog again and again.
  After a denial the status is `unauthorized` until the rider allows Bluetooth in the system
  settings (followed on resume) or starts Fiets again; nothing in the UI asks again.
- **Windows reports a disabled radio as `unknown`.** btleplug maps `RadioState::Disabled`
  (switched off by firmware or a hardware switch) to `Unknown`, so the status shows
  `unknown` and commands try anyway. Telling it apart needs the `windows` crate's `Radio`
  API directly.
- **The refresh that catches a removed adapter isn't verified.** Besides its events, the
  state follower reads the state again every 15 s (`REFRESH_INTERVAL`), and a failed setup is
  tried again every 15 s (`session::set_up_bluetooth`). What BlueZ answers for an unplugged
  USB adapter (an error, which reads as `unknown`, or off) hasn't been checked, nor whether
  the adapter's event stream ends then.

## Discovery and connecting

- **How long a device may go unseen before it leaves the list isn't measured.** A device
  leaves the found list after `MAX_UNSEEN` (60 s, `app/device_list.rs`) of scanning without a
  sighting. A sighting is any advertising event btleplug reports (`sighting` in
  `bluetooth/device_context.rs`). On BlueZ, with duplicate data on, that's every advertisement
  that carries service or manufacturer data, but only an RSSI change of a few dBm for a device
  without either (from BlueZ's and btleplug's source, not verified). A heart rate strap that
  advertises only its service UUIDs and sits still might go unseen for a minute and drop out
  of the list until its signal changes. Watch for that, and for how quickly a switched-off
  trainer goes, on each platform. Each sighting is looked up (a D-Bus call on BlueZ) at most
  every 2 s per device (`SIGHTING_INTERVAL`), only while discovery runs.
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

## Workout files

- **.mrc, .erg and FIT workouts aren't tested against files from other apps.** The parsers
  (`crates/fiets-workout/src/erg.rs`, `fit_workout.rs`) follow the formats as documented (the
  FIT SDK profile's field numbers were checked against `fitparser`'s) and are tested with files
  written in the tests, which `fitparser` reads back for FIT. No file exported by TrainerRoad,
  Golden Cheetah, intervals.icu, Garmin Connect or TrainingPeaks has been imported yet.
- **FIT steps Fiets can't run fail the import.** A power zone target (Fiets doesn't know the
  rider's zones), a heart rate, speed, grade or resistance target, or a step that lasts until
  the lap button, a distance or a heart rate makes the whole file fail with a message naming
  the step. A power range is ridden at its middle. FIT has no ramps, so a ramp comes in as
  several steps.
- **An .erg without an FTP in its header is converted once.** Its watts become fractions of
  the profile's FTP at the import. Importing the same file after changing FTP finds the earlier
  import (same bytes) and keeps its fractions.

## Ride stats

- **Not compared with another tool.** `RideStats` (`crates/fiets-workout/src/stats.rs`) follows
  the usual definitions (normalized power: the fourth-power mean of the 30 s rolling average of
  1 s power; TSS: seconds × NP × IF / (FTP × 3600) × 100) and is unit-tested, but no ride was
  checked against what TrainingPeaks, intervals.icu or Golden Cheetah report for the same file.
  Those differ in how they fill gaps and treat zeros. Fiets holds a value for 3 s, bridges a gap
  of up to 30 s with a straight line (as intervals.icu does; Golden Cheetah bridges up to 90 s
  and fills longer gaps with zeros), leaves a longer gap out, and counts 0 W and 0 rpm in the
  averages, as TrainingPeaks and Golden Cheetah do. A long gap shortens the time TSS counts,
  so Fiets's TSS can be a little lower than a tool that zero-fills or bridges it.

## Database

Why it is built this way, and what it protects against: the Database section of
`docs/ARCHITECTURE.md`.

- **Recording is not verified with a trainer.** The recorder, `WorkoutJournal`, `Recovery` and
  the SIGKILL test (`crates/fiets-store/tests/kill.rs`) run against real SQLite, and the session
  tests against `FakePeripheral`, but no workout has been recorded from a real trainer and
  heart rate monitor yet. Check that the power, cadence, speed, distance and heart rate series
  fill as expected, and that a workout ended by closing the app is recovered on the next
  start.
- **A recording can miss its first measurements when the measurement broadcast lags.** The
  recorder reads the trainer's and the heart rate monitor's measurements from a broadcast
  (`MeasurementChannel`, 64 entries). It keeps receiving while the database is slow, so it
  only falls behind if its task gets no time for half a minute; then it logs "Missed N
  measurements" and those are lost.
- **The exit's fallback file isn't tried with the real app.** When the database doesn't take a
  record within 2 s of exiting, `session::shutdown` writes it beside the database
  (`fiets.db.unsaved/`); the next start imports it and tells the rider (a toast,
  `take_recovered_rides`). If even that write fails (the folder isn't writable, the disk is
  full), only the journal up to the last flush is left, which the next start recovers and
  tells the same way. The exit path is tested against `MemoryJournal` and the files against a
  temp dir, not by closing the real app while the database is down.

## Async / lifecycle

- **A connect that `shutdown` cancels may still complete in the OS.** `Trainer::shutdown`
  cancels the link supervisor, which drops a running `connect`. Dropping btleplug's connect
  future doesn't cancel the OS connect on every platform, and `disconnect()` returns early
  while the link is down. So the link can come up after the shutdown, with nothing owning it.
  `FitnessMachineService::connect` calls `disconnect()` after its own `CONNECT_TIMEOUT`, which
  should cancel the OS connect there. Neither case is verified on hardware.
- **The adapter's disconnect reports aren't verified on any platform.** The link supervisor
  acts on `DeviceDisconnected` (`DeviceContext::link_drops`) at once and resets the link even
  if it is back already, so a link that dropped and came back between two 2 s checks gets a
  new session, subscriptions and control. btleplug sends the event on BlueZ, CoreBluetooth and
  WinRT (from its source); whether it arrives for every drop, and before the link is back,
  is not checked. Where it doesn't, such a quick drop still goes unnoticed: Indoor Bike Data
  stops until the next link change, and the next command gets Control Not Permitted and
  requests control again. Tested against `FakeLink` and `FakePeripheral` only.
- **A connect that takes longer than the exit waits can leave its link up.** `session::shutdown`
  closes both device slots and waits up to 2 s (`CONNECTS_LIMIT`) for a connect in progress,
  which then shuts its device down (Reset for a trainer) instead of setting it. One that takes
  longer is still running when the exit hook's 3 s end the process, and the OS drops the link
  then. A trainer only gets a target after setup, so it isn't left in ERG.

## intervals.icu

- **Not verified against intervals.icu.** The client (`crates/fiets-intervals/src/client.rs`)
  follows the OpenAPI spec at `https://intervals.icu/api/v1/docs` and the forum's API and OAuth
  threads, and is tested against JSON samples and `FakeIntervals`, but no call has reached the
  real service. Check, with a real account: the token exchange (`/api/oauth/token` with
  `code_verifier` and no secret), that listing events with `ext=zwo` carries
  `workout_file_base64` (on the event or in its `workout`; else each workout is downloaded on
  its own, one call each), the upload response's activity id, that `paired_event_id` marks the
  plan done, and that `PUT` of an event changes only the fields sent.
- **Fiets has no OAuth client id yet.** Apply at `https://intervals.icu/oauth/apply` with the
  redirect URI `http://127.0.0.1/intervals/callback` (the forum says the port of a 127.0.0.1
  redirect is ignored, so the listener takes any free one; not verified), and build with
  `FIETS_INTERVALS_CLIENT_ID`. Until intervals.icu approves the app, signing in fails. An app
  starts at 100 API calls a day per rider: a sync is one call, plus one per change.
- **The keychain isn't there everywhere.** On Linux the token needs a Secret Service (GNOME
  Keyring, KWallet); without one, connecting fails with the keychain's error.
- **Signing in on Android goes through 127.0.0.1 too.** The browser comes back to the same
  loopback listener as on desktop. Android may freeze Fiets while the browser is in front; the
  browser's request then waits until the rider switches back to Fiets, which answers it and
  finishes signing in. A deep link (`tauri-plugin-deep-link`) would bring Fiets forward by
  itself, but its redirect URI has to be registered with intervals.icu beside the 127.0.0.1 one.
- **A plan's workout changed in Fiets outside the synced days isn't pushed.** The sync looks at
  plans from two weeks back to half a year ahead, plus those linked to listed events or moved.
  A library edit of a workout planned further away reaches intervals.icu once the plan comes
  into that range.
- **An event changed from a ride to another sport deletes its plan in Fiets,** as Fiets can't run
  it any more. A ride already done for it stays.
- **Plans from intervals.icu can't be saved to the library,** nor edited in the editor: their
  workout is the plan's own copy.
- **`a_network_failure_tries_again_later_and_a_refusal_waits_for_the_rider` is flaky.** The
  upload test in `src-tauri/src/app/intervals/uploads.rs` failed once in a full
  `cargo test -p fiets` run (2026-12-05) and passed on every rerun, alone and in the suite.
  The cause isn't known yet.
