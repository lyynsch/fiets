# Plan: a local SQLite database

Status: all eight of the
[implementation steps](#implementation-steps-one-pr-each-verify_backendsh-passing) (the
`velo-store` foundation, the codec and the workout library, the user profile, the recording
domain, recording storage and wiring, the live recording stream, the history, the hardening)
are implemented (2026-10-26). The requirements come from the "introduce a
local db (sqlite)" section of `backend-todos.md`: store the available workouts, the user data
(name, weight, FTP) and completed workouts (the workout itself, elapsed and paused time, the
intensities used, and the heart rate, cadence and power series). Speed, distance and target power
are recorded as well. The plan also covers streaming the recording to the frontend while it grows,
because the live charts share the recording's types.

## Requirements as understood

"Data is never lost" covers two cases:

1. **A database problem never panics or exits the app.** The error is reported, the ride goes
   on, and the read or write is retried.
2. **If the app dies anyway, the recording survives.** This covers a panic on the main thread, a
   crash, a kill or a power cut. Everything recorded up to the last flush is on disk and becomes
   a completed workout on the next start.

Only a hard kill can lose data: at most the samples since the last flush. The flush runs every
second, so that is about 1 s.

## Decisions

| Question | Decision | Why |
|---|---|---|
| Driver | `rusqlite = { version = "0.41", features = ["bundled"] }` | SQLite is compiled into the app, so Linux, macOS, Windows and mobile all run the same version without a system library. It needs Rust 1.89 (local: 1.92). |
| Not `sqlx` | – | Its SQLite driver runs on a thread anyway, needs a macro or offline setup, and pulls in many more dependencies. |
| Not `tauri-plugin-sql` | – | It runs SQL from the frontend, so database access would end up all over the code. |
| Migrations | Hand-written, tracked with `PRAGMA user_version` | `rusqlite_migration` 2.6 needs Rust 1.95 and rusqlite 0.40. Writing it ourselves is about 40 lines and lets us take a backup before migrating. |
| Connections | One connection, owned by one worker thread | SQLite has only one writer anyway, and every access goes through one place. |
| Stored format | JSON plus a `format_version` column | `serde_json` is already a dependency, the data stays readable, and a one-hour ride is about 150–200 KB. |
| Duplicate imports | `source_hash`: SHA-256 of the imported file's bytes (`sha2` crate) | Stays the same when the workout is renamed or the storage format changes. A key on the name or on the encoded blocks would change with either. |
| Recorded series | Power, cadence, heart rate, speed, distance and target power | Exporting to Strava, Garmin or intervals.icu later needs speed and distance, and they can't be filled in afterwards. |
| Values the trainer didn't send | `Option` in `RideData`; no point in the recording | Today they become 0 (`unwrap_or_default`), and a recorded 0 W or 0 rpm is wrong data. |
| Opening a workout file | `import_workout` replaces `parse_workout` | Every opened file lands in the library. |
| Short recordings | Kept, however short | The rider deletes them from the history. |
| Riders | One | `user_profile` has one row (`CHECK (id = 1)`). Several riders later would be a migration: a `riders` table and a `rider_id` on `completed_workouts`. |
| Live charts | The recording itself is streamed while it grows (`get_live_recording` + `recording_update`) | Charts built from `indoor_bike_data`/`heart_rate` would lose their history when the page mounts again, and run on the wall clock without pauses or workout time. Those events stay for the current values. |
| Chart time axis | Workout time (`workoutMs`, stops while paused), computed in Rust | Live power can be drawn over the planned blocks, whose offsets are workout time. Storage keeps `t_ms` and the pauses, so nothing is stored twice. |
| Where the code lives | New crate `crates/velo-store` | Same pattern as `velo-ftms` and `velo-workout`: the compiler enforces the boundary, and `cargo test -p velo-store` runs without Tauri. |

## Architecture

