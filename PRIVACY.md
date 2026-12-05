# Fliets – Privacy Policy

_Last updated: 5 December 2026_

Fliets is a desktop app that controls smart bike trainers and heart rate monitors over
Bluetooth. It runs on your computer and has no server of its own: the developer receives none
of your data.

## What Fliets stores, and where

Everything stays on your computer, in the app's data folder:

- your profile (name, weight, FTP, display settings),
- your workouts, planned workouts and completed rides (power, cadence, speed, heart rate),
- the Bluetooth devices you last connected, to connect them again at startup.

If you connect intervals.icu, its access token is kept in your operating system's keychain.

## intervals.icu

Only if you choose to connect your intervals.icu account, Fliets:

- reads and writes the planned workouts in your intervals.icu calendar (name, date and the
  workout), to keep them in step with Fliets' calendar,
- uploads the rides you do from then on as activities (a FIT file with power, cadence, speed,
  heart rate, the workout's name and your FTP).

It asks only for the `ACTIVITY:WRITE` and `CALENDAR:WRITE` permissions. What intervals.icu does
with the data is covered by its own privacy policy: https://intervals.icu/privacy-policy/

Disconnecting in Fliets (Profile → intervals.icu → Disconnect) ends Fliets' access at
intervals.icu and deletes the token from your keychain. You can also remove Fliets' access at
any time in intervals.icu's settings.

## No tracking

Fliets has no analytics, ads or crash reporting, and shares nothing with third parties.

## Deleting your data

Delete rides, plans and workouts in the app, or uninstall it and remove its data folder.

## Contact

Questions or requests: https://github.com/lyynsch/fliets/issues
