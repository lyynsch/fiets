# Known issues

Bugs, spec deviations and limitations that are known but not fixed yet. When you fix one, add a
test that pins the corrected behaviour where possible and delete the entry here in the same
commit.

What hasn't been tried on real hardware or against real services yet isn't listed here: that is
what `docs/HARDWARE_TEST.md` checks. Add an entry for what it finds broken.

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

## Devices

- **A trainer that also advertises the Heart Rate Service can't be the heart rate monitor.**
  Discovery lists it only as a trainer, and `connect_to_heart_rate_monitor` refuses the
  trainer's device (`deviceInUse`), as `connect_to_device` refuses the monitor's, so neither
  link drops. Using one peripheral as both would need two `GattLink`s on it, and a device with
  both kinds in the IPC and the UI.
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
- **Nothing keeps a ride going in the background.** The screen stays on during a ride
  (`app/screen.rs`), but only while Fiets is in front: when the rider switches apps or locks
  the phone, Android may throttle or stop Fiets, as there is no foreground service.
- **Android doesn't offer to turn Bluetooth on.** `BluetoothPlugin.kt` reports the state and
  asks for the permissions, but while Bluetooth is off the rider turns it on themselves
  (`BluetoothAdapter.ACTION_REQUEST_ENABLE` would ask).
- **Android asks for the permissions once per run.** `PlatformBluetooth::request_access` asks
  at the first setup only, so the retry every 15 s doesn't show the dialog again and again.
  After a denial the status is `unauthorized` until the rider allows Bluetooth in the system
  settings (followed on resume) or starts Fiets again; nothing in the UI asks again.
- **Signing in to intervals.icu needs switching back to Fiets.** The browser comes back to the
  same 127.0.0.1 listener as on desktop. Android may freeze Fiets while the browser is in
  front; the browser's request then waits until the rider switches back to Fiets, which
  answers it and finishes signing in. A deep link (`tauri-plugin-deep-link`) would bring Fiets
  forward by itself, but its redirect URI has to be registered with intervals.icu beside the
  127.0.0.1 one.

## Workout files

- **FIT steps Fiets can't run fail the import.** A power zone target (Fiets doesn't know the
  rider's zones), a heart rate, speed, grade or resistance target, or a step that lasts until
  the lap button, a distance or a heart rate makes the whole file fail with a message naming
  the step.
- **An .erg without an FTP in its header is converted once.** Its watts become fractions of
  the profile's FTP at the import. Importing the same file after changing FTP finds the earlier
  import (same bytes) and keeps its fractions.

## Recording

- **A recording can miss measurements when the measurement broadcast lags.** The recorder
  reads the trainer's and the heart rate monitor's measurements from a broadcast
  (`MeasurementChannel`, 64 entries). It keeps receiving while the database is slow, so it
  only falls behind if its task gets no time for half a minute; then it logs "Missed N
  measurements" and those are lost.

## intervals.icu

- **Signing in needs port 41827.** The redirect URI registered with intervals.icu is
  `http://127.0.0.1:41827/intervals/callback`, and intervals.icu compares the port, so the
  listener can't take another one: signing in fails while something else holds it.
- **The keychain isn't there everywhere.** On Linux the token needs a Secret Service (GNOME
  Keyring, KWallet); without one, connecting fails with the keychain's error.
- **A plan's workout changed in Fiets outside the synced days isn't pushed.** The sync looks at
  plans from two weeks back to half a year ahead, plus those linked to listed events or moved.
  A library edit of a workout planned further away reaches intervals.icu once the plan comes
  into that range.
- **A plan's workout from intervals.icu can't be edited in Fiets.** It is the plan's own copy,
  outside the library. Copying it to the library (the plan's drawer) gives a workout that can
  be edited and planned again, but the plan keeps riding its own copy.
- **Clearing a ride's perceived effort doesn't clear its RPE on intervals.icu.** Fiets sends a
  rating and every change to another one, but not a rating taken away: whether intervals.icu
  clears the RPE when it is sent `null` isn't known. The last one sent stays there; change it
  on intervals.icu.
- **A perceived effort intervals.icu refuses isn't sent again** (the activity was deleted
  there, say) until the rider rates the ride otherwise. The refusal is only logged.