```
crates/velo-workout/src/        domain; gains the recording (no I/O, no SQL)
  runner.rs          + WorkoutEvent (unbounded mpsc, start_observed): Paused, Resumed,
                       IntensityChanged, TargetChanged, Ended(Phase)
  workout_parser.rs  + Workout { name, blocks } (<name>, else the file stem; sample.xml has <name/>)
  record.rs          Recording (the recording so far: workout, FTP, start, pauses with the last one
                     possibly open, intensities, series; workout_ms(t_ms)),
                     WorkoutRecord (a Recording plus how and when it ended),
                     Measurement, RecordingEvent,
                     RecordBuilder: applies events to a Recording, finish() -> WorkoutRecord
                     (during the ride and on recovery)
  recorder.rs        RecordingJournal (interface: begin/append/finish), WorkoutRecorder task:
                     sends each stamped event as a live update, snapshot() of the Recording so far
  testing.rs         + MemoryJournal (can be told to fail)

crates/velo-store/src/          NEW: the only code that knows SQL or the stored formats
  lib.rs             Store::open(path) -> Store { library, profiles, history }
  database.rs        Database: worker thread owning the Connection, run(policy, op)
  migrations.rs      list of migrations, user_version, backup before migrating
  retry.rs           RetryPolicy, StoreError::is_transient
  error.rs           StoreError
  codec/mod.rs       Codec trait
  codec/{block,workout,completed_workout,journal}.rs   each with a frozen `mod v1`
  workout_library.rs  WorkoutLibrary   (available workouts: import by source_hash, list, rename, delete)
  user_profiles.rs    UserProfiles     (name, weight, FTP)
  workout_history.rs  WorkoutHistory   (journal + completed workouts, implements RecordingJournal)

src-tauri/src/
  lib.rs             setup: Store::open(app_data_dir/velo.db), manage the 3 repositories
  app/channels.rs    ride data and heart rate also go to the recorder, through a broadcast;
                     RecordingChannel for the live updates
  app/emitters.rs    + emits the live updates as recording_update
  app/session.rs     start_workout also starts the recorder; shutdown finishes the recording
  commands/{library,profile,history}.rs, + get_live_recording in commands/workout.rs
```

**Dependency direction:** `velo-store` depends on `velo-workout`, the only new dependency between
crates. `velo-workout` knows nothing about SQLite. It defines the `RecordingJournal` interface
itself, the same way it defines `TargetSink` today.

**Three separate representations of the same data:**

- The domain type, which the rest of the code uses.
- The storage DTO (a plain struct with the serde attributes for the stored format).
- The IPC DTO (what the frontend receives, in camelCase).

The frontend never gets a storage DTO, and domain types never get storage serde attributes. For
example, `Block` derives `Serialize` for IPC today, so storage gets its own `v1::Block`. The live
stream's payloads are IPC DTOs too. They need no format versions, because the frontend and the
backend ship together.

**SOLID, mapped to this design:**

| | |
|---|---|
| **S** (one responsibility each) | `Database`: the connection, transactions and retries. Migrations: the schema. Codecs: the stored formats. Repositories: the queries. `RecordBuilder`: building the record. `WorkoutRecorder`: collecting, sending live updates and flushing. Commands: IPC. `session`: coordinating services. |
| **O** (extend without editing) | A new format is a new `vN` module plus a conversion from the previous one; old code stays as it is. A schema change appends a migration. |
| **L** (fakes are substitutable) | `MemoryJournal` and `WorkoutHistory` pass the same `RecordingJournal` test suite. |
| **I** (small interfaces) | The recorder only sees `RecordingJournal`, with 3 methods. Each command takes only the repository it needs, not the whole `Store`. |
| **D** (depend on interfaces) | `velo-workout` defines the interface, `velo-store` implements it, and `lib.rs` connects them. |

New checks in `devtools/verify_backend.sh`:

- `rusqlite` appears only in `crates/velo-store`.
- `velo-store` doesn't use Tauri or `velo-ftms`.

## Schema v1

