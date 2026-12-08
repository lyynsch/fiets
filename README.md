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
| 📚 **Workout library** | Import `.zwo`, `.mrc`, `.erg` or FIT workout files or build workouts in the editor (steady blocks, ramps, intervals, free ride, repeat groups, cadence targets, power in % of FTP). Each has a category, tags and a power profile. Search, filter and group the library. |
| 📅 **Calendar** | Plan workouts for a day, see planned workouts (with their power profile) and completed rides together by month or as a list, drag plans to another day, add notes, see what's done or missed. |
| ⏱️ **Riding** | Power against target, interval and total time remaining, heart rate and cadence, a live chart, pause and resume, and an intensity bar that scales the whole workout up or down in 1 % steps (also with the arrow keys; Space pauses). |
| 💾 **Rides aren't lost** | The ride is written to disk every second, and a ride interrupted by a crash or power cut is recovered the next time Fiets starts. |
| 📈 **Ride history and stats** | Distance, average, maximum and normalized power, intensity factor, TSS, work in kJ, heart rate and cadence, with a chart of the ride. After each ride you say how hard it felt (easy, moderate, hard, very hard). |
| ☁️ **intervals.icu** (optional) | Uploads your rides as FIT activities (with how hard they felt as their RPE) and syncs planned workouts with your intervals.icu calendar in both directions. |
| 🔄 **Sync between devices** (optional) | Your library, plans and profile the same on all your devices, through your own Google Drive, or a folder that iCloud Drive or Syncthing keeps in step. No Fiets server; edits made offline on two devices merge. Not in a release yet (see [`LIMITATIONS.md`](LIMITATIONS.md)). |
| 🌗 **Light and dark mode** | Follows the system, or switch it in the sidebar (on a computer). |