- **`a_network_failure_tries_again_later_and_a_refusal_waits_for_the_rider` is flaky.** The
  upload test in `src-tauri/src/app/intervals/uploads.rs` failed once in a full
  `cargo test -p fiets` run (2026-12-05) and passed on every rerun, alone and in the suite.
  The cause isn't known yet.

## Syncing between devices

The first two block shipping sync to riders. The manual test is `docs/SYNC_TEST_PLAN.md`.

- **Not tried with Google Drive: Fiets isn't registered with Google yet.** It is written to the
  documented API, but no build has had a client id, so signing in and the file calls are
  untested against the service. The folder storage and the merge are tested. To do: a "Desktop
  app" OAuth client with the `drive.appdata` scope, under the same account as the intervals.icu
  app (find out whether that scope needs Google's app verification: an app in *testing* mode
  is limited to 100 listed test users, and its refresh tokens expire after 7 days);
  `FIETS_GOOGLE_CLIENT_ID` and `FIETS_GOOGLE_CLIENT_SECRET` as repository secrets
  (`release.yml` passes them); then run `docs/SYNC_TEST_PLAN.md` before a release says "sync".
  Desktop clients accept the loopback redirect on any port that Fiets uses
  (`http://127.0.0.1:<any>/sync/callback`).
- **Signing in on Android (and later iOS) isn't tried.** It uses a listener on 127.0.0.1, as
  intervals.icu does on Android, but Google steers Android apps away from loopback redirects
  towards an *Android* client type. Try it on a phone first; if Google refuses, use a custom
  URL scheme (`dev.fiets://sync/callback`) through Tauri's deep-link plugin.
- **No folder storage on Android** (Syncthing users would want it): it needs the Storage Access
  Framework (`content://` trees) behind `CloudFolder`. The option is hidden on mobile.
- **Phones sync only while Fiets is open** (at start, after changes, every 3 minutes).
  WorkManager on Android and BGTaskScheduler on iOS could run a round now and then.
- **The timings are guesses**: polling every 5 s for local changes, a pull every 3 minutes, a
  snapshot every 7 days or 50 files. Check Google's rate limits once real riders sync.
- **Tombstones and the clock grow forever**: every deleted row keeps a clock row. Tiny for this
  data; compact it once all devices have seen a snapshot newer than the delete.
- **A device whose clock is far ahead wins** every conflict on a field it edits until real time
  catches up: a field's version is the wall time of its edit (a hybrid logical clock). A device
  behind still edits after everything it merged.
- **A copied database is only noticed once both copies have written.** The copy that finds a
  file under its id that it didn't write takes a new id; until then (or if the copy wrote
  nothing newer) the two may overwrite one file each.
- **A ride recorded on another device can't be uploaded from here**: its recording stays where
  it was made, and so does its upload to intervals.icu. Its rating syncs and is sent from there.
- **A plan made on a device that stays offline for over an hour** may still get two
  intervals.icu events: another device creates it after `HOLD_BACK_MS`, and so does the first
  once it is back. The second event is pulled in as a second plan.
- **Connecting another intervals.icu athlete asks first, then signs in again**: the first
  sign-in's token isn't kept while the rider decides.
- **A plan's own workout from intervals.icu that a device removes once unused** is removed on
  every device, even where a ride still uses it: there the ride loses its workout's name.
- **The first sync of two devices with a profile each** shows the later-edited fields until the
  rider picks a profile in the card; the choice is asked only on the device that connected
  last.
- **A file deleted or edited by hand in the storage** isn't noticed: a device that misses one of
  another's changes files waits for it until that device writes its next snapshot.