```sql
PRAGMA application_id = 0x56454C4F;   -- "VELO": a file that isn't ours is never migrated

CREATE TABLE user_profile (
  id INTEGER PRIMARY KEY CHECK (id = 1),               -- one rider for now
  name TEXT NOT NULL,
  weight_g INTEGER CHECK (weight_g IS NULL OR weight_g > 0),
  ftp_w INTEGER CHECK (ftp_w IS NULL OR ftp_w > 0),
  updated_at INTEGER NOT NULL                          -- unix ms
);

CREATE TABLE workouts (                                -- available workouts
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,                                  -- can be renamed
  source_hash TEXT NOT NULL UNIQUE,                    -- SHA-256 of the imported file: importing it again does nothing
  format_version INTEGER NOT NULL,
  blocks TEXT NOT NULL,                                -- versioned JSON: Vec<Block>
  imported_at INTEGER NOT NULL
);

CREATE TABLE completed_workouts (
  id INTEGER PRIMARY KEY,
  recording_id TEXT NOT NULL UNIQUE,                   -- UUID from the recorder: a retried begin can't duplicate
  run_id TEXT NOT NULL,                                -- which app run recorded it, for recovery
  workout_id INTEGER REFERENCES workouts(id) ON DELETE SET NULL,
  workout_name TEXT NOT NULL,                          -- the name as ridden: kept on rename and delete
  started_at INTEGER NOT NULL,
  ended_at INTEGER,
  status TEXT NOT NULL CHECK (status IN ('recording','finished','stopped','recovered')),
  elapsed_ms INTEGER, paused_ms INTEGER,               -- summary columns: the list never decodes JSON
  format_version INTEGER,
  data TEXT,                                           -- versioned JSON: WorkoutRecord, NULL while recording
  CHECK ((status = 'recording') = (data IS NULL))
);

CREATE TABLE recording_journal (                       -- append-only while a workout records
  completed_workout_id INTEGER NOT NULL REFERENCES completed_workouts(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  format_version INTEGER NOT NULL,
  event TEXT NOT NULL,                                 -- versioned JSON: RecordingEvent
  PRIMARY KEY (completed_workout_id, seq)
) WITHOUT ROWID;
```

**Renaming a workout changes only the library.** `rename_workout` updates `workouts.name`. A
completed workout keeps the name it was ridden under, in `workout_name` and in its JSON, because
it records what happened and isn't edited afterwards. `workout_id` still links it to the renamed
workout, so "all rides of this workout" keeps working. The same holds when a workout is deleted:
`workout_id` becomes NULL and the name stays. To show the current name in the history instead,
the list query can `LEFT JOIN workouts` and use `COALESCE(w.name, c.workout_name)`, without a
schema change.

**Importing a file again returns the existing workout,** found by `source_hash`, with its
current (possibly renamed) name. A rename doesn't change the hash, and neither does a new storage
format.

Settings applied when the database is opened:

- `journal_mode=WAL`, `synchronous=FULL`, `foreign_keys=ON`, `busy_timeout=5000`
- then `PRAGMA quick_check` to detect a corrupt file.

At about one commit per second, `synchronous=FULL` costs little and also protects against power
loss.

## Versioned serialization

```rust
pub(crate) trait Codec {
    type Model;
    const CURRENT: u32;
    fn encode(model: &Self::Model) -> Result<String, CodecError>;          // always writes CURRENT
    fn decode(version: u32, json: &str) -> Result<Self::Model, CodecError>; // reads every version
}
// decode: match version { 1 => from_str::<v1::X>(json).map(Into::into), /* 2 => … */,
//                         n => Err(CodecError::UnknownVersion(n)) }
```

- **The version is stored beside the payload.** `format_version` and the JSON are written in the
  same statement, so they can't disagree.
- **Old versions are converted on read.** Version 1 is converted to version 2, then to the
  current domain type. Rows aren't rewritten in bulk.
- **A released `mod v1` is frozen.** Every field and variant gets an explicit `rename`,
  independent of Rust names and of IPC camelCase, and the structs use `deny_unknown_fields`. Any
  change means a new version.
- **Golden test files enforce the freeze.** Each version has a fixture under
  `crates/velo-store/tests/fixtures/` that must decode forever. Editing a released DTO breaks
  that test.
- **An unknown version leaves the row alone.** If a newer Velo wrote it, the app returns an error
  for that row and never deletes it.
- **Bug found while planning (fixed in step 2):** the parser accepted `Power="NaN"` (`str::parse::<f64>`).
  `serde_json` writes NaN as `null`, which then fails to decode, so that workout could be saved
  but never read back. Fix: reject non-finite values in the parser and in `encode`, plus a
  property test that every block the parser produces survives encode then decode unchanged.

