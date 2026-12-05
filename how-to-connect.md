# Connecting devices: manual test

The Bluetooth code is tested against simulated devices only (see `KNOWN_ISSUES.md`). This is
the flow to go through on real hardware. Run `npm run tauri dev`: the log (debug level) goes
to the terminal and to the webview's console.

## Bluetooth

1. With Bluetooth off, open **Devices**: it says to turn Bluetooth on, and Connect is
   disabled.
2. Turn Bluetooth on: the note goes away and the search starts by itself.
3. On Linux, also try `bluetoothctl power off` / `power on` and `rfkill block bluetooth` /
   `unblock bluetooth` while the page is open.

## Trainer

1. Open **Devices**. It searches while the page is open (**Stop search** / **Search for
   devices** in the header). Pedal for a few seconds if the trainer doesn't show up: many
   only advertise while they're awake.
2. Click **Connect** beside it under **Trainer**. Connecting also sets up the trainer
   (requests control, reads its features and power range); the log shows each step.
3. It shows as **Connected**, with its power and cadence updating as you pedal.
4. Connecting another trainer replaces this one. **Disconnect** releases it (sends Reset).

## Heart rate monitor

1. Wear the strap: most only advertise while they detect a heartbeat.
2. Click **Connect** beside it under **Heart rate monitor**.
3. It shows as **Connected** with the heart rate, about once a second.
4. It stays connected when a trainer connects or a workout starts or stops. **Disconnect** or
   quitting the app disconnects it.

## Riding

1. Set your FTP under **Profile**, then pick a workout in the **Library** and click **Ride**.
2. **Start**: the trainer holds each block's target power (ERG). Check that the resistance
   changes at each block, and that the ride screen's power follows the target.
3. Change the intensity (the bar at the bottom, or ↑/↓): the trainer follows within a second.
4. Pause and resume with Space, and with the trainer's own buttons if it has any.
5. A free ride block releases the target: the trainer simulates a flat road, or goes to its
   lowest resistance level if it can't.
6. After the end, the summary shows the ride, and it is in the **Calendar**.

## Dropped connections

1. During a ride, switch the trainer off or walk the strap out of range: the device shows as
   **Reconnecting**, and the ride goes on.
2. Switch it back on: it reconnects by itself, and the trainer gets the current target again.

## Reconnecting at startup

1. Quit with both devices connected, then start Fliets again with them switched on.
2. **Devices** shows each as **Looking for it** and connects it once found. It tries every
   5 s for 2 minutes, then says the device wasn't found.
3. **Stop looking** ends the search for that device.
