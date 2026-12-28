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
   npm run tauri dev 2>&1 | tee -a ~/fiets-hw-$(date +%F).log
   ```
   `-a` appends, so starting Fiets again keeps the earlier runs. The log is at debug level, and
   its times are UTC. To find a step later, search for its time or for the quoted
   log lines below.
3. In a second terminal, record the raw Bluetooth traffic, for byte-level questions:
   ```sh
   sudo btmon -w ~/fiets-hw-$(date +%F-%H%M).btsnoop
   ```
   btmon can't append: the time in the name keeps a restart from overwriting the capture.
4. A debug build uses its own database, `~/.local/share/dev.fiets/fiets-dev.db`, so your
   real rides are safe. Copy that file aside first if you want to keep what's in it.
5. Set your FTP and weight under **Profile**.

## 1. Bluetooth status

Open **Devices** and keep it open.

- [x] `bluetoothctl power off`: the page says to turn Bluetooth on, Connect is disabled.
      Log: `Bluetooth is Off`.
- [x] `bluetoothctl power on`: the note goes away and the search starts again by itself.
      Devices show up again. Log: `Bluetooth is On`. A warning `already in progress` is
      harmless.
- [x] `rfkill block bluetooth`, then `rfkill unblock bluetooth`: the same as above.
- [x] `sudo systemctl restart bluetooth`: the adapter's events end. Log: `The adapter's events
      ended`, the status becomes unknown, the search stops. Within about 15 s: `Bluetooth is
      On` again. Click **Search for devices**: devices are found again.
- [x] Only with a USB adapter: unplug it. Within about 15 s the status changes (note whether to
      unknown or off). Plug it back in and note how long until it's on and searching again.

## 2. Discovery

Checks (`LIMITATIONS.md`): *A trainer that also advertises the Heart Rate Service can't be the heart rate monitor*.

- [x] Wake the trainer (pedal a few turns). It shows under **Trainer** within a few seconds.
- [x] Put the strap on. It shows under **Heart rate monitor**.
- [x] If the trainer also advertises the Heart Rate Service, it shows under **Trainer** only.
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

1. [x] Click **Connect** beside the trainer. It shows as **Connected**. The log shows each step
       of the setup: control requested, the features, `Supported power range: ...`. Note the
       range.
2. [ ] Note what the log says about the resistance range: `Supported resistance range: ...`
       or `Could not read the supported resistance range: ...`. For the latter, find the read
       of `0x2AD6` in the btmon capture and note its bytes. A Thinkrider sends `01 C8 01`,
       which is now read as 1 to 200 in steps of 1.
3. [ ] Pedal. Power, cadence and speed update about once a second. Compare them with the
       trainer's own app or a head unit. Write down any that are off by more than a few
       percent.
       Note: not available
4. [x] If the trainer reports a resistance level, note one value from the log, and find the
       same Indoor Bike Data notification in the btmon capture (`btmon -r
       ~/fiets-hw-*.btsnoop`, handle of `0x2AD2`). The resistance level field is read as a
       signed 16-bit number: check that the value matches.
5. [x] **Disconnect**: the trainer is released (Reset) and leaves ERG. Connect again.

## 4. Heart rate monitor

1. [x] Click **Connect** beside the strap. It shows as **Connected**, with the heart rate
       about once a second.
2. [x] Take the strap off (or loosen it). After a few seconds no heart rate is shown, not 0
       and not the last value. Note what the strap does: it may keep advertising or stop.
3. [x] Connecting or disconnecting the trainer leaves the strap connected.
4. [ ] Walk out of range with the strap (another room, or wrap it in foil) for 30 s, then
       come back, with the devices page open (it searches). It shows **Reconnecting**, then
       **Connected** with the heart rate again, without stopping the search.
5. [x] Try to connect the trainer as the heart rate monitor, if it is listed there at all: it
       is refused, and the trainer stays connected.
       Note: cant do, not available as hrm

## 5. Ride

1. [ ] Pick a workout with a few blocks in the **Library**, **Ride**, **Start** without
       pedalling. The overlay says **Ready**, *Start pedalling to begin the workout*, and the
       time stands at 0. Pedal: it starts within a second. Stop pedalling: after about 3 s it
       pauses (*Pedal to go on*) and the trainer lets go. Pedal again: it resumes and the
       trainer takes the target. Pause with Space while pedalling: it stays paused until you
       resume. In a block at 0 W, stop pedalling: it runs on, and pauses about 3 s into the
       next block if you still don't pedal.
2. [x] The trainer holds each block's target power (ERG). The resistance changes at each
       block, and the power tile follows the target. Its color: within 5 % is fine, 10 %
       warns, and nothing is judged for 5 s after a target change. Note whether that
       feels right from the saddle.
3. [x] Change the intensity with the bar and with ↑/↓. The trainer follows within a second of
       your last tap. Note whether that is quick enough.
4. [ ] Change only the current interval (**This interval**, or Shift and ↑/↓). The trainer
       follows; the next interval is back at its own target.
5. [ ] **Skip** an interval (or N). The trainer takes the next interval's target, the
       countdowns and the chart's cursor jump there, and the power line has a gap. Skip is
       off in the last interval. After the ride, the summary's time is the time ridden.
6. [ ] In a steady interval press **+30 s** (or X) twice: a minute more is left in the interval
       and in the total, the chart grows, and the trainer's target stays. **Hold** (or H): it says
       **Held**, both countdowns stand still while the target and the recording go on. Stop
       pedalling meanwhile: it pauses, and is still held after. Let it go: the time left counts
       on. In a ramp, holding keeps the power of that moment, and the ramp goes on after it.
7. [ ] In an on interval press **Repeat** (or R): the total grows by the time on the button, and
       after the recovery the interval and its recovery come once more. Do the same in a block
       outside a repeat: it comes again right after itself. After the ride, the summary's chart
       and the list below it show each of these (skips, offsets and ERG off too) at the time you
       did it, and so does the ride in the **Calendar**.
8. [x] Pause and resume with Space. The trainer lets go while paused and takes the target
       again on resume.
9. [ ] If the trainer has its own pause/stop button: press it. The ride screen shows the pause
       overlay; resume from the trainer if it can, else from Fiets.
       - does not apply
10. [x] A free ride block releases the target: flat road, or the lowest resistance level.
11. [ ] Ride a workout with **Resistance** blocks at 20, 40 and 60 % between steady ones. The
       trainer leaves ERG: the power follows your legs and gears, and each level is clearly
       harder than the last. The log says `Resistance 40 % is level ...`. **This interval**
       changes it by 5 % a tap. The next steady block is back in ERG at its target. Note which
       percentage suits a sprint, and whether 100 % is still rideable. A trainer that can't
       hold a resistance says so once and rides the blocks freely.
12. [ ] In a steady block, press **ERG on** (or E). It says **ERG off**, the trainer holds the
       resistance shown and the power follows your legs and gears; the planned power stays on
       the power tile. Change the level with **This interval**. Press it again: ERG is back at
       the target within a few seconds, without a jolt. Turn it off once more and ride into
       the next interval: ERG is on again by itself. Turning it off there starts at the level
       you last used.
13. [x] Leave the mouse and keyboard alone for longer than the screen's blank timeout (lower
       it in the system settings first if it's long). The screen stays on while the workout
       runs and while it's paused. After the workout it goes off as usual again.
14. [ ] Note whether the numbers are readable from the saddle. Make the window lower and
       narrower: the ride screen shrinks to fit and never needs scrolling (a phone-narrow
       window may).
15. [x] Let it finish. The summary shows the ride. Power, cadence, speed, distance and heart rate
       all have values for the whole ride, with no unexpected gaps. It is in the **Calendar**.
16. [ ] Ride a short one from each imported format (section 10: a `.mrc`, an `.erg` and a FIT
        file, a few minutes of each is enough; **Ready** shows the targets in watts). The
        trainer holds the watts the file means: an `.erg`'s watts as written (or scaled by
        your FTP over the file's FTP, if it has one), a `.mrc`'s and FIT's percent of your FTP.
        A ramp changes the target step by step.

## 6. Dropped connections

Checks: *A connect that `shutdown` cancels may still complete in the OS*.

Start a workout and keep riding through these.

1. [x] Find the trainer's address (`bluetoothctl devices Connected`) and run
       `bluetoothctl disconnect <address>`. Within a second the log shows `<id> disconnected`
       and `The link was reported lost`. The trainer shows **Reconnecting**, then
       **Connected**. Power values come back, and the trainer holds the target again (log:
       control requested again, the target applied).
2. [ ] The same for the strap: the heart rate comes back, within about a minute even when the
       strap is at its slow 2 s interval (log: `The link to ... is up, its services aren't
       known yet` or `timed out with the link up`, never a disconnect from Fiets).
3. [x] Switch the trainer off for 10 s, then on. The ride goes on. It reconnects by itself and
       gets the current target again.
4. [x] Switch the trainer off and on as fast as you can (under 2 s off, if it allows that).
       Afterwards power values still arrive and the trainer still holds the target. If
       power stops until the next block, that is the quick drop the entry describes. Note
       whether `The link was reported lost` was in the log.
5. [x] Walk the strap out of range during the ride and back.
6. [x] Stop the workout. The recording shows the gaps where devices were gone, and nothing
       else is missing.

## 7. Startup, exit and recovery

Checks: *A device whose id changes isn't found again at startup*.

The exit only shuts the session down since #89 (before, it panicked first), so steps 1 and 3
are the first real check of it.

1. [x] Quit with both devices connected (no workout). The trainer leaves ERG. Start Fiets
       again with both on: **Devices** shows each as **Looking for it**, then connects it.
2. [x] Quit, switch the trainer off, start Fiets. It looks for 2 minutes, then says the
       trainer wasn't found. Switch it on before the 2 minutes are up in a second try: it
       connects.
       - shows it as connected but this trainer can power itself with pedalling alone
3. [ ] Close the window while a workout runs. Fiets asks first: **Keep riding** goes on with
       the ride. Close it again and **Stop and quit**: the trainer is released, and the ride is
       saved: it's in the calendar after the next start, with no toast.
4. [x] Kill Fiets during a workout: `pkill -9 -x fiets`. The trainer may stay in ERG until
       you switch it off; that is expected. Start Fiets again: a toast says **Ride
       recovered**, **Open calendar** shows it, marked **Recovered**. At most about the last
       second is missing.
5. [x] Click Connect on a trainer that is switched off, and quit while it is still trying.
       Fiets closes within about 3 s. Note whether the trainer shows as connected to
       something afterwards (`bluetoothctl info <address>`).
       - shows it as connected but this trainer can power itself with pedalling alone
6. [x] The fallback file. Start a workout, then lock the database from another terminal and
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

1. [x] Open the ride from section 5 in the calendar and note its stats (average and normalized
       power, IF, TSS, kJ, heart rate, cadence).
2. [x] Upload it to intervals.icu (section 9), or export the FIT file and open it in Golden
       Cheetah. Note the same numbers there. Differences of a few percent can come from how
       each tool fills gaps (see the entry). Larger ones are a bug.
3. [ ] In a ride with an interval skipped, one extended and one repeated, the uploaded activity
       (or the FIT file in Golden Cheetah) has a lap per interval, each as long as it was ridden.

## 9. intervals.icu

Needs the OAuth client id, with the redirect URI `http://127.0.0.1:41827/intervals/callback`.

