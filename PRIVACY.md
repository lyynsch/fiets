# Fiets – Privacy Policy

_Last updated: 27 December 2026_

Fiets is an app for computers and Android phones that controls smart bike trainers and heart
rate monitors over Bluetooth. It runs on your device and has no server of its own: the developer receives none
of your data.

## What Fiets stores, and where

Everything stays on your device, in the app's data folder (unless you turn on syncing
between your devices, below):

- your profile (name, weight, FTP, display settings),
- your workouts, planned workouts and completed rides (power, cadence, speed, heart rate, what you
  changed during the ride, such as an interval skipped or made longer, and how hard you said a ride
  felt),
- the Bluetooth devices you last connected, to connect them again at startup.

If you connect intervals.icu, its access token is kept in your operating system's keychain. On
Android, which has none, it is encrypted with a key that stays in Android's Keystore and stored
in Fiets' private app data.

On Android 11 and earlier, Fiets asks for the location permission because Android requires it
to search for Bluetooth devices. Fiets doesn't read or keep your location.

## intervals.icu

Only if you choose to connect your intervals.icu account, Fiets:

- reads and writes the planned workouts in your intervals.icu calendar (name, date and the
  workout), to keep them in step with Fiets' calendar,
- uploads the rides you do from then on, and older ones you choose to upload, as activities (a FIT file with power, cadence, speed,
  heart rate, the workout's name, its steps with their targets and when you rode each, and your FTP),
- sets how hard you said an uploaded ride felt as that activity's perceived exertion (RPE),
  and again when you change it.

It asks only for the `ACTIVITY:WRITE` and `CALENDAR:WRITE` permissions. What intervals.icu does
with the data is covered by its own privacy policy: https://intervals.icu/privacy-policy/

Disconnecting in Fiets (Profile → Sync → intervals.icu → Disconnect) ends Fiets' access at
intervals.icu and deletes the token from your keychain (on Android, from the app data). You can also remove Fiets' access at
any time in intervals.icu's settings.

## Syncing between your devices

Only if you turn it on (Profile → Sync → Sync between devices), Fiets copies your profile, your workout
library, your planned workouts (with their links to intervals.icu), a summary of each ride (when
it started and ended, how long, which workout and plan, how hard it felt), the intervals.icu
athlete you connected (id and name, never the token) and each device's name (your computer's
name at first, which you can change) to the other devices you turn it on for. It does that through a cloud storage of your own choice, never through a
server of Fiets':

- **Google Drive**: Fiets asks only for access to a folder of its own (Google Drive's hidden
  app data folder), not to your other files, and asks for your account's name or email address
  to show which account it is. What these services do with the files is covered by their own privacy policies.
- **A folder** on your computer: the files go wherever the program that syncs that folder
  (iCloud Drive, Syncthing, a desktop client) takes them.

The files hold the synced data as JSON and a random id per device. A ride's recording (power,
heart rate, cadence and speed over time) is not synced; it stays on the device you rode on. The storage's sign-in token is kept like the
intervals.icu token: in your operating system's keychain, on Android encrypted with a Keystore
key. Turning syncing off deletes that token; the files stay in the storage, and you can delete them
there yourself (Google Drive: Settings → Manage apps → Fiets → Delete hidden app data; a
folder: its `Fiets sync` folder).

## Exporting your data

Profile → Data → Export writes everything above (except the devices, tokens and sync files) to a
zip file where you choose. It isn't encrypted and includes your heart rate and weight, so mind
where you keep it and who you give it to. Fiets sends it nowhere.

## No tracking

Fiets has no analytics, ads or crash reporting, and shares nothing with third parties.

## Deleting your data

Delete rides, plans and workouts in the app, or uninstall it and remove its data folder. If you
synced, also delete Fiets' files in your cloud storage, as above. A workout or plan deleted on one
device is deleted on the others the next time they sync.

## Contact

Questions or requests: https://github.com/lyynsch/fiets/issues
