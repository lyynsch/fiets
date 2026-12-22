# Known issues

Bugs and spec deviations that are known but not fixed yet: where the code does something
wrong. What Fiets doesn't do (yet) is in [`LIMITATIONS.md`](LIMITATIONS.md). When you fix one,
add a test that pins the corrected behaviour where possible and delete the entry here in the
same commit.

What hasn't been tried on real hardware or against real services yet isn't listed here: that is
what `docs/HARDWARE_TEST.md` and `docs/SYNC_TEST_PLAN.md` check. Add an entry for what they find
broken.

## Bluetooth / FTMS

Spec references (§x.y) point to `docs/FTMS_v1.0.pdf`. Background is in
`.claude/rules/bluetooth.md`.

- **A Thinkrider trainer's Supported Resistance Level Range is 3 bytes.** It sends
  `[01, C8, 01]` (min 1, max 200, increment 1, a byte each) instead of three 16-bit values, so
  reading the range fails with a warning and a resistance trainer isn't released to its lowest
  level. ERG mode doesn't need it. Accepting the short form means guessing its units.
- **A connect that `shutdown` cancels may still complete in the OS.** `Trainer::shutdown`
  cancels the link supervisor, which drops a running `connect`. Dropping btleplug's connect
  future doesn't cancel the OS connect on every platform, and `disconnect()` returns early
  while the link is down. So the link can come up after the shutdown, with nothing owning it.
  `FitnessMachineService::connect` calls `disconnect()` after its own `CONNECT_TIMEOUT`, which
  should cancel the OS connect there.
- **A Garmin HRM-Pro+ is slow to connect and sends its heart rate only every 4 to 6 s after a
  reconnect.** About 10 s after connecting, the strap asks for a ~2 s connection interval,
  and BlueZ keeps it for the next connection. It goes back to 255 ms only once its
  notifications are on, so at 2 s, discovering its services takes about 37 s. Fiets now keeps
  such a link up instead of starting over (`try_connect_to_device` asks again for up to 60 s,
  `GattLink` keeps a link that is up when a connect times out), but the connect stays slow.
  Seen on the hardware test of 2026-12-08: the heart rate came every 4 to 6 s for two minutes
  after a reconnect. Linux has no API for an app to set the connection parameters.
- **While Bluetooth is off, the link supervisor keeps trying to reconnect.** Each attempt fails
  at once (`Input/output error`, logged at ERROR) until the backoff grows; it could wait for
  `Bluetooth is On` instead.

## Devices

- **A device whose id changes isn't found again at startup.** Reconnecting
  (`app/session/last_devices.rs`) looks for the remembered btleplug `PeripheralId`. A strap
  with a random address, or an Android id that changes, is never found: Fiets scans for 2
  minutes in vain and then shows it as not found, the same as a device that is switched off.
- **Windows reports a disabled radio as `unknown`.** btleplug maps `RadioState::Disabled`
  (switched off by firmware or a hardware switch) to `Unknown`, so the status shows
  `unknown` and commands try anyway. Telling it apart needs the `windows` crate's `Radio`
  API directly.

## Android

- **A failed btleplug call from `fiets-ftms` can end the app.** btleplug's Android backend
  leaves a failed call's Java exception pending, which ends the app at the thread's next call
  into Java. `DeviceContext` clears it (`cleared`); the calls `fiets-ftms` makes don't.

## Recording

- **A recording can miss measurements when the measurement broadcast lags.** The recorder
  reads the trainer's and the heart rate monitor's measurements from a broadcast
  (`MeasurementChannel`, 64 entries). It keeps receiving while the database is slow, so it
  only falls behind if its task gets no time for half a minute; then it logs "Missed N
  measurements" and those are lost.

## intervals.icu

- **`a_network_failure_tries_again_later_and_a_refusal_waits_for_the_rider` is flaky.** The
  upload test in `src-tauri/src/app/intervals/uploads.rs` failed once in a full
  `cargo test -p fiets` run (2026-12-05) and passed on every rerun, alone and in the suite.
  The cause isn't known yet.

## Syncing between devices

- **A copied database is only noticed once both copies have written.** The copy that finds a
  file under its id that it didn't write takes a new id; until then (or if the copy wrote
  nothing newer) the two may overwrite one file each.
- **A plan made on a device that stays offline for over an hour** may still get two
  intervals.icu events: another device creates it after `HOLD_BACK_MS`, and so does the first
  once it is back. The second event is pulled in as a second plan.
- **A plan's own workout from intervals.icu that a device removes once unused** is removed on
  every device, even where a ride still uses it: there the ride loses its workout's name.
- **A workout made from a built-in one and edited on a device still on v0.2.0** keeps its link
  to the built-in workout there: that version doesn't know the link, so its edit doesn't end
  it. Changing the workout's length on an updated device then replaces the edited blocks.
- **A built-in workout picked to ride without saving it, while a device still on v0.2.0
  syncs**, may be removed by that device before the ride starts (it doesn't know to keep an
  unused one a day), and the ride is then saved without its workout's name.
- **A file deleted or edited by hand in the storage** isn't noticed: a device that misses one of
  another's changes files waits for it until that device writes its next snapshot.
