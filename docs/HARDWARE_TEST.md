# Hardware test script

Fiets's Bluetooth, recording and ride code is tested against simulated devices only. This is
the script for a session with real ones. Each section says what to do, what you should see, and
which `KNOWN_ISSUES.md` or `LIMITATIONS.md` entry it checks, if any. Tick the boxes as you go and note anything odd in the
results table at the end: the timestamp makes it easy to find in the log.

Plan about three hours on the computer and one on the phone. Sections 1–4 and 10 need no
riding. Sections 5–9 do. Section 11 is the phone, and repeats a short ride there.

## 0. Setup

You need:

- the trainer (FTMS, with ERG), and a heart rate strap
- the computer you develop on (Linux with BlueZ; the commands below are for it)
- for section 11: an Android phone with USB debugging on, and the debug APK
  (`docs/DEVELOPMENT.md`, "Android")
- for section 10: an account on at least one of intervals.icu, Golden Cheetah, TrainerRoad,
  Garmin Connect or TrainingPeaks, to export workout files from
- optional: a phone with nRF Connect, to see what a device advertises
- optional: the `sqlite3` command line tool, for section 7 step 6

Before you start:

1. Build with the intervals.icu client id if you have it (section 9), else without.
2. Start Fiets with its log saved to a file:
   ```sh
   npm run tauri dev 2>&1 | tee ~/fiets-hw-$(date +%F).log
   ```
   The log is at debug level. To find a step later, search for its time or for the quoted
   log lines below.
3. In a second terminal, record the raw Bluetooth traffic, for byte-level questions:
   ```sh
   sudo btmon -w ~/fiets-hw-$(date +%F).btsnoop
   ```
4. A debug build uses its own database, `~/.local/share/dev.fiets/fiets-dev.db`, so your
   real rides are safe. Copy that file aside first if you want to keep what's in it.
5. Set your FTP and weight under **Profile**.

## 1. Bluetooth status

Open **Devices** and keep it open.

- [ ] `bluetoothctl power off`: the page says to turn Bluetooth on, Connect is disabled.
      Log: `Bluetooth is Off`.
- [ ] `bluetoothctl power on`: the note goes away and the search starts again by itself.
      Devices show up again. Log: `Bluetooth is On`. A warning `already in progress` is
      harmless.
