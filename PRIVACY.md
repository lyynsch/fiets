# Fiets – Privacy Policy

_Last updated: 6 December 2026_

Fiets is a desktop app that controls smart bike trainers and heart rate monitors over
Bluetooth. It runs on your computer and has no server of its own: the developer receives none
of your data.

## What Fiets stores, and where

Everything stays on your computer, in the app's data folder:

- your profile (name, weight, FTP, display settings),
- your workouts, planned workouts and completed rides (power, cadence, speed, heart rate, and
  how hard you said a ride felt),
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
- uploads the rides you do from then on as activities (a FIT file with power, cadence, speed,
  heart rate, the workout's name and your FTP),
- sets how hard you said an uploaded ride felt as that activity's perceived exertion (RPE),
  and again when you change it.

It asks only for the `ACTIVITY:WRITE` and `CALENDAR:WRITE` permissions. What intervals.icu does
with the data is covered by its own privacy policy: https://intervals.icu/privacy-policy/

Disconnecting in Fiets (Profile → intervals.icu → Disconnect) ends Fiets' access at
intervals.icu and deletes the token from your keychain (on Android, from the app data). You can also remove Fiets' access at
any time in intervals.icu's settings.

## No tracking

Fiets has no analytics, ads or crash reporting, and shares nothing with third parties.

## Deleting your data

Delete rides, plans and workouts in the app, or uninstall it and remove its data folder.

## Contact

Questions or requests: https://github.com/lyynsch/fiets/issues
