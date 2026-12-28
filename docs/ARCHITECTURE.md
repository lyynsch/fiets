# Backend architecture

How the Rust backend (`src-tauri/` and the crates in `crates/`) is put together: its structure,
how its parts communicate, and the main flows. It describes principles, not individual types;
those are documented in the code. Known bugs and spec deviations are in
[`../KNOWN_ISSUES.md`](../KNOWN_ISSUES.md), what Fiets doesn't do (yet) in
[`../LIMITATIONS.md`](../LIMITATIONS.md), BLE protocol details in
[`../.claude/rules/bluetooth.md`](../.claude/rules/bluetooth.md).

## Contents

1. [Overview](#overview)
2. [Structure](#structure)
3. [Communication](#communication)
4. [State](#state)
5. [Concurrency](#concurrency)
6. [Data flows](#data-flows)
7. [Database](#database)
8. [Error handling](#error-handling)
9. [Testability](#testability)

## Overview

```
 React UI (src/)
   │  invoke(command, args)                        ▲  listen(event)
   ▼                                               │
 commands ──► app layer (session flows) ──► channels ──► emitter tasks ──► emit
   │                                         ▲
   ▼                                         │ (background tasks publish into channels)
 domain: ride, workouts ──► protocol: FTMS / Heart Rate Service ──► btleplug
   │
   ▼
 storage: SQLite (worker thread)
```

- The frontend talks to the backend only through **commands** (request/response) and listens
  to **events** (streams and state changes).
- Commands are thin. Flows that span several services live in the app layer, not in the
  commands and not in the services.
- Nothing below the app layer knows about Tauri or the frontend. Background work publishes
  into channels, and the app layer turns those into events.

## Structure

The repository root is a Cargo workspace: the Tauri app crate (`src-tauri/`) and five
Tauri-free library crates.

| Crate | Responsibility | Knows about |
|---|---|---|
| `fiets-ftms` | The Bluetooth GATT protocols: the Fitness Machine Service (control point, Indoor Bike Data, status) and the Heart Rate Service, the shared link handling and reconnecting | btleplug |
| `fiets-workout` | Workouts without hardware: parsing a workout file, the plan, the runner that sets targets over time, recording a ride | nothing app-specific |
| `fiets-store` | The local SQLite database: the only code that knows SQL and the stored formats | rusqlite, `fiets-workout`'s types |
| `fiets-intervals` | intervals.icu: OAuth sign-in, the calendar's planned workouts, uploading rides, and the rules that keep plans and calendar in step | reqwest; workouts only as .zwo text, rides as FIT bytes |
| `fiets-cloud` | The rider's own cloud storage for syncing between devices: OAuth sign-in to Google Drive, and a flat folder of named files in it (or a local folder another program syncs) | reqwest; files only as names and bytes |
| `src-tauri` | The app: wiring, state, commands, events, device and ride handling | everything above, Tauri |

The app crate is layered:

| Layer | Directories | Role |
|---|---|---|
| Composition root | `lib.rs` | builds everything once at startup, registers commands, runs the exit hook |
| App / IPC | `app/`, `commands/`, `ipc/` | the only code that uses Tauri; commands, cross-service flows, channels and emitters, the wire types |
| Domain | `ride/`, `bluetooth/` | the connected devices, their data, targets, the running workout and its recording |
| Crates | `crates/` | protocol, workout logic, storage |

How the parts connect (an arrow points from a part to what it uses or sends to):

```mermaid
flowchart TB
  ui["React UI (src/)"]

  subgraph app["src-tauri: app layer, the only code that uses Tauri"]
    commands["commands/ + ipc/<br/>commands and wire types"]
    emitters["app/emitters.rs<br/>channels → events"]
    session["app/session/<br/>connect, reconnect,<br/>workouts, shutdown"]
    intervalsService["app/intervals/<br/>IntervalsService"]
    syncService["app/sync/<br/>SyncService"]
  end

  subgraph domain["src-tauri: domain"]
    bluetooth["bluetooth/<br/>adapter, discovery"]
    trainer["ride/ Trainer<br/>data, control, target writer"]
    hrm["ride/ HeartRateMonitor"]
    measurements(["measurements<br/>broadcast"])
    workoutState["ride/ WorkoutState<br/>+ Recordings"]
  end

  subgraph crates["crates/, no Tauri"]
    ftms["fiets-ftms<br/>FTMS, Heart Rate Service"]
    workout["fiets-workout<br/>parser, runner, recorder"]
    store["fiets-store<br/>SQLite"]
    intervals["fiets-intervals<br/>OAuth, sync, uploads"]
    cloud["fiets-cloud<br/>OAuth, cloud folders"]
  end

  devices[("trainer and<br/>heart rate strap")]
  icu[("intervals.icu")]
  storage[("the rider's cloud<br/>storage")]

  ui -- invoke --> commands
  emitters -- events --> ui
  commands --> session
  commands --> intervalsService
  commands --> store
  session --> bluetooth
  session --> trainer
  session --> hrm
  session --> workoutState
  domain -. channels .-> emitters
  trainer --> measurements
  hrm --> measurements
  measurements --> workoutState
  workoutState -- targets --> trainer
  workoutState --> workout
  workoutState -- journal --> store
  intervalsService --> intervals
  intervalsService --> store
  bluetooth --> ftms
  trainer --> ftms
  hrm --> ftms
  ftms --> devices
  intervals --> icu
  commands --> syncService
  syncService --> cloud
  syncService --> store
  syncService -- merged --> intervalsService
  cloud --> storage
```

### Dependency rules

- Imports point down. Nothing below the app layer imports the app layer or uses Tauri.
- Wire types (serde) live only in `ipc/`, each converted explicitly from or to its domain type.
  The domain has no serde, so renaming a domain type never changes the IPC contract.
- The crates can't see the app crate. `fiets-ftms` and `fiets-workout` don't know each other,
  `fiets-store` doesn't know `fiets-ftms`, and only `fiets-store` uses `rusqlite`.
- `fiets-intervals` and `fiets-cloud` know none of the other crates and are the only ones that
  use `reqwest`: workouts reach intervals.icu as .zwo text and rides as FIT bytes, sync files
  reach the cloud as bytes that `fiets-store` encodes; the app crate converts.
- The compiler enforces what it can; `devtools/verify_backend.sh` checks the rest with greps.

## Communication

### Frontend ↔ backend

- **Commands** are `async` and return a result whose error serializes as `{ kind, message }`.
  `kind` is a stable string the frontend matches on.
- **Events** carry everything the backend starts on its own: measurements, device lists,
  workout progress, recording updates, the Bluetooth status and errors from background work.
- For state the UI needs on mount, there is both a command that returns the current value and
  an event for changes. Errors from background work are held until the frontend, already
  listening, takes them once, since an event sent before anyone listens is lost. For a growing stream (the live recording) the command returns a
  snapshot with a sequence number, and the frontend applies only the updates after it.

### Inside the backend

Producers never emit to the frontend themselves. They send into a channel, and one emitter
task per channel forwards each message as an event. The kind of channel follows what the
data is:

| Data | Channel | Why |
|---|---|---|
| A stream with several readers (measurements) | `broadcast` | the UI and each recording read the same values independently; nobody listening is fine |
| The latest state (Bluetooth status, workout progress, desired target, link changes) | `watch` | readers only need the newest value; intermediate ones may be skipped |
| Messages that must each arrive (runner events to the recorder) | unbounded `mpsc` | the recording must not miss one |
| Everything else (discovered devices, errors, live updates, commands to a task) | bounded `mpsc` | back pressure without unbounded memory |
| A consistent answer from a task | one-shot reply | the task answers from its own state, so the answer and its sequence number match |

Producers that must stay responsive (BLE notification handling, the workout runner, the
recorder) never wait for a consumer: they use `try_send`, and a full channel drops a message
instead of stalling the producer. Where a dropped message matters, the consumer can tell
(a gap in a sequence number) and fetch a snapshot again.

## State

- Everything is created and registered once, at startup. Nothing is added to the app state
  later.
- Services that may be missing or replaced (the Bluetooth context, discovery, the connected
  trainer, the connected heart rate monitor) live in a **slot**: a lock around an optional,
  cheaply cloneable handle. Readers take a clone and release the lock right away. A slot that
  is created on first use is retried after a failure. Each slot publishes its changes, so tasks
  can follow what it holds.
- A service is fully set up before it goes into its slot, and replacing it is one step, so a
  command never sees a half set up device.
- The slot is the only record of the connected device. "Is this device connected?" has one
  answer, used by every command and event.
- The trainer and the heart rate monitor are independent: connecting or replacing one never
  touches the other or the running workout's recording of it.
- The store's repositories are always present. While the database can't be opened, their
  calls fail and the next call tries again.

## Concurrency

- One tokio runtime, Tauri's. Tasks started during setup use Tauri's spawn API (setup runs
  outside a tokio context); everything else uses `tokio::spawn`, so tests can run the same
  code on their own runtime with paused time.
- Every long-lived task has an owner and a cancellation token. Tasks that hold a device's
  resources are awaited by its shutdown (with a time limit, then aborted); the others stop
  cooperatively when their token is cancelled.
- A device's tasks share one parent token, so shutting the device down stops all of them
  first, before it disconnects, and they can't reconnect behind its back. A closed service
  refuses every later call, also through clones handed out earlier.
- Every Bluetooth call has a timeout, so a hanging adapter or device can't hold a lock or a
  command forever.
- Locks: tokio locks where a guard is held across an `.await`, `std` locks for small state
  that never is. Where a type takes more than one lock, the order is documented beside it.
- The database runs on its own OS thread, so SQLite's blocking calls never block the runtime.

## Data flows

### Startup and exit

At startup, setup creates the channels and the emitter tasks, opens the store (which returns at
once; the file is opened on first use), and starts two one-shot tasks: one that opens (and
if new, creates) the database and recovers recordings an earlier run didn't finish, and one that sets
up Bluetooth, trying again periodically while that fails. Their failures become error events;
neither holds up the window. Once set up, one task reads the adapter's events for the life of
the app: the Bluetooth status follows them (and is read again periodically, for changes that
send none), discovery gets the devices seen while it runs, and the link supervisors get the
disconnects. If the events end, the task asks for them again a little later. Then the trainer
and the heart rate monitor of the last run are connected again (see below). When the recovery
brought rides back, the frontend asks once how many and tells the rider; the command waits for
the recovery, which may still run while the window loads.

On exit, the exit hook waits a bounded time for an orderly shutdown: close the device slots to
new connects (waiting briefly for one in progress, which then shuts its device down instead of
storing it), stop the workout, release and disconnect the trainer, disconnect the heart rate
monitor, wait briefly for the recordings to reach the database (handing what didn't to a
fallback file), and stop discovery.

### Discovering and connecting devices

Discovery takes the devices the adapter sees while it scans (each looked up at most every
couple of seconds, however often it advertises), keeps only fitness machines (indoor bikes)
and heart rate monitors, and passes them on with their kind, and says when it stops. An
emitter keeps the list and sends it when it changes, or when a known device connects or
disconnects; it also keeps the last one sent, for a page that loads afterwards. A device not seen for a minute of scanning leaves the list, unless it is in use
(a connected device stops advertising); while discovery is stopped, nothing ages. Commands that need Bluetooth fail
right away while it is off or not allowed, instead of running into a timeout; when it comes
back on, scanning resumes by itself.

Connecting replaces what the slot holds: shut down the old device, connect, find the service,
set it up, put it into the slot. The scan pauses while any connect runs, the link supervisor's
reconnects too: BlueZ starts no connection while its discovery runs. BlueZ's connect also
discovers the services, which a device at a slow connection interval takes far longer for
(a heart rate strap at 2 s: 37 s), so a link that is up is kept and waited for rather than
dropped and started again. Any other failure along the way disconnects the device again. A
device already in use as the other kind is refused before anything changes, so its link stays
up.

The database remembers the device last connected as each kind; disconnecting one on purpose
forgets it. At startup, a task scans and tries to connect each remembered device again, every
few seconds for two minutes, so one switched on a little after the app still connects. It
only fills an empty slot: before it starts, and again before it stores the device, it checks
that the slot hasn't changed. A device the rider connected meanwhile wins, and the
reconnected one is shut down. Its failures are only logged.

### Ride data and heart rate

Each device's link has one notification session that routes incoming notifications. The
trainer's Indoor Bike Data and the monitor's heart rate are parsed, turned into the same
domain measurement (a value the device didn't send is absent, never zero) and published to
the measurement broadcast. The UI's emitter and each workout's recorder read it independently,
so recording doesn't depend on the UI or the wire format.

### Reconnecting

A supervisor per device checks the link periodically, and acts at once on the adapter's
report that the device disconnected. When it drops, the supervisor reconnects with backoff;
when a link comes back without a session, it adopts it. A reported drop resets the link even
if it is back already, so a link that dropped and came back between two checks isn't taken for
the old one. Every new link is
announced, and the parts that depend on it (subscriptions, the current target) set themselves
up again.

### Setting targets

Callers (the workout, the POC command) only set the desired target, which never waits for
Bluetooth. One task per trainer applies the latest desired target through the control point,
retries failures with backoff, reports only the first error of a streak, and applies the target
again after a reconnect or when control was lost. Leaving a target releases the trainer to a
free ride but keeps control; Fiets gives control back (Reset) only when it disconnects from the
trainer.

### Workouts

A workout file is parsed once when imported and stored in the library. Fiets reads .zwo,
.mrc, .erg and FIT workout files, told apart by their content, not their name. Powers in watts
(.erg, FIT) become fractions of FTP when imported: the .erg's own FTP if it gives one, else the
profile's, so a later change of FTP scales them like any other workout. A workout can also be
made or changed in the editor; its blocks are validated before they are stored (imported
files aren't held to those rules). Blocks may sit in repeat groups and carry a cadence target,
which the rider is shown and the trainer never gets. Cues (a file's text events, `[COURSE
TEXT]` or a FIT step's name and notes) are kept with the top-level block they fall in, at an
offset into it, so they move with the block in the editor and are written back into the .zwo
sent to intervals.icu; a ride's record doesn't keep them. Selecting a workout
loads it; starting it builds a plan for the rider's FTP (repeat groups unrolled) and runs it
on the trainer's target writer. The runner keeps one clock, sets each segment's target at its
boundary (adjusted by the current intensity, and by the offset the rider gave this step),
reports the segment's cadence target, and
handles pause, resume, stop, skips and intensity changes. A step is what the rider sees as an
interval: a steady block, a whole ramp, one on or off part. A skip moves the clock to the next
step's start, so the clock is the place in the workout, while a recording's workout time stays
the time ridden; the recording keeps each skip, from which the live chart places its points. A
skip and an offset name the step they mean, so one sent late doesn't hit the next one. A
skip within a second of a step following another is ignored, as the second tap of a double tap,
or a tap meant for a step that just ran out, may already name the next step, and the last step
can't be skipped, as that would end the workout. The rider can also add to the plan
while riding it: more time in a step, a step held until they let it go (time added as it passes,
so the time left stands still), or a step once more, with the rest of its round when it is in an
interval block or a repeat group. None of these begins within that first second of a step either,
as the added time can't be taken back. The runner changes its own copy of the plan, only from the
present moment on, so the place in the workout stays the time ridden plus what was skipped, and
the recorded times need nothing new; the status lists the steps as they are once they differ from the
workout's, and the UI lays its shapes out by that list. An offset leaves a target that has power at
least 1 W, also when the intensity goes down after it. The rider can also turn ERG off for a
step that has a power target: the trainer then holds a resistance, and the status keeps telling
the power planned. The power and the resistance each have their own offset, and an offset says
which it is for, so one sent late never turns watts into percent. The runner also reports the
cue shown: from its time for its duration, or 10 s, until the next, but not past a skip. Pauses and
resumes pressed on the trainer reach the runner the same way, and so do the automatic ones:
the workout waits for the rider to pedal and pauses a few seconds after they stop, from the
trainer's measurements, but never resumes a pause of the rider's. The workout's progress is
published as the latest state, so the UI follows the workout rather than its own buttons.

### Recording

Each workout gets a recorder, started before the runner so nothing is missed. It stamps every
measurement and runner event (the targets, pauses, and what the rider did to an interval, with
the interval it was for, which the history shows on the ride's chart), sends it to the UI at once, and writes it to a journal in the
database about once a second and after each pause, resume, intensity change or change of an
interval. While the
database fails it keeps everything in memory and tries again less often. At the end it writes
the completed record in place of the journal. If the app dies, the next start rebuilds the
record from the journal with the same code the recorder uses. A workout never waits for the
database.

### intervals.icu

Connecting is OAuth 2 with PKCE (no client secret in the app): the browser opens intervals.icu's
sign-in, comes back to a listener on 127.0.0.1 (a fixed port, as registered), and the code is traded for a token. intervals.icu
issues no refresh token; the token lives in the OS keychain, never in the database. The
database keeps the account (whose the links are), each plan's link to its event, and the
upload queue.

One background loop (`IntervalsService::run`) does all the network work, one round at a time:
the uploads every minute, and the plans every 30 minutes, after connecting, a few seconds
after a plan or library change, and when the rider asks. A ride that ends wakes it too. The
frontend follows `INTERVALS_STATUS`; a new `revision` in it means a round changed the plans or
the uploads, and the frontend reloads them.

| Question | Decision | Why |
|---|---|---|
| What is uploaded | Every ride started since connecting; older ones when the rider asks | Connecting shouldn't flood the account with the history; one button covers the rest. |
| Upload format | FIT, written by `fiets-workout` (a record per second, pauses as timer events, the workout's steps with their targets, a lap per step ridden, indoor cycling) | What intervals.icu reads best, compact, and no dependency. |
| Upload duplicates | The queue row says uploaded; intervals.icu also recognizes the same file | A retry after a lost answer finds the activity already there. |
| A ride for a plan | Uploaded with the plan's event as `paired_event_id` | intervals.icu marks its planned workout done. |
| Workouts both ways | As .zwo: Fiets writes one (`to_zwo`) and lists events with `ext=zwo` | One format Fiets already parses; one call lists the calendar with its workouts (the default rate limit is 100 calls a day per rider). |
| Which events | Ride sports with steps Fiets can run; others are counted and left alone | Fiets can't ride a run, an HR-only or a text-only workout. |
| A workout from intervals.icu | The plan's own copy (`plan_only`), not in the library | The library stays the rider's; rides keep the name they were ridden under. |
| The same workout written differently | Compared by targets over time (`same_targets`), not by blocks | intervals.icu writes its own .zwo; a moved plan shouldn't lose its library workout. |
| What changed | Per plan, what both sides last agreed on: the day, a fingerprint of name and .zwo, the event's `updated` | A change on either side shows without a change log. |
| A conflict | intervals.icu wins | It is where a coach plans, and its change is the one the rider can't see in Fiets. |
| Deletes | Deleted in Fiets: the event id waits in a table until deleted there. Deleted there: the plan goes, its rides stay | Both ways, and a delete survives a failed round. |
| Days | The rider's time zone: an event's day is a plan at the start of that day | That is how the calendar makes plans. |
| Notes | Stay in Fiets | intervals.icu's description of a planned workout is its workout text. |

### Syncing between devices

Opt-in, and without a server of Fiets's: each device writes its changes as files into the
rider's own cloud storage (Google Drive's app data folder, which Fiets alone sees, or a folder on the computer that iCloud Drive, Syncthing or a sync client keeps in step)
and merges the other devices' files. Each device writes only its own files
(`fiets-v1-<site>-<seq>.changes.json`, read in order; a gap waits), so any storage works without
locks, a synced folder too. What it doesn't do yet is in `LIMITATIONS.md`, what it does wrong
in `KNOWN_ISSUES.md`.

What syncs: the profile, the library (workouts, tags, a plan's own workouts), the plans with
their intervals.icu links, the intervals.icu events waiting to be deleted, the rides' summaries
(keyed by the recording id), the intervals.icu athlete and the devices' names. What stays on the
device: a ride's recording (a synced ride has `recorded_here = 0` and no data), the uploads,
the tokens (the storage's refresh token in the OS keychain, access tokens in memory) and the
last Bluetooth devices. Rows are matched by a key every device agrees on, never the local
integer id: a plan's `plan_key`, a workout's `sync_id` (`file:<hash>` for an import, so one file
imported on two devices is one workout).

The model is cr-sqlite's (a CRDT per field), in plain SQL in `fiets-store`: the synced tables'
triggers record each local change in `sync_clock`, a row per field group with a version from a hybrid logical clock
(`sync_state.hlc`: wall ms × 65536 plus a counter, raised past every version merged, so an edit
is always later than what the device has seen). Merging keeps the higher version, a tie goes to
the greater site id (random per database), so every device ends with the same value whatever
order files arrive in, and the latest edit wins. A row's existence is a field of its own, a
causal length (odd while it exists): a delete wins over an edit made before it was seen. A merge writes the peer's changes into the clock first, then each touched
row from the clock into its table, with the triggers switched off (`sync_state.applying`).

`SyncService::run` runs a round (`app/sync/engine.rs`) at startup, a few seconds after a local
change (it polls the clock's version every 5 s, so every write path counts), every 3 minutes,
and when the rider asks. A round lists the folder, merges each other device's new files in
order, uploads this device's changes since the last upload as its next file, and now and then
writes a snapshot. Rounds wait while a workout runs (`pause_while`). Before merging, a round
deletes and skips the files of devices removed elsewhere, and checks for a file under this
device's id that it didn't write (a copied database: it takes a new site id and uploads
everything again; one it can't read, half there or damaged, holds the round back instead, and is
deleted and written again once it has stayed the same for an hour); a device that finds itself removed turns syncing off and starts over as a
new one. The frontend follows `SYNC_STATUS` (the devices, a profile to choose after
connecting, paused); a new `revision` means another device's changes were written here, and it
reloads everything.

A workout's blocks, format and duration are one field group, so blocks are never mixed from two
edits. When two devices pulled one intervals.icu event as two plans, the plan with the smaller
key stays. Each device signs in to intervals.icu for its own token; a plan made on another
device isn't created there for an hour (`HOLD_BACK_MS`), but is linked by its `external_id` if
the event exists, and links of another athlete than the account's are dropped. Every 7 days or
50 files a device writes a snapshot of everything merged and deletes its files up to the
snapshot before. Turning sync off forgets the storage and the token and keeps the data and the
files. cr-sqlite itself isn't used: it needs a nightly toolchain and a native extension per
platform, looks unmaintained, and its CRRs allow neither UNIQUE keys nor foreign keys.

### Exporting the data

`export_data` writes one zip (`app/export/`): every workout as .zwo and every ride recorded here
as FIT, for other apps, and everything as CSV, JSON or XML. JSON is the wire types of `ipc/` as
they are, and XML the same tree as elements, so a new field is in both by itself; the CSV
columns are written by hand (`app/export/csv.rs`) and need it added. Text in them that starts like
a formula gets an apostrophe before it, as it may come from someone else's workout file. Rides are read, encoded and
compressed one at a time, off the async threads, so a long history doesn't fill the memory or
hold up a ride. The zip is written without seeking, for Android's `content://` files; a path is
written beside its place and moved there once complete. A workout or recording this version
can't read is left out and counted in the answer.

## Database

One SQLite file in the app data folder keeps the workout library, the rider's profile, the
planned and the completed workouts, the devices last connected, and the links to intervals.icu
with the upload queue (a separate file in debug builds). A database problem never panics or exits
the app and never holds up a workout: the error is reported, the ride goes on, and the call is
repeated.

| Question | Decision | Why |
|---|---|---|
| Driver | `rusqlite` with SQLite compiled in | Every platform, mobile included, runs the same SQLite. An async driver would run SQLite on a thread anyway and costs many more dependencies; SQL from the frontend would spread database access through the code. |
| Connections | One, owned by a worker thread; each call is one transaction | SQLite has a single writer anyway, and every access goes through one place. |
| Retries | Transient errors retried by policy (short for commands, long for the recorder); a command waits a bounded time for each attempt; write jobs are idempotent | A commit that failed may still have gone through, and a command must answer even while a slow job runs. |
| Schema | One version, created in one transaction and tracked with `user_version`; version 1 released with v0.1.0, so a change is a hand-written migration (`schema.rs`: `MIGRATIONS`, all in one transaction, a `VACUUM INTO` backup copy of the file first). Version 2 added syncing, version 3 the built-in workouts' link, version 4 a workout's cues (a group added to a synced table says its version, so an older migration makes the same triggers as when it was released) | Riders' databases must survive an update. Small, with no dependency that dictates the Rust or rusqlite version. |
| Stored format | Versioned JSON beside a format version; each version frozen, with a golden file | Readable data, and old rows keep decoding. |
| Three representations | A domain type, a storage DTO and an IPC DTO | Neither the code nor the IPC contract can change a stored format by accident. |
| Duplicate imports | Keyed on a hash of the file's bytes | Stable across renames and format changes. |
| Missing values | Absent, not zero | A 0 W the trainer never sent is wrong data. |
| A planned or completed workout's name | The library workout's, through the link; none once it is deleted | One name to rename; the ride's record still holds the workout as ridden. |
| Live charts | The recording itself, streamed | Charts built from the raw events would lose their history and know nothing of pauses. |
| Chart time | Workout time, computed in the backend | Points line up with the planned blocks. |
| Ride stats | Computed from the record when a ride is opened, not stored | Nothing to keep in step when the formula changes; the list doesn't show them yet. Summary columns can come when it does. |
| Whether a plan was missed | Not stored; worked out in the frontend from the plan's rides and today | It depends on the rider's day and time zone, which the frontend knows. |

What survives a failure:

| What happens | What survives |
|---|---|
| The database fails during the ride | Everything, kept in memory and written later |
| The file is set aside during the ride | Everything: the recorder keeps every event and files the recording again in the new database |
| A database job panics | Everything: rolled back and repeated (needs `panic = "unwind"`) |
| A crash or SIGKILL | The journal up to the last flush (about 1 s lost), recovered on the next start |
| A power cut | Everything up to the last commit |
| A damaged file, found when opening or by any later call | Set aside (never deleted) and reported; a new database takes its place |
| A database from a newer Fiets, or another program's file | Left alone; the store is unavailable |
| The database still down at exit | The record, in a fallback file imported on the next start, which tells the rider |

## Error handling

- Each module has its own `thiserror` enum; they convert into the app's error with `?` at the
  app layer, which gives each a stable `kind` for the frontend.
- Commands return errors. Background tasks have no caller: they log, and when the user should
  know, send the error to the error channel, which becomes an event. A task that retries
  reports the first failure of a streak, not every attempt.
- `unwrap`/`expect`/`panic!` are denied outside tests. A panic hook logs as a last resort, and
  a panic in a spawned task ends only that task.

## Testability

- The domain and the protocol code are generic over small traits at the hardware and network
  boundaries (a GATT peripheral, a device connector, an adapter's event source, a control point
  transport, a target sink, a recording journal, the intervals.icu API, the cloud folder, the token vault). The app uses the real implementation; tests use fakes
  from each crate's `testing` module, behind a `testing` feature.
- Time-dependent logic (backoff, the runner's clock, the recorder's flushes) runs on tokio
  time, so tests pause and advance it. The database is tested against real SQLite files in
  real time.
- The journal fake and the database journal pass the same test suite, so the fake behaves like
  the real thing.
- The e2e tests (`e2e/`) run the UI in a browser against the real backend. `build_app` builds
  the app on any Tauri runtime, so a test server (`src-tauri/src/e2e.rs`, feature `e2e`) builds
  it on Tauri's mock runtime, without a window, with its own database, intervals.icu
  unconfigured and no Bluetooth at startup, and runs each command through Tauri's own IPC. A
  shim in the page sends `invoke` to it over HTTP and polls its events. Only the OS's file
  dialog and browser are stood in for, by the test.

Adding a command end to end: `.claude/skills/add-tauri-command/SKILL.md`.