- [ ] `rfkill block bluetooth`, then `rfkill unblock bluetooth`: the same as above.
- [ ] `sudo systemctl restart bluetooth`: the adapter's events end. Log: `The adapter's events
      ended`, the status becomes unknown, the search stops. Within about 15 s: `Bluetooth is
      On` again. Click **Search for devices**: devices are found again.
- [ ] Only with a USB adapter: unplug it. Within about 15 s the status changes (note whether to
      unknown or off). Plug it back in and note how long until it's on and searching again.

## 2. Discovery

Checks (`LIMITATIONS.md`): *A trainer that also advertises the Heart Rate Service can't be the heart rate monitor*.

- [ ] Wake the trainer (pedal a few turns). It shows under **Trainer** within a few seconds.
- [ ] Put the strap on. It shows under **Heart rate monitor**.
- [ ] If the trainer also advertises the Heart Rate Service, it shows under **Trainer** only.
- [ ] Sit still with the strap on and the page open for 3 minutes. The strap must stay listed
      all the time. If it drops out and comes back, note how often: it means a sighting comes
      only with a signal change on your setup (see the entry).
- [ ] Switch the trainer off while the search runs. It leaves the list within about 65 s.
      Note the time it took.
- [ ] Click **Stop search** with a device listed. It stays listed for as long as you wait. Click
      **Search for devices**: devices still around stay; one that went meanwhile leaves within
      about 65 s.
- [ ] A device that is out of range or off and was paired before (it's in `bluetoothctl
      devices`) does not show up at all.

## 3. Trainer

Checks: *A Thinkrider trainer's Supported Resistance Level Range is 3 bytes*.

1. [ ] Click **Connect** beside the trainer. It shows as **Connected**. The log shows each step
       of the setup: control requested, the features, `Supported power range: ...`. Note the
       range.
2. [ ] Note what the log says about the resistance range: `Supported resistance range: ...`
       or `Could not read the supported resistance range: ...`. For the latter, find the read
       of `0x2AD6` in the btmon capture and note its bytes (a Thinkrider sends
       `01 C8 01`, see the entry).
3. [ ] Pedal. Power, cadence and speed update about once a second. Compare them with the
       trainer's own app or a head unit. Write down any that are off by more than a few
       percent.
4. [ ] If the trainer reports a resistance level, note one value from the log, and find the
       same Indoor Bike Data notification in the btmon capture (`btmon -r
       ~/fiets-hw-*.btsnoop`, handle of `0x2AD2`). The resistance level field is read as a
       signed 16-bit number: check that the value matches.
5. [ ] **Disconnect**: the trainer is released (Reset) and leaves ERG. Connect again.

## 4. Heart rate monitor

1. [ ] Click **Connect** beside the strap. It shows as **Connected**, with the heart rate
       about once a second.
2. [ ] Take the strap off (or loosen it). After a few seconds no heart rate is shown, not 0
       and not the last value. Note what the strap does: it may keep advertising or stop.
3. [ ] Connecting or disconnecting the trainer leaves the strap connected.
4. [ ] Walk out of range with the strap (another room, or wrap it in foil) for 30 s, then
       come back. It shows **Reconnecting**, then **Connected** with the heart rate again.
5. [ ] Try to connect the trainer as the heart rate monitor, if it is listed there at all: it
       is refused, and the trainer stays connected.

## 5. Ride

1. [ ] Pick a workout with a few blocks in the **Library**, **Ride**, **Start**.
2. [ ] The trainer holds each block's target power (ERG). The resistance changes at each
       block, and the power tile follows the target. Its color: within 5 % is fine, 10 %
       warns, and nothing is judged for 5 s after a target change. Note whether that
       feels right from the saddle.
3. [ ] Change the intensity with the bar and with ↑/↓. The trainer follows within a second of
       your last tap. Note whether that is quick enough.
4. [ ] Pause and resume with Space. The trainer lets go while paused and takes the target
       again on resume.
5. [ ] If the trainer has its own pause/stop button: press it. The ride screen shows the pause
       overlay; resume from the trainer if it can, else from Fiets.
6. [ ] A free ride block releases the target: flat road, or the lowest resistance level.
7. [ ] Leave the mouse and keyboard alone for longer than the screen's blank timeout (lower
       it in the system settings first if it's long). The screen stays on while the workout
       runs and while it's paused. After the workout it goes off as usual again.
8. [ ] Note whether the numbers are readable from the saddle.
9. [ ] Let it finish. The summary shows the ride. Power, cadence, speed, distance and heart rate
       all have values for the whole ride, with no unexpected gaps. It is in the **Calendar**.
10. [ ] Ride a short one from each imported format (section 10: a `.mrc`, an `.erg` and a FIT
        file, a few minutes of each is enough; **Ready** shows the targets in watts). The
        trainer holds the watts the file means: an `.erg`'s watts as written (or scaled by
        your FTP over the file's FTP, if it has one), a `.mrc`'s and FIT's percent of your FTP.
        A ramp changes the target step by step.

## 6. Dropped connections

Checks: *A connect that `shutdown` cancels may still complete in the OS*.

Start a workout and keep riding through these.

1. [ ] Find the trainer's address (`bluetoothctl devices Connected`) and run
       `bluetoothctl disconnect <address>`. Within a second the log shows `<id> disconnected`
       and `The link was reported lost`. The trainer shows **Reconnecting**, then
       **Connected**. Power values come back, and the trainer holds the target again (log:
       control requested again, the target applied).
2. [ ] The same for the strap: the heart rate comes back.
3. [ ] Switch the trainer off for 10 s, then on. The ride goes on. It reconnects by itself and
       gets the current target again.
4. [ ] Switch the trainer off and on as fast as you can (under 2 s off, if it allows that).
       Afterwards power values still arrive and the trainer still holds the target. If
       power stops until the next block, that is the quick drop the entry describes. Note
       whether `The link was reported lost` was in the log.
5. [ ] Walk the strap out of range during the ride and back.
6. [ ] Stop the workout. The recording shows the gaps where devices were gone, and nothing
       else is missing.

## 7. Startup, exit and recovery

Checks: *A device whose id changes isn't found again at startup*.

The exit only shuts the session down since #89 (before, it panicked first), so steps 1 and 3
are the first real check of it.

1. [ ] Quit with both devices connected (no workout). The trainer leaves ERG. Start Fiets
       again with both on: **Devices** shows each as **Looking for it**, then connects it.
2. [ ] Quit, switch the trainer off, start Fiets. It looks for 2 minutes, then says the
       trainer wasn't found. Switch it on before the 2 minutes are up in a second try: it
       connects.
3. [ ] Quit while a workout runs. The trainer is released, and the ride is saved: it's in the
       calendar after the next start, with no toast.
4. [ ] Kill Fiets during a workout: `pkill -9 -x fiets`. The trainer may stay in ERG until
       you switch it off; that is expected. Start Fiets again: a toast says **Ride
       recovered**, **Open calendar** shows it, marked **Recovered**. At most about the last
       second is missing.
5. [ ] Click Connect on a trainer that is switched off, and quit while it is still trying.
       Fiets closes within about 3 s. Note whether the trainer shows as connected to
       something afterwards (`bluetoothctl info <address>`).
6. [ ] The fallback file. Start a workout, then lock the database from another terminal and
       keep that shell open:
       ```sh
       sqlite3 ~/.local/share/dev.fiets/fiets-dev.db
       sqlite> BEGIN EXCLUSIVE;
       ```
       Ride on for a minute (the log warns that the journal fails; the ride screen goes on).
       Quit Fiets. A file appears in `~/.local/share/dev.fiets/fiets-dev.db.unsaved/`. Type
       `ROLLBACK;` and `.quit` in the sqlite3 shell, then start Fiets: the **Ride recovered**
       toast, the whole ride is in the calendar, and the folder is empty.

## 8. Ride numbers

1. [ ] Open the ride from section 5 in the calendar and note its stats (average and normalized
       power, IF, TSS, kJ, heart rate, cadence).
2. [ ] Upload it to intervals.icu (section 9), or export the FIT file and open it in Golden
       Cheetah. Note the same numbers there. Differences of a few percent can come from how
       each tool fills gaps (see the entry). Larger ones are a bug.

## 9. intervals.icu

Needs the OAuth client id, with the redirect URI `http://127.0.0.1:41827/intervals/callback`.

