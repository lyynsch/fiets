<div align="center">

<img src="assets/icon.svg" alt="" width="112">

# Fiets

**Structured indoor cycling workouts on your smart trainer, on your own machine.**

Fiets connects to your trainer and heart rate monitor over Bluetooth, rides structured workouts
in ERG mode, records every ride and keeps your plans in step with
[intervals.icu](https://intervals.icu). No account, no server, no tracking.

**[⬇ Download the latest release](https://github.com/lyynsch/fiets/releases/latest)** for Linux
(.deb, .rpm, .AppImage) or Android (APK)

[![Release](https://img.shields.io/github/v/release/lyynsch/fiets)](https://github.com/lyynsch/fiets/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-Linux%20%C2%B7%20Android-lightgrey)
![Status](https://img.shields.io/badge/status-early-orange)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2-24C8DB?logo=tauri&logoColor=white)](https://v2.tauri.app)
[![Rust](https://img.shields.io/badge/Rust-1.89+-000000?logo=rust)](https://rustup.rs)

<img src="docs/screenshots/desktop-ride.png" alt="The ride screen: power against target, interval and total time left, heart rate, cadence, a live chart of the workout and the intensity bar" width="900">

</div>

> [!WARNING]
> **Early.** Fiets is under active development, and v0.1.0 is its first release. The
> Bluetooth code follows the specifications and is tested against simulated devices. It has connected to a real trainer and heart rate strap (on Android), but
> a whole ride on real hardware hasn't been checked yet. Expect rough edges, and see
> [`LIMITATIONS.md`](LIMITATIONS.md) and [`KNOWN_ISSUES.md`](KNOWN_ISSUES.md).

## Features

| | |
|---|---|
| 🚴 **Trainer control** | Over the standard Bluetooth **Fitness Machine Service (FTMS)**: power, cadence and speed from the trainer, target power sent to it, kept and re-applied when the connection drops and comes back. Pausing or resuming on the trainer pauses the workout. |
| ❤️ **Heart rate** | From any monitor that uses the standard Bluetooth **Heart Rate Service**, connected independently of the trainer. |
| 🔁 **Reconnects at startup** | To the trainer and heart rate monitor you used last time. |
| 📚 **Workout library** | Import `.zwo`, `.mrc`, `.erg` or FIT workout files or build workouts in the editor (steady blocks, ramps, intervals, free ride, a fixed resistance with ERG off for sprints by feel, repeat groups, cadence targets, power in % of FTP). Each has a category, tags and a power profile. Search, filter and group the library. |
| 🧩 **Built-in workouts** | Two or three workouts for every zone, recovery to sprint, each made for the length you pick (in 15-minute steps): the warm-up and cool-down grow within limits, the main set adds reps and sets, and past what the zone sensibly takes the rest is endurance riding. No AI: each length always makes the same workout. Saved or planned, its length stays changeable until you edit its blocks. |
| 📅 **Calendar** | Plan workouts for a day, see planned workouts (with their power profile) and completed rides together by month or as a list, drag plans to another day, add notes, see what's done or missed. |
| ⏱️ **Riding** | Power against target, interval and total time remaining, heart rate and cadence, a live chart, pause and resume, and an intensity bar that scales the whole workout up or down in 1 % steps (also with the arrow keys; Space pauses). Only the interval you're in can be made harder or easier by 5 W (or 5 % resistance) steps (Shift and the arrow keys) skipped (N), made 30 s longer (X), held until you let it go (H), ridden once more with its recovery (R), or ridden with ERG off (E): the trainer holds the resistance you last used and the planned power stays on screen. |
| 💾 **Rides aren't lost** | The ride is written to disk every second, and a ride interrupted by a crash or power cut is recovered the next time Fiets starts. |
| 📈 **Ride history and stats** | Distance, average, maximum and normalized power, intensity factor, TSS, work in kJ, heart rate and cadence, with a chart of the ride and what you changed on the way (intervals skipped, extended, held, repeated or offset, the intensity, pauses). After each ride you say how hard it felt (easy, moderate, hard, very hard). |
| ☁️ **intervals.icu** (optional) | Uploads your rides as FIT activities (with how hard they felt as their RPE) and syncs planned workouts with your intervals.icu calendar in both directions. |
| 🔄 **Sync between devices** (optional) | Your library, plans and profile the same on all your devices, through your own Google Drive, or a folder that iCloud Drive or Syncthing keeps in step. No Fiets server; edits made offline on two devices merge. Not in a release yet, and Google Drive isn't tried yet (see [`LIMITATIONS.md`](LIMITATIONS.md)). |
| 📦 **Your data in open formats** | Export everything at once as a zip: the workouts as `.zwo`, the rides as FIT, and all of it (profile, library, plans, rides with their recordings) as CSV, JSON or XML. |
| 🌗 **Light and dark mode** | Follows the system, or switch it in the sidebar (on a computer). |

Control is **ERG mode**: the trainer must accept power targets. Blocks, or any interval with ERG
turned off while riding, can also hold a resistance instead, if the trainer supports it. Between targets (free
ride, pause) it is set to a flat road, or to its lowest resistance if it can't simulate one.
There is no slope simulation, resistance-level workout or virtual shifting yet. What else
Fiets doesn't do yet is in [`LIMITATIONS.md`](LIMITATIONS.md).

## Screenshots

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/desktop-calendar.png" alt="The calendar by month, with planned workouts and completed rides"><br><sub><b>Calendar</b>: plans and rides by month, time ridden per week</sub></td>
    <td width="50%"><img src="docs/screenshots/desktop-ride-details.png" alt="A completed ride's stats and power chart, opened from the calendar"><br><sub><b>Ride details</b>: stats, chart and intervals.icu upload</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/desktop-library.png" alt="The workout library as cards with power profiles, categories and tags"><br><sub><b>Library</b>: search, filter by category, duration and tags</sub></td>
    <td><img src="docs/screenshots/desktop-editor.png" alt="The workout editor with a power chart preview and the blocks"><br><sub><b>Editor</b>: blocks, ramps and repeat groups in % of FTP</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/desktop-devices.png" alt="The device page with a connected trainer and heart rate monitor"><br><sub><b>Devices</b>: trainer and heart rate monitor, with live values</sub></td>
    <td><img src="docs/screenshots/desktop-library-dark.png" alt="The workout library in dark mode"><br><sub><b>Dark mode</b></sub></td>
  </tr>
</table>

On a phone, the sidebar becomes a bottom bar:

<p align="center">
  <img src="docs/screenshots/phone-ride.png" alt="The ride screen on a phone" width="19%">
  <img src="docs/screenshots/phone-calendar.png" alt="The calendar as a list on a phone" width="19%">
  <img src="docs/screenshots/phone-library.png" alt="The library on a phone" width="19%">
  <img src="docs/screenshots/phone-workout.png" alt="A workout's blocks on a phone" width="19%">
  <img src="docs/screenshots/phone-devices.png" alt="The device page on a phone, in dark mode" width="19%">
</p>

<sub>Screenshots taken with sample data.</sub>

## Requirements

- A smart trainer that supports **FTMS** (most current trainers do; older ANT+-only or
  proprietary-Bluetooth trainers don't) and, optionally, a Bluetooth heart rate monitor.
- A computer or an Android phone (Android 7.0 or newer) with Bluetooth Low Energy.
- Fiets is developed on **Linux**. It is built on cross-platform libraries and should run on
  macOS and Windows, but neither has been tested yet. **Android** is in progress: it has run
  on a Pixel 9a, where it finds and connects a trainer and a heart rate monitor. iOS is planned.

## Download

[Releases](https://github.com/lyynsch/fiets/releases) have Linux packages (`.deb`, `.rpm` and an
`.AppImage`) and an Android APK for 64-bit ARM phones (install it from the phone's browser or
with `adb install`; Android asks you to allow installing from that source). For any other
platform, build Fiets yourself.

## Building from source

You need Rust, Node.js and the system packages Tauri needs; then `npm install` and
`npm run tauri dev`. The details, and how to build with an intervals.icu or Google client id,
are in [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md).

## Using Fiets

1. **Profile**: set your FTP and weight first. Workouts are written in % of FTP, so the FTP
   decides the watts you ride.
2. **Devices**: turn Bluetooth on and open the device page. Fiets searches while the page is
   open; pick your trainer and your heart rate monitor. Most heart rate straps only advertise
   while you wear them.
3. **Library**: pick a built-in workout and its length (Fiets workouts), import a workout file
   (`.zwo`, `.mrc`, `.erg` or `.fit`) or create a workout.
4. **Ride** a workout from the library, or plan it on the **calendar** and ride it from there.
   The ride screen shows your targets; the trainer holds the power for you.
5. After the ride, its summary and stats are in the calendar, and it is uploaded to
   intervals.icu if you connected it.

### Workout files

Fiets reads Zwift's `.zwo` XML format (example: [`assets/workouts/sample.xml`](assets/workouts/sample.xml)).
Supported blocks: `SteadyState`, `Ramp`, `Warmup`, `Cooldown`, `IntervalsT`, `FreeRide` and
`MaxEffort` (ridden as free ride), with optional `Cadence` / `CadenceResting`. Text events
(`textevent`) are shown on the ride screen at their time; a file with any other block is
rejected with its line number.

It also reads, told apart by their content rather than their name:

- **`.mrc` and `.erg`** course files (TrainerRoad, Golden Cheetah and many others): steps and
  ramps, in % of FTP (`.mrc`) or in watts (`.erg`), and the `[COURSE TEXT]` messages.
- **FIT workout files** (Garmin, Wahoo, TrainingPeaks): timed steps with a power target in % of
  FTP or in watts (a range is ridden at its middle), an optional cadence, repeat steps. A step
  without a target is ridden as free ride. A step's name and notes are shown as it starts. A file with a step Fiets can't run (a power zone, a
  heart rate target, a step that lasts until the lap button or a distance) is rejected, naming
  the step.

Watts become % of FTP when the file is imported: of the FTP the `.erg` names in its header, or
else of the FTP in your profile, so set it before importing such a file.

## Your data

Everything is stored locally in a SQLite database in the app's data folder:

| Platform | Folder |
|---|---|
| Linux | `~/.local/share/dev.fiets/` |
| macOS | `~/Library/Application Support/dev.fiets/` |
| Windows | `%APPDATA%\dev.fiets\` |
| Android | the app's private storage, removed with the app |

The intervals.icu access token and the cloud storage's token for syncing are kept in the
operating system's keychain, never in a file. On Android, which has no keychain, they are
encrypted with a key in Android's Keystore and kept in the app's private data.

With syncing on, the profile, library and plans also go to your cloud storage (Google Drive's
hidden app data folder, or `Fiets sync` in the folder you picked), as one file per device per
change and a snapshot now and then. Of a ride only its summary goes; its recording stays on the
device. The first start after updating from v0.1.0 keeps a copy of the database beside it
(`fiets.db.v1-backup-<time>`).

To take your data with you, export it under Profile → Data: a zip with the workouts as `.zwo`
files, the rides as FIT files, and everything as CSV, JSON or XML. The `README.txt` in it explains
the files and their units. A ride recorded on another device is in it without its recording.

What Fiets stores and sends is described in the [privacy policy](PRIVACY.md).

## Development and contributing

- [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md): building, checks and tests, debugging on
  Android, how the code is organised, releasing
- [`docs/CONTRIBUTING.md`](docs/CONTRIBUTING.md): reporting a problem, testing on real
  hardware, sending a pull request

Bug reports, hardware test results and pull requests are welcome in
[GitHub issues](https://github.com/lyynsch/fiets/issues).

## License

Fiets is released under the [MIT License](LICENSE).
