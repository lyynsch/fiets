# Fiets

Desktop app (Tauri v2) for controlling smart bike trainers over Bluetooth LE. It connects to a
trainer via the **Fitness Machine Service (FMS)** and, beside it, to a heart rate monitor via the
**Heart Rate Service (HRS)**, streams ride data (power, cadence, speed) and the heart rate to the
UI, and runs structured workouts (imported from Zwift `.zwo` XML, see `assets/workouts/sample.xml`,
`.mrc`/`.erg` course files or FIT workout files, or built-in ones made for the length the
rider picks) by setting target power block by block. Connected to **intervals.icu** (OAuth), it uploads the
rides and keeps the planned workouts in step with its calendar, both ways.

- Backend: Rust in `src-tauri/` (the Tauri app) and five Tauri-free crates in `crates/`:
  `fiets-ftms` (FTMS and Heart Rate Service over `btleplug`), `fiets-workout` (`roxmltree` parser, plan,
  runner), `fiets-store` (the local SQLite database over `rusqlite`, see the Database
  section of `docs/ARCHITECTURE.md`), `fiets-intervals` (intervals.icu over `reqwest`: OAuth,
  the calendar, uploads, the sync rules) and `fiets-cloud` (the rider's own storage for syncing
  between devices: Google Drive or a folder). `tokio` async throughout.
- Frontend: React 18 + TypeScript + Vite in `src/`, Chakra UI v3, TanStack Query, React Router 6
- Android in progress, barely tried on a phone: `src-tauri/gen/android` is Tauri's Android
  project (committed, held at AGP 8; `MainActivity.kt` starts btleplug and pads the page by
  the system bars, `BluetoothPlugin.kt`,
  `TokenVaultPlugin.kt` and `ScreenPlugin.kt` are the app's Kotlin plugins,
  `app/build.gradle.kts` compiles btleplug's and jni-utils' Java from the Cargo registry). See
  the Android sections of `KNOWN_ISSUES.md` and `LIMITATIONS.md`. iOS is planned.

## Commands