1. [ ] **Profile** → **Sync** → intervals.icu → **Connect**. The browser opens, you allow Fiets, the card shows your account.
2. [ ] Quit and start Fiets: it is still connected (the token survived in the keychain).
3. [ ] Plan a workout in Fiets for tomorrow. Within a minute it's on the intervals.icu calendar,
       with its blocks.
4. [ ] Plan a workout in intervals.icu. After **Sync now** it's in Fiets with its blocks. Note
       in the log whether each workout was downloaded on its own (one call per event): then
       the event list didn't carry the `.zwo`.
5. [ ] Move it in intervals.icu. After **Sync now** it has moved in Fiets.
6. [ ] Change only the name of an event in intervals.icu, sync, and check that nothing else on
       it changed.
7. [ ] Delete a plan in Fiets: after the next sync it's gone from intervals.icu. Delete one in
       intervals.icu: after **Sync now** it's gone from Fiets.
8. [ ] Ride a planned one (a short one) and finish. The ride is uploaded within a few minutes,
       and the plan shows as done on intervals.icu. The ride's upload in the calendar opens
       the activity.
9. [ ] Disconnect. The card says so, and nothing more is uploaded.

## 10. Workout files from other apps

No hardware needed.

Export one workout from each tool you have (intervals.icu: a workout's download as `.mrc`,
`.erg` and `.fit`; Golden Cheetah: `.erg`/`.mrc`; Garmin Connect or TrainingPeaks: `.fit`;
TrainerRoad: `.mrc`/`.erg`). Keep the files: they're good test fixtures.

1. [ ] Import each in the **Library**. The workout's blocks match what the tool showed:
       durations, power in % of FTP, ramps, repeats (a FIT repeat as a repeat group).
2. [ ] A file with steps Fiets can't run (a heart rate target, a lap-button step) fails with a
       message that names the step. `assets/workouts/test-files/` has examples to compare
       against.
3. [ ] Import the same file again: no copy is added.

## 11. Android

Checks (`LIMITATIONS.md`): *Nothing keeps a ride going in the background on Android*,
*Android asks for the permissions once per run*, *On Android, signing in needs switching back
to Fiets*.

Install the debug APK and keep `adb logcat | grep -iE 'fiets|btleplug|AndroidRuntime|DEBUG' |
tee ~/fiets-android-$(date +%F).log` running.

1. [ ] First start: the permission dialog. Deny it: the status says Bluetooth isn't allowed.
       Allow it in the system settings and come back: it searches.
2. [ ] Switch Bluetooth off and on in the quick settings: the status follows, and the search
       starts again by itself.
3. [ ] The page stays clear of the status and navigation bars on every page, in portrait and
       landscape. Rename a workout: the keyboard doesn't cover the field.
4. [ ] Import a `.zwo` and a FIT file through the file picker (from Downloads and from a
       cloud drive).
5. [ ] Connect the trainer and the strap, and ride a short workout. Targets, intensity, pause
       and resume work; the screen stays on; the ride is saved and in the calendar.
6. [ ] During a second ride, switch to another app for 30 s, then lock the phone for 30 s.
       Note what happens to the targets, the recording and the connection, and what the ride
       looks like afterwards.
7. [ ] Connect intervals.icu. Note whether signing in finishes on its own when the browser
       comes back, or only after switching to Fiets.
8. [ ] Force-stop Fiets and start it: still connected to intervals.icu (the Keystore token),
       and the devices are looked for. Note whether the remembered devices are found (an
       Android id may change).

## Results

| Section | Step | Time | What happened / numbers |
|---|---|---|---|
| | | | |

Afterwards, update `KNOWN_ISSUES.md` and `LIMITATIONS.md`: remove an entry the session showed
fixed or lifted, and add one to `KNOWN_ISSUES.md` for anything that broke and isn't fixed at once, with the numbers you measured.
