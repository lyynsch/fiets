# Development

Building Fiets from source, running its checks and tests, debugging it on Android and finding
your way around the code. How to report a bug or send a change is in
[`CONTRIBUTING.md`](CONTRIBUTING.md).

## Prerequisites

- [Rust](https://rustup.rs) 1.89 or newer
- [Node.js](https://nodejs.org) 18 or newer, with npm (CI uses 24)
- The system packages Tauri needs on your platform: see
  [Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/)
- On Linux also D-Bus headers and BlueZ for Bluetooth, for example on Debian/Ubuntu
  `sudo apt install libdbus-1-dev pkg-config bluez`, or on Fedora
  `sudo dnf install dbus-devel pkgconf-pkg-config bluez`

## Build and run

Run everything from the repository root:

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

The environment variable wins over `.env`. Without a client id everything else works, and the
profile page says that this build can't connect to intervals.icu. To get a client id for your
own build, apply at [intervals.icu/oauth/apply](https://intervals.icu/oauth/apply) with the
redirect URI `http://127.0.0.1:41827/intervals/callback` (that port exactly: Fiets listens on
it while you sign in). Fiets signs in with the authorization code flow and PKCE, so it needs no
client secret.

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

## Checks and tests

| Task | Command |
|---|---|
| Run the app (Vite + Rust, hot reload) | `npm run tauri dev` |
| Type-check and build the frontend | `npm run build` |
| Lint the frontend | `npm run lint` |
| Frontend unit tests (Vitest) | `npm test` |
| End-to-end tests (Playwright: the UI in Chromium against the real backend) | `npm run test:e2e` |
| Check / lint Rust | `cargo check` / `cargo clippy` |
| Rust tests | `cargo test` |
| One crate's tests, without Tauri | `cargo test -p fiets-workout` (or another crate) |
| All backend checks, incl. the architecture rules | `devtools/verify_backend.sh` |

CI (`.github/workflows/ci.yml`) runs the frontend's lint, unit tests and build,
`devtools/verify_backend.sh` and the end-to-end tests on every pull request and every push to
`main`. Before the first `npm run test:e2e`, install Playwright's browser with
`npx playwright install chromium`.

The end-to-end tests run the frontend from Vite in Chromium against a real backend process per
test, each with its own database. Only the file dialog and opening links are stood in for.
Bluetooth isn't set up there, so the device page and riding with a trainer aren't covered.

### Testing without hardware

Most of the Bluetooth stack is tested against fakes: a simulated FTMS trainer that checks
requests against the specification, a fake GATT peripheral that can drop its link, and scripted
adapter states. The database is tested against real SQLite files, including a test that kills a
recording process and checks that at most about a second of the ride is lost. Anything that
needs a real trainer or strap can't be covered this way: the manual script for a session with
real devices is [`HARDWARE_TEST.md`](HARDWARE_TEST.md), and the one for syncing between devices
is [`SYNC_TEST_PLAN.md`](SYNC_TEST_PLAN.md).

The FTMS specification isn't in the repository, as it is Bluetooth SIG proprietary. Download
"Fitness Machine Service 1.0" from the
[Bluetooth SIG](https://www.bluetooth.com/specifications/specs/) and save it as
`docs/FTMS_v1.0.pdf` (gitignored) if you work on the protocol.

## Android

Building the APK needs a JDK 21 (`JAVA_HOME`), the Android SDK (`ANDROID_HOME`) and its NDK
(`NDK_HOME`):

```sh
npm run tauri android build -- --debug --apk --target aarch64
```

`src-tauri/gen/android` is Tauri's Android project, committed. With the phone connected over
USB (developer options → USB debugging):

- `npm run tauri android dev` installs and starts the app with hot reload.
- `adb logcat | grep -iE 'fiets|btleplug|AndroidRuntime|DEBUG'` shows the Rust log, a Java
  crash's stack trace (`AndroidRuntime`) and a native one (`DEBUG`).
- `chrome://inspect` in Chrome on the computer opens DevTools for the app's page in a debug
  build: the frontend's console, which also gets the Rust log, and its network calls.

## How it's built

- **Frontend** (`src/`): React 18, TypeScript and Vite, with Chakra UI v3, TanStack Query,
  React Router and Recharts.
- **Backend** (`src-tauri/`): a [Tauri v2](https://v2.tauri.app) app in Rust on `tokio`. Only
  its command and app layers know Tauri; the domain logic lives in five crates that don't:

| Crate | What it does |
|---|---|
| [`fiets-ftms`](../crates/fiets-ftms) | The Bluetooth protocols over `btleplug`: FTMS (control point, Indoor Bike Data, status) and the Heart Rate Service, with link supervision and reconnects |
| [`fiets-workout`](../crates/fiets-workout) | Reading `.zwo`, `.mrc`, `.erg` and FIT workouts, turning workouts into timed targets, the runner, the recorder, ride stats and FIT export |
| [`fiets-store`](../crates/fiets-store) | The SQLite database: library, plans, history, profile, crash recovery, and merging other devices' changes |
| [`fiets-intervals`](../crates/fiets-intervals) | intervals.icu: OAuth, calendar, uploads and the sync rules |
| [`fiets-cloud`](../crates/fiets-cloud) | The rider's own storage for syncing between devices: Google Drive (OAuth) or a folder |

`devtools/verify_backend.sh` checks the layering: which code may use Tauri, serde, `rusqlite`
and `reqwest`, and that the crates don't depend on the app or on each other where they
shouldn't.

More detail:

- [`ARCHITECTURE.md`](ARCHITECTURE.md): the backend's structure (with a diagram of how the parts
  connect), state, concurrency, data flows and the database's design
- [`CLAUDE.md`](../CLAUDE.md): a file-by-file map of the code and the project's conventions
- [`.claude/rules/`](../.claude/rules): coding conventions for Rust and the frontend, and the
  FTMS protocol notes in [`bluetooth.md`](../.claude/rules/bluetooth.md)
- [`KNOWN_ISSUES.md`](../KNOWN_ISSUES.md): known bugs and deviations from the specifications
- [`LIMITATIONS.md`](../LIMITATIONS.md): what Fiets doesn't do, or not yet
- [`PRIVACY.md`](../PRIVACY.md): what Fiets stores and sends

## Releasing

1. Bump `version` in `src-tauri/tauri.conf.json`, `package.json` and `src-tauri/Cargo.toml`
   (and the lock files: `npm install --package-lock-only`, `cargo check`), through a pull request.
2. Once it is merged, tag main and push the tag: `git tag v<version> && git push origin v<version>`.
3. `.github/workflows/release.yml` builds a draft GitHub release with the Linux bundles (.deb,
   .rpm, .AppImage) and a signed arm64 APK, using the repository secrets
   `FIETS_INTERVALS_CLIENT_ID` (and, optionally, `FIETS_GOOGLE_CLIENT_ID` and
   `FIETS_GOOGLE_CLIENT_SECRET`) and `ANDROID_KEYSTORE_BASE64` / `ANDROID_KEYSTORE_PASSWORD`.
   The APK's signing key is kept outside the repository; losing it means riders have to
   uninstall to update.
4. Watch the run: `gh run watch $(gh run list -w release.yml -L 1 --json databaseId -q '.[0].databaseId')`.
   - **It succeeded:** the workflow has started each Linux bundle on current distributions
     (`devtools/smoke_linux_bundle.sh <image> <bundle>`, which you can run on a bundle too),
     but not on real hardware. Try the draft's files yourself first: start the AppImage (or
     install the .rpm or .deb) on your computer, and install the APK over the last release on a
     phone, which keeps its data only if the signing key matches. Then write the release notes
     over the generated list of pull requests: what changed for riders since the last release
     (new features, fixes, anything they have to do, such as a database migrated on first
     start), and publish the draft:
     `gh release edit v<version> --notes-file <notes.md> --draft=false`.
   - **It failed:** delete the draft and the tag, here and on GitHub
     (`gh release delete v<version> --yes --cleanup-tag && git tag -d v<version>`), fix the cause
     through a pull request, then tag the fixed main with the same version and push it again
     (step 2).

The database schema and the stored formats of v0.1.0 are frozen: a change to them needs a
migration or a new codec version, and the golden files in `crates/fiets-store/tests/fixtures/`
must keep decoding.
