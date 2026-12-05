# Hardware test script

Fliets's Bluetooth, recording and ride code is tested against simulated devices only. This is
the script for a session with real ones. Each section says what to do, what you should see, and
which `KNOWN_ISSUES.md` entry it settles. Tick the boxes as you go and note anything odd in the
results table at the end: the timestamp makes it easy to find in the log.

Plan about two hours. Sections 1–4 need no riding. Sections 5–8 do.

## 0. Setup

You need:

- the trainer (FTMS, with ERG), and a heart rate strap
- the computer you develop on (Linux with BlueZ; the commands below are for it)
- optional: a phone with nRF Connect, to see what a device advertises

Before you start:

1. Build with the intervals.icu client id if you have it (section 9), else without.
2. Start Fliets with its log saved to a file:
   ```sh
   npm run tauri dev 2>&1 | tee ~/fliets-hw-$(date +%F).log
   ```
   The log is at debug level. To find a step later, search for its time or for the quoted
   log lines below.
3. In a second terminal, record the raw Bluetooth traffic, for byte-level questions:
   ```sh
   sudo btmon -w ~/fliets-hw-$(date +%F).btsnoop
   ```
4. A debug build uses its own database, `~/.local/share/dev.fliets/fliets-dev.db`, so your
   real rides are safe. Copy that file aside first if you want to keep what's in it.
5. Set your FTP and weight under **Profile**.

## 1. Bluetooth status

Settles: *Bluetooth status: Not verified on any platform*, *The refresh that catches a removed
adapter isn't verified*.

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

Settles: *How long a device may go unseen before it leaves the list isn't measured*, and the
trainer-and-heart-rate entry.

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

Settles: *Not verified on a trainer* (FTMS).

1. [ ] Click **Connect** beside the trainer. It shows as **Connected**. The log shows each step
       of the setup: control requested, the features, the power range.
2. [ ] Pedal. Power, cadence and speed update about once a second. Compare them with the
       trainer's own app or a head unit. Write down any that are off by more than a few
       percent.
3. [ ] If the trainer reports a resistance level, note one value from the log, and find the
       same Indoor Bike Data notification in the btmon capture (`btmon -r
       ~/fliets-hw-*.btsnoop`, handle of `0x2AD2`). The resistance level field is read as a
       signed 16-bit number: check that the value matches.
4. [ ] **Disconnect**: the trainer is released (Reset) and leaves ERG. Connect again.

## 4. Heart rate monitor

Settles: *Not verified on a heart rate monitor*.

1. [ ] Click **Connect** beside the strap. It shows as **Connected**, with the heart rate
       about once a second.
2. [ ] Take the strap off (or loosen it). After a few seconds no heart rate is shown, not 0
       and not the last value. Note what the strap does: it may keep advertising or stop.
3. [ ] Connecting or disconnecting the trainer leaves the strap connected.
4. [ ] Walk out of range with the strap (another room, or wrap it in foil) for 30 s, then
       come back. It shows **Reconnecting**, then **Connected** with the heart rate again.

## 5. Ride

Settles: *The ride screen hasn't been used on a ride yet*, *Recording is not verified with a
trainer*.

1. [ ] Pick a workout with a few blocks in the **Library**, **Ride**, **Start**.
2. [ ] The trainer holds each block's target power (ERG). The resistance changes at each
       block, and the power tile follows the target. Its color: within 5 % is fine, 10 %
       warns, and nothing is judged for 5 s after a target change. Note whether that
       feels right from the saddle.
3. [ ] Change the intensity with the bar and with ↑/↓. The trainer follows within a second of
       your last tap. Note whether that is quick enough.
4. [ ] Pause and resume with Space, and with the trainer's own buttons if it has any.
5. [ ] A free ride block releases the target: flat road, or the lowest resistance level.
6. [ ] Note whether the numbers are readable from the saddle.
7. [ ] Let it finish. The summary shows the ride. Power, cadence, speed, distance and heart rate
       all have values for the whole ride, with no unexpected gaps. It is in the **Calendar**.

## 6. Dropped connections

Settles: *The adapter's disconnect reports aren't verified on any platform*, *A connect that
`shutdown` cancels may still complete in the OS*.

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

Settles: *Reconnecting at startup is not verified on any device*, *A connect that takes longer
than the exit waits can leave its link up*, *Recording is not verified with a trainer* (the
recovery part).

1. [ ] Quit with both devices connected (no workout). The trainer leaves ERG. Start Fliets
       again with both on: **Devices** shows each as **Looking for it**, then connects it.
2. [ ] Quit, switch the trainer off, start Fliets. It looks for 2 minutes, then says the
       trainer wasn't found. Switch it on before the 2 minutes are up in a second try: it
       connects.
3. [ ] Quit while a workout runs. The trainer is released, and the ride is saved: it's in the
       calendar after the next start, with no toast.
4. [ ] Kill Fliets during a workout: `pkill -9 -x fliets`. The trainer may stay in ERG until
       you switch it off; that is expected. Start Fliets again: a toast says **Ride
       recovered**, **Open calendar** shows it, marked **Recovered**. At most about the last
       second is missing.
5. [ ] Click Connect on a trainer that is switched off, and quit while it is still trying.
       Fliets closes within about 3 s. Note whether the trainer shows as connected to
       something afterwards (`bluetoothctl info <address>`).

## 8. Ride numbers

Settles: *Ride stats: Not compared with another tool*.

1. [ ] Open the ride from section 5 in the calendar and note its stats (average and normalized
       power, IF, TSS, kJ, heart rate, cadence).
2. [ ] Upload it to intervals.icu (section 9), or export the FIT file and open it in Golden
       Cheetah. Note the same numbers there. Differences of a few percent can come from how
       each tool fills gaps (see the entry). Larger ones are a bug.

## 9. intervals.icu

Needs the OAuth client id. Settles: *Not verified against intervals.icu*.

1. [ ] **Profile** → connect. The browser opens, you allow Fliets, the card shows your account.
2. [ ] Plan a workout in Fliets for tomorrow. Within a minute it's on the intervals.icu calendar,
       with its blocks.
3. [ ] Move it in intervals.icu. After **Sync now** it has moved in Fliets.
4. [ ] Ride it (a short one) and finish. The ride is uploaded within a few minutes, and the plan
       shows as done on intervals.icu.
5. [ ] Change only the name of an event in intervals.icu, sync, and check that nothing else on
       it changed.

## Results

| Section | Step | Time | What happened / numbers |
|---|---|---|---|
| | | | |

Afterwards, update `KNOWN_ISSUES.md`: remove an entry once it's verified, and keep the
numbers you measured (the 65 s, the sighting rate) in the entries that stay.