Run everything from the repo root. The root `Cargo.toml` is a workspace (`src-tauri`,
`crates/fiets-cloud`, `crates/fiets-ftms`, `crates/fiets-intervals`, `crates/fiets-store`, `crates/fiets-workout`) that also holds the shared clippy
lints and the profiles (keep `panic = "unwind"`), so `target/` and `clippy.toml` live at the root.
`cargo test -p fiets-cloud`, `-p fiets-ftms`, `-p fiets-intervals`, `-p fiets-store` or `-p fiets-workout` builds and
tests that crate without Tauri. Connecting to intervals.icu needs Fiets's OAuth client id at build
time: `INTERVALS_CLIENT_ID` in the gitignored `.env` (read by `src-tauri/build.rs`) or
`FIETS_INTERVALS_CLIENT_ID=<id> npm run tauri dev`, which wins (without it the profile says the build
can't connect). Syncing through Google Drive needs `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET`
the same way (`FIETS_<NAME>` in the environment); without them only a folder is offered.

| Task | Command |
|---|---|
| Run the app (Vite + Rust, hot reload) | `npm run tauri dev` |
| Type-check + build frontend | `npm run build` |
| Lint frontend | `npm run lint` |
| Check Rust | `cargo check` |
| Lint Rust | `cargo clippy` |
| Rust tests | `cargo test` |
| Frontend tests (Vitest, pure `*.models.ts` logic) | `npm test` |
| E2E tests (Playwright: the UI in Chromium against the real backend) | `npm run test:e2e` |
| Android APK (needs a JDK 21, the SDK and NDK: `ANDROID_HOME`, `NDK_HOME`) | `npm run tauri android build -- --debug --apk --target aarch64` |
| Release (bump `version` in `tauri.conf.json`, `package.json` and `src-tauri/Cargo.toml` first) | `git tag v<version> && git push origin v<version>` |

CI (`.github/workflows/ci.yml`, on every pull request and push to main) runs the frontend's lint,
unit tests and build, `devtools/verify_backend.sh` and the e2e tests on Ubuntu; keep it and the
script in step rather than repeating the script's steps in the workflow. A pushed `v*` tag runs
`.github/workflows/release.yml`: a draft GitHub release with the Linux bundles (.deb, .rpm,
.AppImage) and a signed arm64 APK, built with the repository secrets
`FIETS_INTERVALS_CLIENT_ID` (and the storages' `FIETS_*_CLIENT_ID`/`_SECRET`, optional) and `ANDROID_KEYSTORE_BASE64`/`_PASSWORD` (the APK's signing key,
kept outside the repo; losing it means riders must uninstall to update). The workflow starts each Linux bundle in containers of current distributions
(`devtools/smoke_linux_bundle.sh`) before uploading it. Watch the run: when it succeeds, start the
draft's AppImage here and install its APK over the last release on a phone, then write the release notes (what changed for riders since the last release) and publish the
draft; when it fails, delete the draft and the tag, fix the cause through a pull request and tag
the fixed main again (see Releasing in `docs/DEVELOPMENT.md`).

Verify a change with `cargo check` (Rust) or `npx tsc --noEmit` (TS) at minimum. BLE features
can't be exercised without a real trainer. Say so rather than claiming they were tested; the
manual test script is `docs/HARDWARE_TEST.md`.

## Architecture

```
src-tauri/src/
  lib.rs           composition root: plugins (single-instance first, on desktop), then build_app (generic over the
                   runtime: set_up (manage(), spawn_emitters, opens the Store) and the generate_handler! list) as a Setup
                   says: the app's (app data folder, fiets-dev.db in debug builds, the real intervals.icu, Bluetooth at
                   once) or the e2e server's; exit hook (RunEvent::Exit -> session::shutdown, 3 s limit);
                   while riding, closing the window (or Cmd+Q) is held and QUIT_REQUESTED sent,
                   unless an earlier one went unseen for 2 s (QuitRequests: nothing to ask)
  e2e.rs           (feature `e2e`) the e2e server: build_app on tauri::test's mock runtime with the database the
                   tests give, intervals.icu unconfigured (IntervalsService::unconfigured, MemoryVault), no
                   Bluetooth at startup; POST /invoke runs a command through Tauri's IPC (get_ipc_response),
                   GET /events?after=<seq> the events emitted since; examples/fiets-e2e.rs <port> <database file> (an example, so the
                   bundler doesn't package it)
  app/             the app layer, with commands/ the only code that uses Tauri:
                   channels.rs (mpsc channel structs managed as state, and MeasurementChannel:
                   the broadcast the trainer and the heart rate monitor publish their
                   Measurements to; RecordingChannel: the recorders' live updates;
                   DeviceListChannel: a watch of the list DEVICES_UPDATED last sent),
                   emitters.rs (tasks that emit channel messages as events; the measurement
                   one subscribes to the broadcast beside the recorders; follow_devices:
                   the device list from the DiscoveryEvents), device_list.rs
                   (DeviceList: what DEVICES_UPDATED emits, a device unseen for MAX_UNSEEN of
                   ScanClock time (which stands still while discovery is stopped) leaves it,
                   the devices in use stay), session/ (the flows that span
                   services, by area: devices.rs (get_or_create_context/_discovery,
                   get_usable_context (fails fast while Bluetooth is off), connect_trainer,
                   replace_trainer, connect_heart_rate_monitor, replace_heart_rate_monitor,
                   reconnect_trainer/_heart_rate_monitor: only into an empty slot that stays
                   unchanged), last_devices.rs (remember_device/forget_device on connect and
                   disconnect, reconnect_last_devices at startup: scans, tries each remembered
                   device every 5 s for 2 min (on Linux only once it advertised in the last
                   10 s: advertised_lately), reports each search to Reconnects and ends it
                   when stopped),
                   built_in.rs (the built-in workouts: make_built_in at a length, select_built_in
                   (ridden unsaved: an unlisted plan_only workout, so the ride has its name),
                   save_built_in, plan_built_in (the plan's own), change_workout_length,
                   change_plan_length (a library workout stays, the plan gets its own copy)),
                   workouts.rs (import_workout (reads the file once for the parser and the
                   library, with the profile's FTP for watts), select_workout, select_planned_workout (the plan's workout,
                   ridden for the plan), start_workout (also starts the recording),
                   stop_running_workout), shutdown.rs (shutdown: closes the device slots, waits up
                   to 2 s for a connect in progress and for the recordings, then hands the
                   records still unsaved to a RecordFallback: Recovery in the app), testing.rs (the tests' FakeConnector and helpers)),
                   intervals/ (IntervalsService: connect (OAuth in the browser, token in the OS
                   keychain; another athlete than the plans are linked to only when asked:
                   AnotherAthlete), status watch (linked_athlete: connected on another device),
                   an account changed by another device drops this one's token, the loop: uploads every minute, plans every
                   30 min and soon after a plan or library change or a ride's end;
                   plan_sync.rs (sync_plans: deletes, list, reconcile, run the actions;
                   LocalDays: unix ms <-> the rider's day), uploads.rs (upload_due: queue, FIT,
                   retry with backoff; send_efforts: a rated ride's RPE, Easy 2 to Very hard 7);
                   Tauri-free, tested against FakeIntervals),
                   sync/ (SyncService: syncing with the rider's other devices, opt-in; connect
                   (OAuth in the browser or a folder), status watch for SYNC_STATUS, the loop: a
                   round at startup, ~5 s after a local change (polls the clock's version),
                   every 3 min and when asked, none while riding (pause_while); on_merged:
                   intervals.icu syncs soon; the devices (named after the computer, renamed,
                   removed), the profile choice after connecting; removed elsewhere: off and a
                   new site id; CloudClients: the build's registrations (Google Drive, a
                   folder); engine.rs (round: removed devices' files deleted and skipped, a
                   copied database (a file of its id it didn't write) becomes a new device,
                   merge each other device's new files in order, a snapshot over a gap, upload
                   this device's changes, a snapshot every 7 days or 50 files and prune); Tauri-free, tested
                   against MemoryFolder and folders in temp dirs),
                   export/ (the data export, Tauri-free: export/export_to_path: a zip with the workouts as
                   .zwo, the rides as FIT and everything as CSV, JSON or XML, a ride in memory at
                   a time, what can't be read left out and counted; archive.rs (the zip, written
                   without seeking), csv.rs (the tables: a new field needs its column, what someone wrote goes
                   through `text`, so it can't be a formula), xml.rs
                   (JSON as elements), README.txt (in the zip: the files and units)),
                   vault.rs (TokenVault: one secret per VaultEntry (Intervals, CloudSync) in the
                   OS keychain; MemoryVault),
                   pending_errors.rs (PendingAppErrors: the APP_ERRORs held until the
                   frontend listens and takes them), quit_requests.rs (QuitRequests: the
                   QUIT_REQUESTED the frontend hasn't said it shows), recovered_rides.rs (RecoveredRides: how
                   many rides the startup's recovery brought back, taken once), reconnects.rs (Reconnects: the reconnect
                   at startup per kind, searching or gave up, a watch for RECONNECT_STATUS;
                   stop: the rider connected, disconnected or stopped it),
                   screen.rs (keep_screen_on_while_riding: the screen kept on while a workout
                   runs or is paused, through a ScreenAwake: keepawake on desktop),
                   android.rs (Android only: a Tauri plugin per Kotlin one (one each, or the last wins), the
                   PlatformBluetooth for bluetooth/android.rs, the Keystore TokenVault and the
                   ScreenAwake),
                   error.rs (AppError, serialized as
                   { kind, message }), state.rs (Slot<T>;
                   begin_change/close: what the exit waits for),
                   events.rs (event-name constants: RIDE_DATA, HEART_RATE, DEVICES_UPDATED,
                   APP_ERROR, WORKOUT_STATUS, BLUETOOTH_STATUS, RECONNECT_STATUS,
                   RECORDING_UPDATE, INTERVALS_STATUS, SYNC_STATUS, QUIT_REQUESTED)
  commands/        #[tauri::command]s: app.rs (quit_app: after the rider confirmed;
                   quit_request_shown: the question is on screen),
                   app_errors.rs (take_pending_app_errors), built_in.rs
                   (list/get/select/save/plan_built_in_workout, set_workout_length,
                   set_planned_workout_length), library.rs
                   (import/create/update/list/get/rename/select/delete_workout,
                   copy_workout_to_library: a plan's own workout from intervals.icu), plan.rs (plan_workout,
                   list/reschedule/delete/select_planned_workout, set_planned_workout_note),
                   history.rs (list/get/find/delete_completed_workout, set_perceived_effort; find: by a live
                   recording's id, None until it is saved; take_recovered_rides: waits for
                   the recovery, the count once), profile.rs
                   (get/save_user_profile), intervals.rs (get_intervals_status,
                   connect/cancel_connect/disconnect_intervals, sync_intervals,
                   upload_completed_workout), sync.rs (get_sync_status, connect_sync (a
                   provider, a folder for `folder`), cancel_connect_sync, disconnect_sync,
                   sync_now, rename_sync_device, remove_sync_device, keep_sync_profile), export.rs (export_data: to a path or
                   Android's content:// URI),
                   device.rs (Bluetooth status, scan, connect, which also
                   sets up the trainer, connect/disconnect the heart rate monitor,
                   get_devices_in_use: both slots' devices, connected or reconnecting,
                   get_discovered_devices: the list DEVICES_UPDATED last sent,
                   get_reconnect_status, stop_reconnecting), trainer.rs (POC set_target_power), workout.rs
                   (start/stop/pause/resume, set_workout_intensity, skip_workout_step,
                   extend_workout_step, set_workout_step_held, repeat_workout_step,
                   set_workout_step_offset, set_workout_erg_off (one interval), get_workout_status,
                   get_selected_workout (also the one being ridden), get_live_recording)
  ipc/             every wire type (serde lives only here and in AppError), each with explicit
                   conversions from the domain type (or back, for an argument): built_in.rs
                   (BuiltInWorkoutDto at one length with its MainSetDto, BuiltInLinkDto: a saved
                   or planned workout's builtIn, with the lengths offered), device.rs
                   (BluetoothDevice, DevicesInUse, ReconnectStatusDto, DeviceKindDto (also an argument),
                   BluetoothStatusDto), ride.rs (RideData,
                   HeartRateData from a Measurement), workout.rs (WorkoutProgressDto,
                   PhaseDto, IntensityDto, BlockDto: both ways, with cadences and repeat groups;
                   CueDto: both ways), recording.rs (the live stream:
                   LiveRecording, RecordingUpdate, SeriesDto with tMs and workoutMs on every
                   point), library.rs (WorkoutSummary with durationMs, category and tags, WorkoutDetail, SelectedWorkout from the
                   Selection, with the plan id), plan.rs
                   (PlannedWorkoutDto with its rides and whether its workout is in the library), history.rs
                   (CompletedWorkoutSummary with the workout and plan ids and the
                   PerceivedEffortDto (also an argument), Detail with
                   RideStatsDto and the series as in the live recording),
                   profile.rs (UserProfile with the weight in kg, the date format and the weight unit),
                   intervals.rs (IntervalsStatusDto), sync.rs (SyncStatusDto, SyncProviderDto
                   (also an argument)), export.rs (ExportFormatDto, ExportSummaryDto, the exported
                   workouts and rides, over the types above); a ride's UploadDto in history.rs and a
                   plan's intervalsEventId in plan.rs; android.rs: what the Kotlin plugins
                   answer and take
  bluetooth/       BLE discovery/connection (DeviceContext: follow_events, the one task that
                   reads the adapter's events for the app's life (asked for again when they
                   end): the state to the status follower, sightings (each device looked up at
                   most every SIGHTING_INTERVAL) to discovery while it listens, disconnects to
                   link_drops), adapter_state.rs (BluetoothStatus
                   on/off/unknown/unavailable/unauthorized, followed from that task, which
                   also restarts the scan when Bluetooth comes back on),
                   android.rs (Android only: initBluetooth, which MainActivity calls to start
                   btleplug, the runtime whose threads are attached to the JVM, and
                   PlatformBluetooth: the state and permissions btleplug doesn't handle there;
                   on Android its status changes reach that task beside btleplug's events),
                   discovery.rs (DeviceDiscovery of FTMS indoor bikes and heart rate
                   monitors: DiscoveryEvent::Seen(DiscoveredDevice { kind: DeviceKind, info })
                   and Stopped, on top of a
                   DeviceEventSource: DeviceContext in the app), peripheral.rs
                   (BlePeripheral: the GattPeripheral the ride/ types use, btleplug's
                   Peripheral whose every connect, the supervisor's too, pauses the scan
                   on Linux (BlueZ); made by try_connect_to_device, which asks again for up
                   to 60 s while the link is up and only BlueZ's service discovery timed
                   out), testing.rs
                   (FakeDeviceEvents, tests only)
  ride/            measurement.rs (Measurements: the broadcast both devices publish to;
                   IndoorBikeData and heart rate -> Measurement, a value the trainer didn't
                   send is None, not 0), RideDataProvider (publishes each Indoor Bike Data
                   record as a Measurement),
                   RideController (sets target power, or a resistance level, through the FMS control point),
                   TargetWriter (target.rs: desired Target, applied, retried and re-applied
                   after reconnects by one task per trainer),
                   Trainer (FMS + provider + target writer, set up and replaced together;
                   events(): TrainerEvent, pause/resume pressed on the trainer; shutdown
                   awaits its tasks, sends Reset when it disconnects, and closes the FMS,
                   so stale clones can't reconnect),
                   WorkoutState (workout.rs: the Selection (library and plan id + Workout) + running
                   WorkoutHandle, select/start/stop/send_command, WorkoutProgress;
                   follow_workout forwards the rider's pauses (the trainer's and the app's,
                   which send_command routes through it) and runs the AutoPause
                   (auto_pause.rs: the workout waits for pedalling (paused 2 s after the first
                   measurement without it), pauses 3 s after it
                   stops (not in a rest, a step at 0 W: 3 s from its end), resumes only its own pauses, a command of its that doesn't show
                   in the phase within 2 s forgotten; waits_for_pedalling and
                   waits_to_start in the progress)), Recordings<J> (recordings.rs:
                   starts each workout's WorkoutRecorder from its RecorderSetup<J> (the
                   journal, WorkoutJournal in the app, the measurements and error sink) and
                   keeps it until its record is saved; live_recording: the latest one's
                   snapshot; finished: what didn't reach the journal in time, at exit),
                   HeartRateMonitor (heart_rate_monitor.rs: HRS + link supervisor + forwarder
                   that publishes each measurement, independent of the trainer and the workout),
                   ConnectedDevice (connected_devices.rs: is_connected_to/link_up_changes of
                   either) and ConnectedDevices (both at one moment, is_connected(kind, id):
                   the one rule for marking a discovered device as connected)
crates/
  fiets-ftms/     the FTMS client: control point (+ client), indoor bike data parsing,
                   feature, status, advertisement, UUIDs, FitnessMachineService (generic over
                   GattPeripheral), GattLink (gatt_link.rs: connect/disconnect, one notification
                   session per link handed to a SessionHandler, subscriptions, link up; the
                   Link both services delegate to), link supervisor (checks every 2 s, and
                   acts on LinkDrops at once: resets a link that's back already), connectivity errors, byte
                   helpers; the Heart Rate Service: heart_rate.rs (measurement parser),
                   HeartRateService (heart_rate_service.rs, on a GattLink like the FMS);
                   testing.rs fakes (feature `testing`)
  fiets-intervals/ api.rs (IntervalsApi: list/get/create/update/delete planned events, upload an
                   activity, set its RPE, revoke; PlannedEvent with its .zwo, EventChanges, fingerprint),
                   client.rs (IntervalsClient over HTTPS, the only code that knows intervals.icu's
                   JSON), oauth.rs (SignIn: PKCE, the authorize URL, a 127.0.0.1 listener for the
                   browser's answer, the code exchange), sync.rs (reconcile: plans and events ->
                   SyncActions; intervals.icu wins a conflict), error.rs (IntervalsError,
                   is_transient); testing.rs FakeIntervals (feature `testing`)
  fiets-cloud/    the rider's own storage for syncing, as one flat folder of named files:
                   folder.rs (CloudFolder: list/read/write/delete), google_drive.rs
                   (appDataFolder, ids by name), local.rs (LocalFolder:
                   `Fiets sync` in a picked folder, atomic writes, iCloud's placeholders),
                   oauth.rs (OAuthClient, SignIn: PKCE and a 127.0.0.1 listener on any port,
                   refresh), tokens.rs (TokenSource: access tokens renewed, a replaced refresh
                   token handed back), error.rs (CloudError, is_transient); testing.rs
                   MemoryFolder (feature `testing`)
  fiets-workout/  target.rs (Target, TargetSink), WorkoutParser (a file's text -> Workout
                   { name, blocks, cues }; a Block has optional cadence targets, Resistance is ERG off at a % of the trainer's range
                   (made in the editor only), Repeat is a repeat
                   group; rejects powers that aren't finite numbers; a Cue: a text event's
                   message at an offset into its top-level block, fitting_cues/cue_at),
                   workout_file.rs (read_workout_file: any format, told apart by content,
                   WorkoutFileError), erg.rs (parse_erg: .mrc in % of FTP, .erg in watts of the
                   file's FTP or the rider's; steps and ramps; [COURSE TEXT] as cues), fit_workout.rs (decode_workout:
                   a FIT workout file's steps, power ranges at their middle, repeat steps as
                   repeat groups, nested ones written out, a step's name and notes as a cue in
                   each run; its own reader, CRC checked),
                   validation.rs (validate_blocks/validate_cues: the rules for a workout from the editor),
                   WorkoutPlan (blocks -> target segments with their cadence at absolute
                   offsets, repeat groups unrolled; Step: an interval as the rider sees it, a ramp whole; of_workout: with its cues as CueSpans,
                   shown for their duration or DEFAULT_CUE_MS until the next; same_targets: two
                   workouts however written),
                   live_plan.rs (LivePlan: the plan while it is ridden, with the time and repeats the
                   rider adds; layout: its LiveSteps once they differ from the plan's),
                   zwo.rs (to_zwo: a workout as .zwo with its cues as textevents in the block
                   they fall in, which the parser reads back), recipes/
                   (the built-in workouts: Recipe::make(minutes), deterministic: warm-up and
                   cool-down by share within limits, the main set's length, reps and sets
                   chosen nearest the zone's work share under its cap, endurance around it;
                   outline: the main set chosen; offered_minutes: 15-min steps; catalog.rs:
                   two or three per Zone, ids stored with what is made from them), fit.rs
                   (encode_activity: a WorkoutRecord as a FIT activity file, with the workout's
                   steps and targets as planned and a lap per step ridden), laps.rs (laps: when the
                   ride was in which step, the rider's changes and skips made again on a LivePlan),
                   intensity.rs (Intensity: W added to each power target or a % of it),
                   stats.rs (RideStats::of a WorkoutRecord: distance, average/max/normalized
                   power, IF, TSS, kJ, heart rate, cadence; per second of workout time, a value
                   held 3 s, a gap up to 30 s bridged with a line, None for what wasn't sent),
                   runner.rs (WorkoutHandle: runner task that sets each segment's Target,
                   adjusted by the Intensity (power only) and the step's offset (W, or % of a resistance; SetStepOffset, gone with the
                   step), on a TargetSink, the trainer's TargetWriter
                   in the app, and reports the cue shown; ExtendStep, SetHold and RepeatStep
                   add to its LivePlan; SkipStep jumps to
                   the next step; both name the step meant; start_observed also sends each WorkoutEvent once: paused,
                   resumed, intensity/target changed, skipped, ended, StepChanged: a StepAction (extended, held, offset, ERG off, ...) and the StepRef it was for), record.rs (Measurement,
                   RecordingEvent (Started first), StampedEvent { seq, t_ms }, Recording with
                   workout_ms (the time ridden), its Skips and StepChanges, WorkoutRecord, RecordBuilder: the same code during the ride
                   and on recovery), recorder.rs (RecordingJournal trait: begin/append/
                   finish, all repeatable, its JournalError says whether calling again soon
                   may help and whether the recording is missing (its file set aside);
                   WorkoutRecorder task: stamps and collects, flushes
                   every second and after pause/resume/intensity beside the collecting,
                   keeps every event, files a missing recording again with all of them,
                   keeps everything while the journal fails and calls it less often (1 s
                   doubling to 60 s, 60 s at once when calling again soon can't help),
                   finishes the record; sends
                   each event as a LiveUpdate (try_send) and answers Snapshots::get with
                   the Recording so far and its last seq; unsaved(): the UnsavedRecord from
                   the end until the journal has it; RecordFallback trait: where it goes
                   at exit);
                   testing.rs RecordingSink, MemoryJournal (fail/stall; also a
                   RecordFallback that keeps what it gets) (feature `testing`)
  fiets-store/    the only code that knows SQL: Store (open: returns at once, the file is
                   opened on first use; unavailable: no folder for it), database.rs (Database:
                   the `fiets-db` worker thread owning the one Connection; read/write run a job
                   as one transaction under a RetryPolicy, catch its panics; opening checks the
                   application id and quick_check, sets a damaged file aside, applies WAL/
                   synchronous=FULL/foreign keys, creates the tables or migrates), schema.rs (SCHEMA:
                   version 1, released with v0.1.0, frozen; MIGRATIONS: to_version_2 (syncing:
                   workouts.sync_id, sync_state, sync_clock, sync_account, sync_peers, the
                   triggers; released with v0.2.0), to_version_3 (workouts.recipe_id/
                   recipe_minutes, the link a peer sent while at version 2 taken from the
                   clock, the triggers made anew), to_version_4 (workouts.cues: a workout's
                   cues, their own sync group, the cues a peer sent while at version 2 or 3
                   taken from the clock, the triggers made anew), migrate_if_older: a VACUUM INTO copy `<db>.v<N>-backup-<ms>`, then
                   all in one transaction; a new database runs SCHEMA and every migration;
                   planned_workouts beside completed_workouts, which link a plan; a workout's name
                   only in workouts),
                   sync/ (SyncLog: syncing's half in the database; tables.rs (the synced
                   entities (profile, workouts, tags, plans, rides' summaries, the intervals.icu
                   athlete, devices, deleted events), their keys and column groups (each with
                   the schema version it came with: `since`), the triggers
                   that record each local change in sync_clock with a hybrid logical clock
                   version (sync_state.hlc), frozen with version 2), merge.rs (merge: a peer's
                   fields into the clock (higher version, then site id, wins), then each touched
                   row into its table with the triggers off, a row that fails skipped in a
                   savepoint; a ride from elsewhere: recorded_here 0, no data; two plans of one
                   intervals.icu event: the smaller key stays);
                   ChangeSet (a device's changes or snapshot, codec/changeset.rs v1 with a golden
                   file), changes_since/snapshot/uploaded/merge/peers, devices/rename/remove,
                   start_over_as_new_device, wrote (a file is this database's), profile_choice/
                   keep_profile, SyncAccount per SyncProvider; tests.rs: two databases editing
                   offline and merging),
                   retry.rs (RetryPolicy: Interactive, Background), error.rs (StoreError,
                   is_transient, CodecError; ErrorSink for files set aside), codec/ (Codec
                   trait; block.rs: BlocksCodec, v1 and v2 (v2: resistance; written only for blocks that need it: StoredBlocks), golden files in
                   tests/fixtures/; cues.rs: CuesCodec, the same), workout_library.rs (WorkoutLibrary: import by
                   source_hash (SHA-256 of the file; a file imported before cues were kept takes
                   them when imported again), create (by a created_key UUID) and update
                   from the editor, validated, each with its WorkoutLabels (category, tags in
                   workout_tags); an import whose blocks were updated is no longer its file's, so
                   importing that file again adds a copy; copy_to_library: a copy of a workout, a plan's own
                   from intervals.icu too, by a created_key; list, get, rename, delete;
                   add_from_recipe/add_unlisted_from_recipe and remake: a built-in workout's
                   RecipeLink, which an editor change of the blocks ends),
                   user_profiles.rs (UserProfiles: get, save over row 1; weight in g whatever unit it
                   is shown in; DateFormat, WeightUnit),
                   planned_workouts.rs (PlannedWorkouts: plan (idempotent by plan_key), list a
                   time range, get, reschedule, set_note, delete; each plan with its rides;
                   plan_from_recipe, remake_workout: a built-in workout as the plan's own),
                   last_devices.rs (LastDevices: the device id last connected per DeviceRole,
                   get, remember, forget),
                   intervals.rs (IntervalsLinks: the account (kept while disconnected, another
                   athlete unlinks everything), each plan's event and what they last agreed on
                   (synced_*), pull (an event into a plan, its workout plan_only: outside the
                   library), the events of plans deleted in Fiets, the upload queue
                   (intervals_uploads: queue_new_rides since connecting, due, retry, failed;
                   due_efforts: uploaded rides rated since the RPE last sent, effort_sent)),
                   workout_history.rs (WorkoutHistory: the history's read model: list and
                   list_between a time range (from the columns and the library workout's
                   name, latest first), get, find, delete (never a recording one),
                   set_perceived_effort (easy/moderate/hard/very hard, the rider's, a column);
                   RideLinks: the workout and plan ids),
                   recording_journal.rs (WorkoutJournal: the RecordingJournal, begin/append/
                   finish, each repeatable, Background retries), recovery.rs (Recovery:
                   recover (earlier runs' recordings -> recovered, with RecordBuilder); as
                   the RecordFallback, keep: a file in `<db file>.unsaved/`, which recover
                   imports first), completed_workouts.rs (the rows' SQL the three share),
                   unsaved_records.rs (those files: written
                   atomically, read, removed), codec/ also has
                   journal.rs (one journal event), completed_workout.rs (WorkoutRecord)
                   and unsaved_record.rs (a fallback file, its version inside), v1 and v2
                   (v2: the skips, step changes and resistances), each with a golden file; tests/kill.rs: SIGKILL a recording child,
                   recover, at most ~1 s lost
src/
  routing.tsx      routes: /calendar (also what / redirects to), /library (+ /new, /:id/edit),
                   /device, /workout (only through Ride, not in the sidebar), /profile
                   (+ /sync, /data) (children of App.tsx, which shows them in the AppShell)
  layout/          AppShell (collapsible Sidebar + the page in Chakra's Container: its gutters
                   4/6/8, the same space above and below; a narrow window (a phone) has the
                   BottomNav instead; while a workout runs only /workout, without either;
                   navItems.ts: the pages both list), Page (title, actions + content;
                   every page's root, so they all look alike)
  calendar/        CalendarPage: the plans and the rides together (calendarEntries: a ride
                   ridden for a plan shown is shown with it), as MonthView (weeks Mon-Sun, time
                   ridden per week; each entry with its workout's power profile, a plan not yet
                   ridden dragged to today or a later day (@dnd-kit), its time of day kept,
                   shown there before the reload) or ListView (upcoming, today, past; show earlier; the profiles too), the
                   view remembered, the list in a narrow window; EntryDrawer: a plan (ride,
                   move, note, delete, a built-in one's length, copy its own workout to the library) or a ride (stats, chart, ride again, delete; one recorded on another device: its summary and rating only);
                   PlanDialog: plan a library workout for a day
  library/         LibraryPage: two tabs (remembered), My workouts and Fiets workouts
                   (BuiltInWorkouts: the built-in ones by zone; BuiltInDrawer: pick a length
                   (DurationSlider: the offered lengths by steps, committed when let go), see it
                   made, save, plan (PlanDialog's builtIn) or ride (/workout?builtIn=<id>&minutes=<m>);
                   builtIn.models.ts; useBuiltInWorkouts). My workouts: the library's workouts as cards or a list (name, category, tags,
                   duration, power profile (StoredWorkoutProfile: loaded by id, as in the calendar); LibraryFilterBar: search by name, filters by category,
                   duration and tags, group by category, library.models.ts; new, import; ?workout=<id> opens one); WorkoutDrawer: a workout's
                   blocks and their cues (ride, plan, edit, rename, delete; one from a built-in workout: its length); editor/: WorkoutEditorPage
                   (/library/new, /library/:id/edit: name, category, tags, blocks and repeat
                   groups with duration, power in whole % of FTP (or resistance in %) and cadence, retype, delete at once,
                   reorder by drag and drop (@dnd-kit, a handle per block) or arrows; the cues
                   shown and kept with their block, not edited yet;
                   WorkoutChart preview; asks before leaving unsaved), workoutEditor.models.ts
                   (drafts with keys, the backend's validation rules, duration parsing)
  device/          DevicePage: the Bluetooth status, searching while open (useDiscovery, stop/start),
                   a card per kind (DeviceSection: the device in use (connected, with its live
                   values, or reconnecting), else the last run's one looked for at startup (stop
                   looking; a note once it gave up), and the others found; connect, disconnect);
                   useDevices: get_discovered_devices once, then DEVICES_UPDATED kept app-wide
                   (useFollowDevices in App.tsx), as the backend sends only changes (a reloaded
                   page would wait for the next one), get_devices_in_use fetched again on each,
                   and the reconnect status (useReconnectStatus)
  workout/         WorkoutPage (not in the sidebar: Ride in the library or the calendar opens
                   it; nothing selected goes to the calendar), by the backend's state:
                   ReadyCard (the selected workout at the
                   rider's FTP, the devices, Start), the ride screen (ride/: RideScreen with
                   CueBanner (the cue shown now, in the header, for a workout that has cues),
                   tiles for power against target (tinted by powerDeviation), the interval and
                   the total counting down, heart rate and cadence, fitting the window's
                   height from md on, PauseOverlay over them
                   (Resume, Stop; Ready / Pedal to go on while it waits for pedalling), RideControls at the bottom: this interval's offset in steps of 5 W or 5 % resistance
                   (useIntervalOffset), Hold, +30 s, Repeat and Skip (useIntervalCommands), the intensity in 1 % steps (useIntensity), the offset and the intensity
                   over useTappedValue and latestSender: sent after a pause in the taps, one
                   request at a time; ↑/↓, with Shift, N, E (ERG off/on for this interval: useErgToggle, the resistance remembered), X (longer), H (hold), R (repeat) and Space (useRideKeys); ride.models.ts, tested
                   with Vitest), RideSummary (the ride once saved, how hard it felt asked, until Done),
                   QuitWhileRiding (App.tsx: asks on QUIT_REQUESTED (quit_request_shown),
                   then quit_app). The workout
                   library's hooks (useWorkoutLibrary, useSelectedWorkout), WorkoutProfile
                   (power over time by zone), WorkoutChart (the same with axes, in % of FTP for
                   the editor and in watts, with the ride over it, on the ride screen), BlockList (blocks
                   and repeat groups, with CueLines: each block's cues), the live recording (useLiveRecording: snapshot +
                   recording_update, applyUpdate in liveRecording.models.ts;
                   RecordingChart: power/target and heart rate over workout time,
                   recharts, shared with the calendar's ride details)
  ride/            rideData.models.ts: the RideData and HeartRateData events' payloads
  plan/            the plans' data (usePlannedWorkouts hooks, for a time range); planStatus:
                   done/missed/planned, worked out from the rides and today. Ride on a plan is
                   /workout?plan=<id>, which WorkoutPage selects
  history/         the completed workouts' data (useHistory hooks, for a time range;
                   useCompletedWorkoutOfRecording for the summary), RideRecording (a ride's chart with numbered
                   markers and the list of what happened beside the plan, rideLog.models.ts; in the calendar and the summary), PerceivedEffortPicker (how
                   hard a ride felt, saved at once, picked again to clear; in the summary and
                   the calendar's ride), RideStatsGrid (a ride's
                   numbers in cards by group (rideStats.models.ts), in the calendar and the
                   summary), useRecoveredRidesNotice (App.tsx: a toast once at startup for
                   the rides recovered, recoveredRidesNotice in history.models.ts). Ride again is
                   /workout?workout=<id>. A change to either reloads both
  sync/            SyncConnection (the profile Sync tab's "Sync between devices" card: off with a button
                   per storage the build has (a folder through the directory dialog), signing in,
                   on: where, which profile to keep after connecting, paused while riding, the
                   devices (rename, remove), last sync, sync now, turn off), useSync
                   (useFollowSync in App.tsx: SYNC_STATUS into the query cache, a new revision
                   reloads every query), sync.models.ts
  intervals/       IntervalsConnection (the profile Sync tab's card: connect (asks before another athlete),
                   account, whose the plans are while another device holds it, last sync, sync
                   now, disconnect), RideUpload (a ride's upload: open, upload, try again; in the
                   calendar's ride and the summary), useIntervals (useFollowIntervals in App.tsx:
                   INTERVALS_STATUS into the query cache, a new revision reloads plans and history)
  export/          DataExport (the profile Data tab's card: the format, Export), useExportData (the save
                   dialog, export_data, a toast with what was written), export.models.ts
  profile/         ProfilePage: a tab per subpage (Personal at /profile, Sync at /profile/sync, Data at /profile/data)
                   over the subpage's route; PersonalSettings: read-only rows, one field edited at
                   a time and saved alone (name, weight, FTP, date format, weight unit);
                   SyncSettings: the intervals.icu and sync cards; Section; useUserProfile; useDateFormat +
                   formatDate/formatDateTime (profile.models.ts): how every date is written
e2e/               Playwright tests (*.e2e.ts, playwright.config.ts at the root): library, built-in workouts, plans and the calendar,
                   profile, sync (through a folder in a temp dir), data export. support/: backend.ts (Backend: a fiets-e2e per test with its own database; invoke
                   for setting up and checking), tauriShim.ts (window.__TAURI_INTERNALS__ over HTTP to it, events
                   by polling; the file dialog and opening links go to the test), fixtures.ts (test with
                   backend, fileDialog.willPick(file), openedUrls), globalSetup.ts (cargo build of the server);
                   workouts/: the files imported, through the real parser
  theme.ts         the Chakra system the provider uses: our color scales (each built around one
                   picked main color; orange and teal take black text) and the font, Plus
                   Jakarta Sans, bundled from @fontsource-variable (imported in main.tsx);
                   the charts' series colors are in workout/seriesColors.ts
  components/ui/   Chakra v3 snippets from the CLI (provider, color-mode, toaster, tooltip),
                   imported via the `@/` alias
  components/      ConfirmDelete: what every delete of saved data goes through (says what stays);
                   the editor's blocks are a draft and go at once
                   DateField: a day, typed or picked, in the profile's date format
  useStoredState.ts state kept in localStorage (the sidebar, the calendar's view)
  errors.ts        AppError type + errorMessage() for rejected invokes
  useTauriEvent.ts useTauriEvent (listen while mounted, unlisten on unmount) and
                   useLatestEvent (the latest payload)
```

Data flow: frontend `invoke`s a command (`commands/`), which reads services from `tauri::State`
and leaves orchestration across services (connecting, setting up or replacing the trainer) to
`app/session/`. Everything is managed once in `setup`. Services that may be missing or replaced live in a `Slot<T>`:
`DeviceContext` and `DeviceDiscovery` (created on first use, retried if Bluetooth is unavailable),
`Trainer` (set by `connect_to_device`, the only record of the connected trainer) and
`HeartRateMonitor` (set by `connect_to_heart_rate_monitor`, the same for the monitor).
The store's repositories (`WorkoutLibrary`, `UserProfiles`, `WorkoutHistory`, `Recovery`,
`LastDevices`, `PlannedWorkouts`, `IntervalsLinks` (in `IntervalsService`), `SyncLog` (in
`SyncService`); the
`WorkoutJournal` is `Recordings`') need no slot: they are always managed, and while
the database can't be opened their calls fail with `StoreError::Unavailable`
(`AppError::Storage`, kind `storage`) and try again.
Streaming data goes through tokio `mpsc` channels (the Bluetooth status through a `watch`,
which `get_bluetooth_status` also reads; the measurements through the `MeasurementChannel`
broadcast, which the recorders read too) to an
emitter task (`app/emitters.rs`), which calls `handle.emit(EVENT, payload)`. The frontend
`listen`s. Only `lib.rs`, `app/` and `commands/` may use Tauri or `AppError`, and they send and
receive `ipc/` types, never a domain type as it is;
`devtools/verify_backend.sh` checks that `bluetooth/` and `ride/` use none of these, and that
only `ipc/` (and `AppError`) uses serde. The crates in
`crates/` can't see the app crate at all, and the same script checks they don't depend on
Tauri, that only `fiets-store` uses `rusqlite`, that `fiets-ftms` and `fiets-workout` don't use
serde, that `fiets-store` doesn't use `fiets-ftms`, and that `fiets-intervals` and `fiets-cloud`
use none of the other crates and are the only ones that use `reqwest`.

## Current state / gotchas

- **Chakra UI is v3.** Many examples online are v2 (`colorScheme`, `isDisabled`, `spacing`,
  `<FormControl>`, `as={...}`). Use the v3 API (`colorPalette`, `disabled`, `gap`, `Field.Root`,
  `asChild`). Color mode comes from `next-themes` via `src/components/ui/color-mode.tsx`.
- TanStack Query is `@tanstack/react-query` (v5). The legacy v3 `react-query` package is gone.
- Permissions live in `src-tauri/capabilities/main.json`: only what the frontend uses (core,
  opening a file, saving one, opening a link). A new plugin call from JS needs its permission there.
- The CSP (`app.security.csp` in `tauri.conf.json`) applies to the built app only; `tauri dev`
  loads the Vite server without it. Styles need `'unsafe-inline'` (Chakra's emotion adds
  `<style>` tags at runtime), so `style-src` is left out of Tauri's nonce injection
  (`dangerousDisableAssetCspModification`), which would otherwise switch `'unsafe-inline'` off.
  Something new loaded from outside the app (an image, a font, a request from the webview) needs
  its source added there.
- The app icon's source is `assets/icon.svg`. Render it to a 1024 px PNG (`assets/icon.png`, kept beside it) and run
  `npx tauri icon <png>` to regenerate `src-tauri/icons/` (keep only the files listed in
  `tauri.conf.json` plus the Windows `Square*`/`StoreLogo` ones until mobile is set up).
- Commands return `AppResult<T>` (`app/error.rs`). Module errors are `thiserror` enums that convert
  into `AppError` with `?`. The frontend reads `errorMessage(e)` from `src/errors.ts`.
  Background tasks report errors as the `APP_ERROR` event. `cargo clippy` denies
  `unwrap`/`expect`/`panic!` outside tests.
- **E2E tests** (`e2e/`, `npm run test:e2e`) run the frontend from Vite (port 1430, not
  `tauri dev`'s 1420) in Chromium against the real backend: every command, the database and the
  parsers are the app's, in a `fiets-e2e` process per test (`src-tauri/src/e2e.rs`). Only the OS
  is stood in for: the file dialog (`fileDialog.willPick`) and opening links. Playwright can't
  drive the Tauri window itself (WebKitGTK on Linux). Bluetooth isn't set up at startup, so the
  device page and riding with a trainer aren't covered. Set data up and check it through
  `backend.invoke` (the real commands), not by reaching into the database. Use roles and
  labels for locators; a text like "250 W" is often on a chart too.
- Unit tests cover error, state, workout parser, workout validation, workout plan, ride data, the workout runner
  (and its events), the recording (`RecordBuilder` with property tests, `workout_ms`), the
  ride stats (`RideStats`, with a property test), the
  recorder (against `MemoryJournal`, paused tokio time) and `WorkoutState` (against a recording `TargetSink`, paused tokio time), the target writer
  (against a fake `TrainerControl`), the link
  supervisor (reconnect/backoff against a fake `Link`), scan start/stop/restart counting and
  its pause while connecting (`device_context.rs::ScanState`), following the adapter's on/off state
  (`bluetooth/adapter_state.rs`), the session (`app/session/`: connecting, replacing and
  shutting down the trainer and the heart rate monitor, against `FakePeripheral` and a fake
  `DeviceConnector`), the heart rate monitor (`ride/heart_rate_monitor.rs`), discovery
  (`DeviceDiscovery` against `bluetooth::testing::FakeDeviceEvents`), the FTMS protocol
  (`crates/fiets-ftms`: Indoor Bike Data, control point payloads/responses, status,
  advertisement, byte helpers), and the Heart Rate Service (measurement parser,
  `HeartRateService` against `FakePeripheral`). Control point behaviour is tested against
  `fiets_ftms::testing::SimulatedTrainer`, a spec-checking server double behind the
  `ControlPointTransport` trait. Use it for new control point tests instead of BLE.
  `FitnessMachineService` is generic over `GattPeripheral` (`fiets-ftms/src/gatt.rs`) and is
  tested against `fiets_ftms::testing::FakePeripheral` (link drops, notifications, call log).
  The app crate's tests reach the fakes through the `testing` feature (dev-dependencies).
  `proptest` property tests (in the modules' own test modules) cover the FTMS and heart rate
  byte parsers (no panics on arbitrary bytes, length rules) and `WorkoutPlan` invariants.
  `fiets-store` is tested against real SQLite files in a temp dir, in real time: the worker is a
  thread, and paused tokio time would jump ahead while a test waits for it. One
  `RecordingJournal` suite (`fiets_workout::testing::check_recording_journal`) runs against
  both `MemoryJournal` and `WorkoutJournal`, so the double behaves like the database. Each stored format
  version has a golden file in `crates/fiets-store/tests/fixtures/` that must keep decoding, and
  property tests check that what the parser produces survives encode then decode.
- **Known bugs and spec deviations are tracked in `KNOWN_ISSUES.md`, what Fiets doesn't do
  (yet) in `LIMITATIONS.md`.** Read the relevant sections before changing an area. Remove an
  entry in the same commit that fixes or lifts it, and add new ones you find but don't fix.
- **`PRIVACY.md` is the privacy policy linked from the intervals.icu app registration.** Update it
  in the same commit when what the app stores, sends or asks intervals.icu for changes.

## Where to find more

- `README.md`: what the app does, using it and the data it keeps, for riders
- `docs/DEVELOPMENT.md`: building (client ids), checks and tests, Android debugging, the crates,
  releasing; `docs/CONTRIBUTING.md`: reporting problems and sending pull requests
- `docs/ARCHITECTURE.md`: backend structure (with a diagram of how the parts connect),
  communication principles, state, concurrency, data flows and the database's design decisions
  (no type-level detail)
- `.claude/rules/`: coding conventions, scoped to Rust or frontend files
- `.claude/rules/bluetooth.md`: FTMS protocol guideline (byte order, Indoor Bike Data layout,
  control point, status), plus where the current code deviates from the spec
- `docs/FTMS_v1.0.pdf`: the Fitness Machine Service spec itself. It is Bluetooth SIG
  proprietary, so it's gitignored and not in the repo. Download "Fitness Machine Service 1.0"
  from https://www.bluetooth.com/specifications/specs/ and save it at that path. If it's
  missing, rely on `.claude/rules/bluetooth.md` and say when a detail can't be verified.
- `.claude/agents/`: subagents (rust-backend, react-frontend, ipc-reviewer)
- `.claude/skills/add-tauri-command/`: checklist for adding a command end to end
- `docs/TAURI_REACT_BEST_PRACTICES.md`: long-form background (large, read sections on demand)
