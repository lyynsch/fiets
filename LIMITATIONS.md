# Limitations

What Fiets doesn't do, or does only in part, by design or because it isn't built yet. Bugs,
where the code does something wrong, are in [`KNOWN_ISSUES.md`](KNOWN_ISSUES.md). When a
change lifts a limitation, remove its entry in the same commit.

## Riding

- **ERG mode, with resistance blocks.** The trainer must accept power targets (FTMS Set Target
  Power). A **Resistance** block turns ERG off and holds a level instead, and so does
  the ride screen's **ERG** button, for the current interval only: ERG is on again with the next
  one, and it can't be turned off for a whole ride at once. Between
  targets (free ride, a pause) it is released to a flat road in simulation mode, or else to its
  lowest resistance level, or else to its minimum power. There is no slope simulation and no
  virtual shifting.
- **Sprints in the built-in workouts are power targets.** A trainer in ERG mode takes a few
  seconds to reach 200 % of FTP, so a 10 to 20 s sprint is mostly that climb. To ride
  them by feel, turn ERG off in the sprint, or save the workout and make the sprints **Resistance** blocks in the editor. How
  hard a level is differs per trainer, so Fiets doesn't pick one.
- **A resistance is a share of the trainer's own range**, so 60 % on one trainer isn't 60 % on
  another. FTMS sets levels only up to 25.5; on a trainer whose range goes further, 100 % is 25.5.
  A trainer that reports no range, or can't hold a resistance, rides freely then,
  and says so once. The intensity doesn't change a resistance; **This interval** does.
- **A resistance is only a free ride outside Fiets.** The .zwo sent to intervals.icu can't say it,
  and a FIT step with a resistance target isn't imported (its unit isn't given). A ride's record
  has a block's resistance in its workout, but not one held with the **ERG** button; its chart
  shows no target in either. In a ride's FIT file the resistance is only in the step's name.
- **A ramp is one step with a power range in a ride's FIT file**, as FIT has no ramps: it doesn't
  say whether the power went up or down.
- **A target of 0 W is 1 W in a ride's FIT file**, as FIT can't say 0 W in watts.
- **Cadence targets are only shown.** The rider sees them; the trainer never gets them.
- **The auto start and pause can't be switched off or tuned.** A workout waits for pedalling
  (10 rpm, or 10 W without a cadence; it runs for the first 2 s, while a trainer's cadence
  may still read 0) and pauses after 3 s without it, except in a block at 0 W
  (`ride/auto_pause.rs`). An intensity in W above 0 gives such a block a target, and it pauses again.
  There is no setting for either, and a trainer that sends neither cadence nor power never
  pauses by itself.
- **Only closing the window asks before quitting during a workout.** A kill or a crash ends the
  ride at once (the recording is recovered at the next start), and Android's back gesture and
  task switcher don't ask.
- **Bluetooth FTMS and the Heart Rate Service only.** No ANT+, no proprietary trainer
  protocols, no separate power meter or cadence sensor (Cycling Power and Cycling Speed and
  Cadence services).
- **A trainer that also advertises the Heart Rate Service can't be the heart rate monitor.**
  Discovery lists it only as a trainer, and `connect_to_heart_rate_monitor` refuses the
  trainer's device (`deviceInUse`), as `connect_to_device` refuses the monitor's, so neither
  link drops. Using one peripheral as both would need two `GattLink`s on it, and a device with
  both kinds in the IPC and the UI.

## Platforms

- **Linux and Android only are built and released.** macOS and Windows should work (the
  libraries are cross-platform) but have never been run. iOS is planned. The APK is for 64-bit
  ARM phones, Android 7.0 or newer.
- **Light and dark mode can be switched only in the sidebar.** In a narrow window (a phone)
  the bottom bar has no switch, so the app follows the system.
- **Nothing keeps a ride going in the background on Android.** The screen stays on during a
  ride (`app/screen.rs`), but only while Fiets is in front: when the rider switches apps or
  locks the phone, Android may throttle or stop Fiets, as there is no foreground service.