Only finished workouts (`WorkoutRecord`) are stored in this format; during the ride the journal
holds the events. The completed workout's time series are stored as one array of times and one
of values per series. All times are ms since the start, on one monotonic clock, pauses included.
Workout time is derived from them and the pauses, and only the IPC payloads carry it (see
[Live recording stream](#live-recording-stream)):

```json
{ "workout": { "name": "…", "blocks": [ { "type": "steady_state", "duration_ms": 300000, "power": 0.605 } ] },
  "ftp_w": 250, "started_at": 1761475200000, "ended_at": 1761478800000, "end": "finished",
  "elapsed_ms": 3600000, "paused_ms": 34000, "workout_ms": 3566000,
  "pauses": [ { "start_ms": 61000, "end_ms": 95000 } ],
  "intensities": [ { "at_ms": 0, "intensity": { "kind": "percent", "value": 100 } } ],
  "series": { "power_w": { "t_ms": [], "values": [] }, "cadence_rpm": { "t_ms": [], "values": [] },
              "speed_kmh": { "t_ms": [], "values": [] }, "distance_m": { "t_ms": [], "values": [] },
              "heart_rate_bpm": { "t_ms": [], "values": [] },
              "target_power_w": { "t_ms": [], "values": [] } } }
```

- **Each series has its own times.** A value the trainer didn't send (`None` in `RideData`) adds
  no point to its series, so a gap stays a gap instead of becoming 0. Split Indoor Bike Data
  notifications are already merged by `velo-ftms`, so a missing value really is missing.
- **`heart_rate_bpm`:** a `null` value means the strap had no skin contact.
- **`target_power_w`:** a point each time the runner sets a target, after the intensity is
  applied. It's what the workout asked for, not a confirmation that the trainer applied it.
  `null` while the target is free (free ride blocks, pauses, after the end).
- **`distance_m`:** the trainer's total distance as reported. The ride's distance is the sum of
  its increases, so a trainer that starts again from 0 after a reconnect doesn't shrink it.

## The one place that touches the database

- **One owner.** `Database` (private to the crate) owns the only `Connection`, on a thread named
  `velo-db`. Jobs arrive over a channel and each answer goes back on its own one-shot channel.
  Repositories are the only callers. No code outside `velo-store` ever sees a connection, SQL or
  a DTO.
- **One call, one transaction.** `read(policy, op)` and `write(policy, op)` take an
  `op: Fn(&Transaction) -> Result<T, StoreError>`. Reads use `BEGIN DEFERRED`, writes
  `BEGIN IMMEDIATE`. It's `Fn`, so a retry can simply run it again.
- **Panics stay inside the job.** Each job runs in `catch_unwind`. A panic rolls the transaction
  back and returns `StoreError::Panicked`, and the thread keeps going. If the thread dies anyway,
  the next call starts a new one and reopens the file.
- **Opening never blocks or fails setup.** `Store::open` returns at once; opening and migrating
  happen on the worker, on the first call. Until they succeed, calls get `Unavailable` and the
  next call tries again, the same way `Slot::get_or_try_init` retries today. Setup calls
  `Store::schema_version` once, so a problem is reported at startup. A damaged file set aside
  while opening succeeds is reported through an `ErrorSink` (`AppErrorChannel::store_errors`),
  since no caller sees it.
- **Retries are defined once, in `retry.rs`, and only `run` uses them:**
  - Retried: busy, locked, I/O error, disk full, can't open, worker gone or panicked.
  - Not retried: constraint violations, encode/decode errors, a corrupt or foreign file, a schema
    from a newer Velo.
  - `Interactive` (commands): 3 attempts, 100 ms then 400 ms, then the command returns
    `AppError::Storage`.
  - `Background` (recorder): 7 attempts, waiting 1 s, doubling up to 30 s (about a minute in
    all); then the recorder keeps its data and calls again.
  - Waits use `tokio::time::sleep`, so tests with paused time can drive them.
- **Every write can be retried safely.** If a commit fails with an I/O error, we can't know
  whether it went through, so repeating it must not duplicate anything:
  - `begin`: `ON CONFLICT(recording_id) DO NOTHING`
  - `append`: `ON CONFLICT(completed_workout_id, seq) DO NOTHING`
  - `finish`: the update and the journal delete happen in one transaction
  - import: `ON CONFLICT(source_hash) DO NOTHING`, then the existing row is returned
  - rename: an `UPDATE` of one row, the same result when repeated
  - profile: insert-or-update of row 1

## Never losing a workout recording

1. **Start.** `session::start_workout` subscribes to ride data and heart rate before the runner
   starts, so the first samples aren't missed. `WorkoutState` then starts the runner and a
   `WorkoutRecorder`, which gets the workout snapshot (name, blocks, FTP).
2. **Begin without blocking.** The recorder creates a UUID and calls `journal.begin`. If that
   fails it keeps recording and tries again. **A workout never waits for the database and never
   fails because of it.**
3. **Collect.** Each measurement and each runner event gets a time (ms since the start, from a
   tokio `Instant`) and the next sequence number. It goes into the `RecordBuilder`, which holds
   the `Recording` so far in memory, into a `pending` list, and out to the frontend as a live
   update, whether or not the database is up.
4. **Flush.** Every second, and right after a pause, resume, intensity change or the end,
   `pending` is passed to `journal.append`:
   - On success the events are removed from `pending`.
   - On failure they stay, with the same sequence numbers, and the next flush sends them again.
   - Receiving and flushing run side by side in a `select!`, so a slow database never makes the
     broadcast fall behind.
   - The first failure of a streak goes out as `APP_ERROR`, like `TargetWriter` does today.
5. **Finish.** On `Ended`, or when the runner is gone, the recorder calls
   `journal.finish(record, status)`. One transaction writes the JSON and the summary columns and
   deletes the journal rows. Every recording is kept, however short, even one without a single
   measurement. The rider can delete it from the history.
6. **Recover on startup.** Any `recording` rows from an earlier run (`run_id` differs) are
   rebuilt with `RecordBuilder::from_events` and saved as `recovered`. It is the same code that
   builds the record during a ride, and a property test checks both give the same result.
7. **Exit.** `session::shutdown` already stops the workout. It will also wait for the recorder to
   finish, alongside the BLE shutdown and within `EXIT_TIMEOUT`. If that runs out of time, step 6
   recovers the journal on the next start.

What survives each kind of failure:

| What happens | What survives |
|---|---|
| Database down during the ride | Everything (kept in memory and retried) |
| Panic inside a database job | Everything (rolled back and retried) |
| Panic in the recorder, a crash, SIGKILL | The journal up to the last flush (≤ 1 s lost), recovered on next start |
| Power loss | Everything up to the last commit (`synchronous=FULL`) |
| Corrupt file | Renamed to `velo.db.corrupt-<ts>`; a new database is created and the error reported. Never deleted. |
| Database from a newer Velo | Left untouched; the store reports itself unavailable |
| A migration fails | A copy taken just before, `velo.db.bak-v<N>` (`VACUUM INTO`); each migration runs in its own transaction |
| Database still down at exit | Everything: the record goes to a fallback file beside the database (`velo.db.unsaved/`), imported on the next start. If even that file can't be written, the journal up to the last successful flush |

Two more things to watch:

- **The bundle identifier decides where the data lives.** The file is at
  `~/.local/share/dev.ligr/velo.db`. Changing `dev.ligr` later makes the data look lost. Debug
  builds should use `velo-dev.db`, so `tauri dev` never migrates the real database.
- **Keep `panic = "unwind"`** (the default). Both `catch_unwind` and tasks surviving a panic
  depend on it. Add a comment in `Cargo.toml`.

## Live recording stream

The Workout page draws the recording while it grows: power, cadence, speed, heart rate and target
power over workout time, on top of the planned blocks. `indoor_bike_data` and `heart_rate` stay
as they are, for the current values, also outside a workout.

- **A recording so far and a finished one are two types.** `Recording` is what the
  `RecordBuilder` holds and what the live snapshot sends: workout, FTP, start, intensities,
  series, and pauses where the last one may still be open. `WorkoutRecord` is a `Recording` plus
  how and when it ended (`end`, `ended_at`, `elapsed_ms`, `paused_ms`), made by
  `RecordBuilder::finish`. The stored v1 format holds only `WorkoutRecord`s.
- **Independent of the database.** The recorder sends each event as a live update when it
  collects it, before and regardless of any flush. A database that is down never freezes the
  chart.
- **Never waits for the UI.** The app hands each recorder the sender of a `RecordingChannel`
  (managed in setup like the other channels). The recorder sends without waiting, so a full
  channel drops the update. The frontend notices the gap in `seq` and fetches the snapshot again.
- **Snapshot plus updates.**
  - `get_live_recording` returns `LiveRecording { recordingId, lastSeq, workoutName, startedAt,
    ftp, pauses, intensities, series }`, or `null` when no workout is recording. The recorder
    task answers it (a command with a one-shot reply, like the runner's commands), so the
    snapshot and `lastSeq` always match.
  - The `recording_update` event (`RECORDING_UPDATE` in `app/events.rs`) carries
    `RecordingUpdate { recordingId, seq, tMs, workoutMs, event }`. The event is a trainer
    measurement (power, cadence, speed and distance, each of them optional), a heart rate, or a
    runner event (paused, resumed, intensity changed, target changed, ended).
  - The frontend reads both through one hook, like `useWorkoutProgress`. It listens first, then
    fetches the snapshot, skips updates with `seq ≤ lastSeq` and appends the rest with
    `setQueryData`. It fetches the snapshot again on a gap in `seq` or a new `recordingId`.
- **Workout time on every point.** `t_ms` counts pauses, but the block offsets and `elapsedMs`
  are workout time. `Recording::workout_ms(t_ms)` in `velo-workout` is the one place that
  subtracts the pauses; a point during a pause gets the time the pause started. The IPC payloads
  of both the live recording and `get_completed_workout` carry `workoutMs` next to `tMs`. Live
  and history charts can then share one component, and the frontend never does pause maths.
- **Size.** A snapshot of a one-hour ride is a few hundred KB, fetched once when the page mounts.
  Updates are a few hundred bytes a second.

## Changes in the app crate

- **Setup.** Resolve `app_data_dir`. If even that fails, the store runs in unavailable mode and
  reports an `APP_ERROR`; it never makes setup fail. The three repositories are cheap clones and
  are always managed, so no `Slot` is needed.
- **Fan-out.** The producers keep their `mpsc` channels. A small task republishes each message on
  a `broadcast`, which both the emitter and the recorder subscribe to. `velo-ftms` doesn't
  change.
- **Live updates.** A `RecordingChannel` whose sender every recorder gets, and an emitter task that
  emits its messages as `recording_update`.
- **Missing values must not become 0.** `RideData::from_bike_data` fills missing fields with 0
  (`unwrap_or_default`). Recording 0 W when the trainer didn't send power is wrong data, so those
  fields become `Option`. `src/ride/rideData.models.ts` gets `number | null`, and the UI shows
  "–" for a missing value.
- **`WorkoutState`.**
  - `select` takes `Workout { library_id, name, blocks }` instead of bare blocks.
  - `running` becomes `RunningWorkout { runner, recording }`, so every way a workout ends (stop,
    trainer replaced, exit) uses the same code.
- **Errors.** New `AppError::Storage(StoreError)` with the kind `storage`, also added to
  `src/errors.ts`.

New commands:

| Command | Arguments | Returns |
|---|---|---|
| `import_workout` (replaces `parse_workout`) | `file` | `WorkoutSummary` (the existing one for a file imported before) |
| `list_workouts` | – | `WorkoutSummary[]` |
| `rename_workout` | `id`, `name` | `WorkoutSummary` |
| `select_workout` | `id` | `SelectedWorkout { id, name, blocks }`, so the page can show the blocks without another call |
| `delete_workout` | `id` | – |
| `get_user_profile`, `save_user_profile` | –, `profile` | `UserProfile { name, weightKg, ftp }` (`get`: `null` before the first save) |
| `list_completed_workouts`, `get_completed_workout`, `delete_completed_workout` | –, `id`, `id` | summaries (from the columns only), full record (IPC DTO, with `workoutMs` on every point) |
| `get_live_recording` | – | `LiveRecording`, or `null` when no workout is recording |

## Tests

- **`velo-workout`:**
  - `RecordBuilder` unit tests and property tests: paused time ≤ elapsed time, pauses in order
    and not overlapping, building in one go equals building in parts.
  - The recorder against `MemoryJournal` with paused time: flush interval, a failing journal
    keeps its events and resends them with the same sequence numbers, finishing on `Ended` and
    when the runner is gone. A missing value adds no point. A workout stopped right away, with
    no measurements, is still finished and kept.
  - The runner sends each pause, resume, intensity change, target change and end exactly once.
  - `Recording::workout_ms`: points before, during and after pauses, and during a pause that is
    still open.
  - Live updates: each event is sent before the flush, also while the journal fails; a full
    channel drops updates without blocking the recorder; the snapshot's `lastSeq` and the
    updates that follow it leave no event missing or doubled.
- **`velo-store`** (real SQLite in a temp dir, real time):
  - Migrations from an empty database and from fixture databases of each older version.
  - A newer `user_version` and a foreign `application_id` are refused.
  - Every write can be repeated safely; `finish` is atomic; recovery only takes earlier runs.
  - Importing the same file again, also after a rename, returns the existing workout. Renaming
    or deleting a workout leaves the names of its completed workouts as they were.
  - A corrupt file is set aside; a panicking job stays isolated.
  - Codec golden files, round-trip property tests, and arbitrary bytes never panic.
- **Shared interface tests:** one `RecordingJournal` suite runs against both `MemoryJournal` and
  `WorkoutHistory`.
- **Kill test** (Unix integration test): a child process records and is killed with SIGKILL; the
  parent reopens the database and recovers. It asserts that at most 1 s was lost.
- **Session:** a workout still starts while the store is unavailable, and `shutdown` finishes the
  recording.
- **Pitfall:** don't run the `velo-db` thread under paused tokio time. Time jumps ahead while a
  test waits on the thread, which causes false timeouts.

## Implementation steps (one PR each, `verify_backend.sh` passing)

1. **`velo-store` foundation** (done):
   - The worker, connection settings, the v1 schema, migrations, retries, `StoreError`, backups,
     and setting aside corrupt files.
   - `Store::open` in setup and `AppError::Storage`.
   - The new layering checks.
   - Docs: `CLAUDE.md`, `docs/ARCHITECTURE.md`, `.claude/rules/rust.md`.
2. **Codec and workout library** (done):
   - `Workout { name, blocks }` in the parser, rejecting NaN values.
   - The parser parses a string instead of reading the file itself. `import_workout` reads the
     file once and passes the same bytes to the parser and to `WorkoutLibrary::import`, which
     computes `source_hash`.
   - Block and workout codecs v1 with golden files, and `WorkoutLibrary`.
   - The library commands (import, list, rename, select, delete) and a list on the Workout page.
     `parse_workout` is removed; `WorkoutSelection.tsx` calls `import_workout`.
   - As built: only the block codec exists. The workout codec (`{ name, blocks }`) has no user
     until the completed workout's format, so it comes with step 5. The library stores the
     name in its own column, since it can be renamed. `WorkoutState::select` still takes the
     blocks; `Workout { library_id, name, blocks }` comes with the recorder (steps 4 and 5),
     which is the first to need the id and name.
3. **User profile** (done): repository, commands, a form, and the FTP pre-filled from the
   profile. The IPC type carries the weight in kg; the store keeps grams.
4. **Recording domain, in `velo-workout` only** (done): `WorkoutEvent` (including
   `TargetChanged`), `record.rs` (`Recording`, `WorkoutRecord`, `workout_ms`), `recorder.rs`,
   `MemoryJournal`. As built:
   - The runner sends its events on an unbounded `mpsc` the caller creates before the runner
     starts (`WorkoutHandle::start_observed`), not a broadcast: the recorder is the only
     listener, a broadcast drops events for a receiver that lags, and the channel must exist
     before the first target.
   - The first journal event is `RecordingEvent::Started` (workout, FTP, start time), so
     recovery rebuilds a recording from the journal alone; `begin` files only the columns
     (`JournalHeader`: recording id, library id, name, start time). `run_id` is the store's.
   - A failed call is tried again after 1 s, doubling with each failure in a row up to 60 s
     (`RETRY_DELAY`, `MAX_RETRY_DELAY` in `recorder.rs`), and after 60 s right away when the
     `JournalError` isn't transient. After the end, `begin` and `finish` are tried that way for
     as long as the app runs; the record is only in memory until then. Live updates and
     `snapshot()` come with step 6.
5. **Recording storage and wiring** (done):
   - `WorkoutHistory` with codecs v1.
   - The broadcast fan-out, and `Option` fields in `RideData` (backend and frontend).
   - Session and exit-hook wiring, startup recovery, and the kill test.
   - Remove "The heart rate is only shown, not recorded" from `KNOWN_ISSUES.md`.
   - As built:
     - No separate fan-out task: the ride data and heart rate emitters send each message on
       `MeasurementChannel` (a broadcast of `Measurement`s) as they emit it, and each
       workout's recorder subscribes when the workout starts.
     - `WorkoutState` keeps each workout's `WorkoutRecorder` beside the runner until its
       record is saved, instead of a `RunningWorkout`. A recording ends with its runner (its
       events channel), so stop, a replaced trainer and exit end it the same way;
       `session::shutdown` awaits the recorders (`recordings_finished`) within the exit limit.
     - `RideData` lost `inclination`, which was always 0 and never measured.
     - Recovery removes a recording without a single event (nothing was recorded), and
       leaves one whose journal it can't read (a newer format) as it is.
     - `WorkoutHistory::find` (by recording id) reads a completed workout for the tests; the
       history commands (step 7) add list, get and delete.

6. **Live recording stream** (done):
   - Live updates and `snapshot()` in the recorder, `RecordingChannel`, the `recording_update`
     emitter, and `get_live_recording`.
   - The hook and a live chart over the planned blocks on the Workout page.
   - As built:
     - The series reach the frontend as columns (`{ tMs, workoutMs, values }` per series),
       like the stored format, rather than one object per point.
     - `WorkoutRecorder::snapshots()` hands out a cheap `Snapshots` handle, so `WorkoutState`
       can release its lock before asking. Once the workout has ended there is no snapshot,
       also while the record is still being saved.
     - The chart shows the target the workout set so far (a step line up to now), the power
       and, on its own axis, the heart rate. The rest of the planned blocks isn't drawn ahead
       of time yet.

7. **History** (done): commands, plus a list and a detail chart in the frontend that reuses the
   live chart. As built:
   - `WorkoutHistory::list` (`HistoryEntry`, from the columns, the latest first), `get` and
     `delete`. Neither shows nor deletes a workout that is still recording, so deleting can't
     pull the row from under the recorder. The list shows the name as ridden.
   - `commands/history.rs` with `CompletedWorkoutSummary` and `CompletedWorkoutDetail` (the
     summary plus FTP, pauses, intensities and the same `SeriesDto` as the live recording).
   - The chart became `RecordingChart`, taking only the series; the Workout page and the new
     History page (`/history`: list, delete, and the chart of the one clicked) both use it.
8. **Hardening** (done):
   - A fallback JSON file, written with the same codec, when the database is still unavailable
     at exit.
   - `tauri-plugin-single-instance`, so two app instances can't record at once.
   - As built:
     - The recorder holds its `UnsavedRecord` (header and record) in a `watch` from the end
       until the journal has it. `session::shutdown` waits up to `RECORDINGS_LIMIT` (2 s, inside
       the 3 s exit limit) and hands what is left to a `RecordFallback` (`velo-workout`), which
       `WorkoutHistory` implements: one file per record in `<db file>.unsaved/`, written to a
       temporary file, synced and renamed. Beside the file rather than in its folder, so
       `velo-dev.db` and `velo.db` keep theirs apart.
     - The file embeds the completed workout v1 and carries its own `format_version`
       (`codec/unsaved_record.rs`, golden file), since no column holds it.
     - `recover` imports the files before the journals: a file's record is whole, so it takes
       the place of its recording's journal, or of the record an earlier start recovered from
       that journal; one the recorder already finished stays, and the file is removed either
       way. A file it can't read (a newer format) stays, and its journal is recovered
       meanwhile.
     - A record that hasn't ended by the deadline has no file; its journal is recovered as
       before.
     - The single-instance plugin is a desktop-only dependency (pinned to 2.2, which works with
       the locked Tauri 2.4); a second start focuses the running window.