Control is **ERG mode only**: the trainer must accept power targets. Between targets (free
ride, pause) it is set to a flat road (or its lowest resistance, if it can't simulate one);
there is no slope simulation, resistance-level workout or virtual shifting yet. What else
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

### Prerequisites

- [Rust](https://rustup.rs) 1.89 or newer
- [Node.js](https://nodejs.org) 18 or newer, with npm
- The system packages Tauri needs on your platform: see
  [Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/)
- On Linux also D-Bus headers and BlueZ for Bluetooth, for example on Debian/Ubuntu
  `sudo apt install libdbus-1-dev pkg-config bluez`, or on Fedora
  `sudo dnf install dbus-devel pkgconf-pkg-config bluez`

### Run

```sh
npm install
npm run tauri dev      # run with hot reload (uses its own database, fiets-dev.db)
npm run tauri build    # build an optimized app and installers into target/release/bundle/
```

### intervals.icu

Connecting to intervals.icu needs an OAuth client id, compiled in at build time. Put it in a
`.env` at the repo root (copy `.env.example`; `.env` is gitignored), or set it for one build:

```sh
FIETS_INTERVALS_CLIENT_ID=<client id> npm run tauri dev
```

Without it, everything else works, and the profile page says that this build can't connect to
intervals.icu. To get a client id for your own build, apply at
[intervals.icu/oauth/apply](https://intervals.icu/oauth/apply) with the redirect URI
`http://127.0.0.1:41827/intervals/callback` (that port exactly: Fiets listens on it while you
sign in). Fiets signs in with the authorization code flow and PKCE, so it needs no client
secret.

The access token is kept in the operating system's keychain. On Linux that needs a Secret
Service such as GNOME Keyring or KWallet.

### Cloud storage for syncing

Syncing through Google Drive needs Fiets's registration with Google, compiled in the same way:
`GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` in `.env`, or `FIETS_GOOGLE_CLIENT_ID` and
`FIETS_GOOGLE_CLIENT_SECRET` in the environment. Without them Google Drive isn't offered; a
folder is, on desktops, always. To register your own build in the
[Cloud Console](https://console.cloud.google.com/apis/credentials): enable the Drive API, create
an OAuth client of type "Desktop app" and add the scope
`https://www.googleapis.com/auth/drive.appdata`. The sign-in comes back to `127.0.0.1` on any
free port, which desktop clients accept. The client secret isn't secret in a desktop app;
Google relies on PKCE.

## Using Fiets

1. **Profile**: set your FTP and weight first. Workouts are written in % of FTP, so the FTP
   decides the watts you ride.
2. **Devices**: turn Bluetooth on and open the device page. Fiets searches while the page is
   open; pick your trainer and your heart rate monitor. Most heart rate straps only advertise
   while you wear them.
3. **Library**: import a workout file (`.zwo`, `.mrc`, `.erg` or `.fit`) or create a workout.
4. **Ride** a workout from the library, or plan it on the **calendar** and ride it from there.
   The ride screen shows your targets; the trainer holds the power for you.
5. After the ride, its summary and stats are in the calendar, and it is uploaded to
   intervals.icu if you connected it.

### Workout files

Fiets reads Zwift's `.zwo` XML format (example: [`assets/workouts/sample.xml`](assets/workouts/sample.xml)).
Supported blocks: `SteadyState`, `Ramp`, `Warmup`, `Cooldown`, `IntervalsT`, `FreeRide` and
`MaxEffort` (ridden as free ride), with optional `Cadence` / `CadenceResting`. Text events are
ignored; a file with any other block is rejected with its line number.

It also reads, told apart by their content rather than their name:

- **`.mrc` and `.erg`** course files (TrainerRoad, Golden Cheetah and many others): steps and
  ramps, in % of FTP (`.mrc`) or in watts (`.erg`).
- **FIT workout files** (Garmin, Wahoo, TrainingPeaks): timed steps with a power target in % of
  FTP or in watts (a range is ridden at its middle), an optional cadence, repeat steps. A step
  without a target is ridden as free ride. A file with a step Fiets can't run (a power zone, a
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
change and a snapshot now and then; of a ride only its summary goes, its recording stays on the device. The first start after updating to a version
with syncing keeps a copy of the database beside it (`fiets.db.v1-backup-<time>`).
What Fiets stores and sends is described in the [privacy policy](PRIVACY.md).

## Development

| Task | Command |
|---|---|
| Run the app (Vite + Rust, hot reload) | `npm run tauri dev` |
| Type-check and build the frontend | `npm run build` |
| Lint the frontend | `npm run lint` |
| Frontend tests (Vitest) | `npm test` |
| Check / lint Rust | `cargo check` / `cargo clippy` |
| Rust tests | `cargo test` |
| All backend checks, incl. architecture rules | `devtools/verify_backend.sh` |

### Debugging on Android

Building the APK needs a JDK 21 (`JAVA_HOME`), the Android SDK (`ANDROID_HOME`) and its NDK
(`NDK_HOME`): `npm run tauri android build -- --debug --apk --target aarch64`. With the phone
connected over USB (developer options → USB debugging):

- `npm run tauri android dev` installs and starts the app with hot reload.
- `adb logcat | grep -iE 'fiets|btleplug|AndroidRuntime|DEBUG'` shows the Rust log, a Java
  crash's stack trace (`AndroidRuntime`) and a native one (`DEBUG`).
- `chrome://inspect` in Chrome on the computer opens DevTools for the app's page in a debug
  build: the frontend's console, which also gets the Rust log, and its network calls.

### How it's built

- **Frontend** (`src/`): React 18, TypeScript and Vite, with Chakra UI v3, TanStack Query,
  React Router and Recharts.
- **Backend** (`src-tauri/`): a [Tauri v2](https://v2.tauri.app) app in Rust on `tokio`. Only
  its command and app layers know Tauri; the domain logic lives in five crates that don't:

| Crate | What it does |
|---|---|
| [`fiets-ftms`](crates/fiets-ftms) | The Bluetooth protocols over `btleplug`: FTMS (control point, Indoor Bike Data, status) and the Heart Rate Service, with link supervision and reconnects |
| [`fiets-workout`](crates/fiets-workout) | Reading `.zwo`, `.mrc`, `.erg` and FIT workouts, turning workouts into timed targets, the runner, the recorder, ride stats and FIT export |
| [`fiets-store`](crates/fiets-store) | The SQLite database: library, plans, history, profile, crash recovery, and merging other devices' changes |
| [`fiets-intervals`](crates/fiets-intervals) | intervals.icu: OAuth, calendar, uploads and the sync rules |
| [`fiets-cloud`](crates/fiets-cloud) | Your own storage for syncing between devices: Google Drive (OAuth) or a folder |

Each crate builds and tests without Tauri, e.g. `cargo test -p fiets-workout`.

More detail:

- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md): the backend's structure (with a diagram of
  how the parts connect), state, concurrency, data flows and database design
- [`CLAUDE.md`](CLAUDE.md): a file-by-file map of the code and the project's conventions
- [`.claude/rules/`](.claude/rules): coding conventions, and the FTMS protocol notes in
  [`bluetooth.md`](.claude/rules/bluetooth.md)
- [`KNOWN_ISSUES.md`](KNOWN_ISSUES.md): known bugs and deviations from the specifications
- [`LIMITATIONS.md`](LIMITATIONS.md): what Fiets doesn't do, or not yet

### Testing without hardware

Most of the Bluetooth stack is tested against fakes: a simulated FTMS trainer that checks
requests against the specification, a fake GATT peripheral that can drop its link, and scripted
adapter states. The database is tested against real SQLite files, including a test that kills a
recording process and checks that at most about a second of the ride is lost. Anything that
needs a real trainer or strap can't be covered this way; reports from real hardware are very
welcome.

The FTMS specification isn't in the repository, as it is Bluetooth SIG proprietary. Download
"Fitness Machine Service 1.0" from the
[Bluetooth SIG](https://www.bluetooth.com/specifications/specs/) and save it as
`docs/FTMS_v1.0.pdf` if you work on the protocol.

## Contributing

Bug reports, hardware test results and pull requests are welcome in
[GitHub issues](https://github.com/lyynsch/fiets/issues). If your trainer or strap behaves
oddly, say which model it is and include the log that `npm run tauri dev` prints in the
terminal if you can.

## License

Fiets is released under the [MIT License](LICENSE).