- **Android doesn't offer to turn Bluetooth on.** `BluetoothPlugin.kt` reports the state and
  asks for the permissions, but while Bluetooth is off the rider turns it on themselves
  (`BluetoothAdapter.ACTION_REQUEST_ENABLE` would ask).
- **Android asks for the permissions once per run.** `PlatformBluetooth::request_access` asks
  at the first setup only, so the retry every 15 s doesn't show the dialog again and again.
  After a denial the status is `unauthorized` until the rider allows Bluetooth in the system
  settings (followed on resume) or starts Fiets again; nothing in the UI asks again.

## Workout files

- **Only steps Fiets can run are imported.** A .zwo with a block other than `SteadyState`,
  `Ramp`, `Warmup`, `Cooldown`, `IntervalsT`, `FreeRide` and `MaxEffort` is rejected. A FIT step with a power zone target (Fiets doesn't know the rider's
  zones), a heart rate, speed, grade or resistance target, or a step that lasts until the lap
  button, a distance or a heart rate makes the whole file fail with a message naming the step.
- **An .erg without an FTP in its header is converted once.** Its watts become fractions of
  the profile's FTP at the import. Importing the same file after changing FTP finds the earlier
  import (same bytes) and keeps its fractions.
- **A skipped interval can't be brought back**, and the last one can't be skipped (stop the
  workout instead).
- **What was changed during a ride stays in Fiets, on the device that recorded it.** The ride's
  chart and list show the intervals skipped, extended, held, repeated or offset, ERG off, the
  intensity and the pauses. The FIT file has a lap per interval as ridden (a
  skipped one is shorter, an extended or held one longer, a repeated one there again) and the
  pauses, but its targets are the planned ones: without the intensity, an interval's offset or ERG
  off. And a ride synced from another device has only its summary. Rides from
  before this was recorded show their intensity and pauses only. The planned workout isn't drawn
  beside the ride.
- **Added time can't be taken back.** Skip the rest of the interval instead; a repeat is skipped
  one interval at a time.
- **Repeat only knows the workout's own repeats.** An interval of an interval block or a repeat
  group comes again with the rest of its round. In a file that writes each interval as a step of
  its own (every .mrc and .erg, some FIT and .zwo files), only the interval itself comes again,
  without its recovery.
- **No remotes.** Handlebar remotes and media buttons don't control the ride.
- **Cues can't be edited.** A workout's text events are shown in the library and on the ride
  screen, and the editor keeps them with their block (a cue past a shortened block's end goes
  when saved), but can't add, change or remove one. A ride's record doesn't keep them either.
- **A cue's message is cut to 500 characters** when a workout is imported.
- **Cues are timed to the whole second in the .zwo sent to intervals.icu.** A cue in a repeat
  group goes in the run it falls in.

## Data export

- **An export can't be imported as a whole.** Its .zwo files can, one at a time; plans, rides
  and the profile can't be brought back from it.
- **A ride recorded on another device is exported without its recording**, which stays on that
  device. Export there to get it.
- **A ride's workout is exported without its cues.** A recording doesn't keep them; they are only
  with the workout in the library.
- **The .zwo files hold less than the tables.** The format has no fixed resistance (written as
  a free ride) and no repeat groups (written out).
- **Exporting on Android isn't tried.** It writes to the `content://` URI the system's file
  picker gives. A failed export may leave an incomplete file there; on a computer it is written
  beside the file first and only then replaces it.

## Ride history

- **The ride list shows no stats.** Distance, power, TSS and the rest are worked out when a
  ride is opened, not stored, so the calendar shows a ride's numbers only once it is opened.

## intervals.icu

- **Signing in needs port 41827.** The redirect URI registered with intervals.icu is
  `http://127.0.0.1:41827/intervals/callback`, and intervals.icu compares the port, so the
  listener can't take another one: signing in fails while something else holds it.