1. [x] **Profile** → **Sync** → intervals.icu → **Connect**. The browser opens, you allow Fiets, the card shows your account.
2. [x] Quit and start Fiets: it is still connected (the token survived in the keychain).
3. [x] Plan a workout in Fiets for tomorrow. Within a minute it's on the intervals.icu calendar,
       with its blocks.
4. [x] Plan a workout in intervals.icu. After **Sync now** it's in Fiets with its blocks. Note
       in the log whether each workout was downloaded on its own (one call per event): then
       the event list didn't carry the `.zwo`.
5. [x] Move it in intervals.icu. After **Sync now** it has moved in Fiets.
6. [ ] Change only the name of an event in intervals.icu, sync, and check that nothing else on
       it changed.
       - rename does not work
7. [x] Delete a plan in Fiets: after the next sync it's gone from intervals.icu. Delete one in
       intervals.icu: after **Sync now** it's gone from Fiets.
8. [x] Ride a planned one (a short one) and finish. The ride is uploaded within a few minutes,
       and the plan shows as done on intervals.icu. The ride's upload in the calendar opens
       the activity.
9. [x] Disconnect. The card says so, and nothing more is uploaded.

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
| 1 | power off/on | 2026-12-08 07:46:45, 07:47:16 | As expected. The trainer reconnected 14 s and 20 s after `Bluetooth is On`. While Bluetooth was off the supervisor kept retrying, `Input/output error` at ERROR level. |
| 1 | rfkill, restart bluetooth, USB | 2026-12-08 | Ticked, but not in the log or capture: `tee` and `btmon -w` overwrote both when Fiets was started again (setup now appends). To run again. |
| 2 | trainer, strap | 07:45:22 | Both found within a second of the search starting. The trainer (Think XX02) doesn't advertise the Heart Rate Service, so the step about it doesn't apply. |
| 2 | strap connect | 07:46:27, 07:46:40, 07:52:07 | The strap (HRMPro+) never connected: `Connecting ... timed out` after 10 s each time. BlueZ started a connection only when its discovery cycle ended (about every 10.5 s; every LE Create Connection in the capture follows a "Discovering: stopped"), and the strap's service discovery at a 255 ms interval took about 4 s more. Fixed: the scan pauses while connecting, and the rider's connect waits 20 s. |
| 2 | white page | 07:46–07:52 | The page went white. The top-level error page called a router hook outside the router and crashed itself. Fixed: it shows the error. What threw first isn't known: next time copy the webview console (right-click, Inspect). |
| 2 | strap not listed | 07:48:21–07:51:31 | After the page reloaded (Vite restarted on an `.env.example` change), the strap wasn't listed until the trainer's disconnect changed the list: the backend sends the list only when it changes, and the reloaded page started empty. Fixed: the page loads the current list (`get_discovered_devices`). |
| 2 | trainer off while connected | | Not in the capture: the trainer streamed Indoor Bike Data (all zeros) without a gap from 07:47:34 to 07:51:32 and from 07:53:42 to the end. To repeat, noting the time and whether the trainer's lights go out. |
| 3 | 1, 2 | 07:46:11 | Power range 0–2000 W, increment 1. Resistance range: `Could not read ...: [01, C8, 01]`, as in the Thinkrider entry. |
| 3 | 4 | | Doesn't apply: the trainer's Indoor Bike Data has flags `0x0044` (speed, cadence and power), no resistance level. |
| 3 | 5 | 07:53:23 | Reset succeeded. After the reconnects at 07:47, Disconnect (07:51:31) logged `No control over the trainer, not resetting it`: control wasn't requested again without a workout. |