- **On Android, signing in needs switching back to Fiets.** The browser comes back to the
  same 127.0.0.1 listener as on desktop. Android may freeze Fiets while the browser is in
  front; the browser's request then waits until the rider switches back to Fiets, which
  answers it and finishes signing in. A deep link (`tauri-plugin-deep-link`) would bring Fiets
  forward by itself, but its redirect URI has to be registered with intervals.icu beside the
  127.0.0.1 one.
- **The keychain isn't there everywhere.** On Linux the token needs a Secret Service (GNOME
  Keyring, KWallet); without one, connecting fails with the keychain's error. The same goes for
  the token of the storage used for syncing.
- **Only rides started since connecting are uploaded by themselves.** An older ride is
  uploaded when the rider asks (its upload button).
- **A plan's workout changed in Fiets outside the synced days isn't pushed.** The sync looks at
  plans from two weeks back to half a year ahead, plus those linked to listed events or moved.
  A library edit of a workout planned further away reaches intervals.icu once the plan comes
  into that range.
- **A plan's workout from intervals.icu can't be edited in Fiets.** It is the plan's own copy,
  outside the library. Copying it to the library (the plan's drawer) gives a workout that can
  be edited and planned again, but the plan keeps riding its own copy.
- **A change to only a workout's cues on intervals.icu isn't pulled.** A planned workout whose
  targets stay the same keeps Fiets' copy, cues included, so a text event added there doesn't
  reach Fiets, while Fiets' cues are pushed.
- **Notes stay in Fiets.** intervals.icu's description of a planned workout is its workout
  text, so a plan's note isn't sent.
- **Clearing a ride's perceived effort doesn't clear its RPE on intervals.icu.** Fiets sends a
  rating and every change to another one, but not a rating taken away: whether intervals.icu
  clears the RPE when it is sent `null` isn't known. The last one sent stays there; change it
  on intervals.icu.
- **A perceived effort intervals.icu refuses isn't sent again** (the activity was deleted
  there, say) until the rider rates the ride otherwise. The refusal is only logged.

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
- **Google Drive and a folder only.** No Dropbox, OneDrive or CloudKit; iCloud Drive works as
  a folder on macOS and Windows. Another storage is a `CloudFolder` in `fiets-cloud`.
- **No folder storage on Android** (Syncthing users would want it): it needs the Storage Access
  Framework (`content://` trees) behind `CloudFolder`. The option is hidden on mobile.
- **The files aren't encrypted.** They are plain JSON, readable by the storage's provider
  (`PRIVACY.md` says so). An optional passphrase (XChaCha20-Poly1305 with an Argon2 key) would
  be the way if riders ask.
- **Phones sync only while Fiets is open** (at start, after changes, every 3 minutes), and no
  device syncs while a workout runs or is paused. WorkManager on Android and BGTaskScheduler
  on iOS could run a round now and then.
- **The timings are guesses**: polling every 5 s for local changes, a pull every 3 minutes, a
  snapshot every 7 days or 50 files. Check Google's rate limits once real riders sync.
- **Tombstones and the clock grow forever**: every deleted row keeps a clock row. Tiny for this
  data; compact it once all devices have seen a snapshot newer than the delete.
- **A ride's recording stays on the device that recorded it.** Other devices get its summary
  (times, workout, plan, rating) but no chart, stats or upload, and can't upload it to
  intervals.icu: that device does, and sends its rating.
- **A device whose clock is far ahead wins** every conflict on a field it edits until real time
  catches up: a field's version is the wall time of its edit (a hybrid logical clock). A device
  behind still edits after everything it merged.
- **The first sync of two devices with a profile each** shows, field by field, the
  later-edited values until the rider picks a profile in the card. A device is asked only if
  its own profile differs from the merged one.
- **Connecting another intervals.icu athlete asks first, then signs in again**: the first
  sign-in's token isn't kept while the rider decides.
- **A newer sync file format is refused** with a warning in the card, until that device runs
  the newer Fiets too.