| 4 | 4 | 2026-12-08 08:16:49–08:19:28 | The strap's link timed out; five reconnects failed with the search running, though the strap advertised: no LE Create Connection until the search stopped, then it connected 1.5 s later. Fixed: every connect pauses the search (`BlePeripheral`). |
| 4 | log, capture | 2026-12-08 | The log covers only 08:40–08:44 (sections 7.6 and 9), the capture 08:12–08:45: the old setup commands from the shell history overwrote both. |
| 5 | 1–6 | | ERG held 29 W for 30 W and 54 W for 55 W; pauses and the free ride released the target, intensity 101–116 % moved it, the ramp stepped every 15 s. Asked for: start on pedalling, pause when it stops. Built (`AutoPause`), to test. |
| 5 | 8 | | The tiles needed scrolling at some window heights. Fixed: the screen fits the window from `md` on. To test. |
| 6 | 1 | 08:31:33 | The trainer was back after 0.6 s; the ride has a 3.6 s power gap. |
| 6 | 2 | 08:32:04–08:33:11 | The strap was gone 100 s: five reconnects at its 2 s interval, each torn down by Fiets after 10 s while BlueZ still discovered the services. Then the heart rate came every 4 to 6 s. Fixed: a link that is up is kept. The slow interval itself stays (`KNOWN_ISSUES.md`). |
| 6, 7 | 6: 3, 4; 7: 2, 5 | | Not tested: the trainer powers itself by pedalling, so switching it off doesn't drop its link. |
| 6 | 5 | | No strap drop in the capture during the ride. To repeat. |
| 7 | 1, 4, 6 | | As expected: both reconnected after the start (9 s and 11 s), the killed ride is `recovered`, the fallback file was imported and its folder is empty. |
| 7 | 3 | | Asked for: confirm before quitting during a workout. Built, to test. |
| 9 | 6 | | Renaming an event on intervals.icu didn't rename the plan: an event with the same targets kept Fiets's workout, name included. Fixed. |
| 9 | 8 | | Not checked: no plan is left and no ride is linked to one (the deletes of step 7 unlink the rides). |

Afterwards, update `KNOWN_ISSUES.md` and `LIMITATIONS.md`: remove an entry the session showed
fixed or lifted, and add one to `KNOWN_ISSUES.md` for anything that broke and isn't fixed at once, with the numbers you measured.
