# Syncing between devices: test plan

What is tested automatically today, what still needs an automated test, and a manual script
for the parts only real devices and real accounts can show. The design is in
`docs/ARCHITECTURE.md` (Syncing between devices), what is still open in `LIMITATIONS.md` and `KNOWN_ISSUES.md`
(Syncing between devices).

## 1. What is covered now

| Layer | Where | What it shows |
|---|---|---|
| Merge rules | `crates/fiets-store/src/sync/tests.rs` (28 tests, two or three real SQLite files) | Changes are recorded from the start; the library, tags, plans and profile arrive; merging twice changes nothing; offline edits of different fields both stay; the same field ends the same on both; the latest edit wins however often the other device edited; a device whose clock is behind still edits after what it merged; a delete beats an earlier edit; a tag removed and added again; one file imported on two devices is one workout; a plan before its workout; two plans of one intervals.icu event become one; a ride's summary arrives (not its recording: no detail, no upload there), its rating and delete come back; a ride syncs once filed; the intervals.icu athlete syncs and another one disconnects the other device; a plan made elsewhere is held back from intervals.icu; devices named, renamed and removed; starting over as a new device; the profile choice; a snapshot brings a new device up to date; a row from a newer Fiets is skipped; another storage starts over |
| File format | `codec/changeset.rs` | The v1 golden file decodes and encodes; a newer version is refused |
| Migration | `fiets-store` `lib.rs` tests | The v1 fixture database becomes version 2, keeps its data, gets a backup copy and its rows recorded for syncing |
| Rounds | `src-tauri/src/app/sync/engine.rs` (against `MemoryFolder`) | Two devices offline end with the same data; nothing changed uploads nothing; a device that connects again numbers after its old files; snapshot and pruning; a missing file holds back later ones; a newer Fiets is a warning; a removed device's files go and it stops; a file under this device's id that it never wrote makes it a new device, one it wrote but didn't note is its own |
| Service | `src-tauri/src/app/sync/mod.rs` (temp-dir folders) | Two devices through one folder, the merged hook; turning off stays off; the next start picks the folder up again; a missing folder is refused; a storage the build has no id for is refused; a device removed on another turns syncing off and comes back as a new one; rounds wait while paused |
| intervals.icu | `src-tauri/src/app/intervals/mod.rs`, `crates/fiets-intervals/src/sync.rs` | Another athlete than the plans are linked to is asked about first; another athlete connected elsewhere disconnects this device; a held-back plan isn't created but is linked to its event |
| Cloud crate | `crates/fiets-cloud` | The local folder (atomic writes, iCloud placeholders), Google's authorize URL and PKCE, the loopback listener on any port, a refusal and a wrong state, which errors are transient |
| UI | `src/sync/sync.models.test.ts`, `e2e/sync.e2e.ts` | The card's texts and the profile's differences; turning sync on through a temp folder writes a `.changes.json`, and turning it off |

**Not covered:** Google Drive's HTTP calls (no test talks to them, not
even to a fake server), the token refresh and keychain round trip in the app, Android's
Keystore vault for the second entry, two real app instances, and anything over many days
(snapshots after 7 days, pruning across devices).

## 2. Automated tests to add

In order of what they protect. Each is small enough for one PR.

1. **Convergence property test** (`fiets-store`, `proptest`). Three databases, a random
   sequence of operations per device (create, rename, re-block, tag, untag, delete a workout;
   plan, move, note, delete a plan; edit the profile), with merges at random points and the
   files delivered in random order and with repeats. At the end every device has merged every
   other's changes. Check: all three have the same rows in every synced table (compared by
   sync keys, not integer ids), `PRAGMA foreign_key_check` is empty, and merging everything
   again changes nothing. This is the one test that would catch an order-dependent merge.
2. **Google Drive HTTP tests** (`fiets-cloud`, a local HTTP server such as `wiremock`, base
   URLs made injectable): list with paging (`nextPageToken`), read, create, overwrite, delete, delete of a missing file is
   fine, 401 becomes `Unauthorized` and `with_token` refreshes once, 429 and 5xx are transient,
   `storageQuotaExceeded` is `Full`, the name→id cache after another device created the file.
   The recorded responses come from Google's API docs; replace them with real
   ones from section 4.
3. **Token refresh in the service** (`app/sync`, `MemoryVault`, a fake OAuth endpoint): an
   expired access token is renewed, a replaced refresh token is saved to the vault, a refused
   refresh sets `needsReconnect` and stops the loop until "Connect again".
4. **Two-backend e2e test** (`e2e/sync.e2e.ts`): two `fiets-e2e` processes with their own
   databases and one temp folder. Create a workout and a plan in the first, sync both, and
   check the second's library and calendar in the UI. Then delete on the second and see it go
   on the first. This is the only test through every layer at once.
5. **Migration from a real rider database**: a fixture made by v0.1.0 with rides, imports,
   editor workouts, tags, plans linked to intervals.icu and a deleted event (the current
   `fiets.v1.db` is small). Check every row is recorded and that a second device gets them.
6. **Clock edges** (`engine.rs`): the snapshot interval is reached by `now` going back (a
   device's clock set back) or jumping ahead; files with sequence numbers past `u32`; a file
   that isn't JSON or isn't ours in the folder is skipped with a warning, not a stuck round.
7. **Pruning with three devices**: one device away past two of another's snapshots catches up
   from the newest one and loses nothing a still-present file held.

## 3. Manual setup

You need two devices that run Fiets at the same time. One computer can't run two instances
(single-instance plugin); use two computers, a computer and the Android phone, or a second OS
user account on Linux (each has its own data folder and keychain).

1. Build with Google's client id and secret (`docs/DEVELOPMENT.md`, "Cloud storage for
   syncing"). Without them, only "A folder…" is offered, which is enough for sections 5–9.
2. Start each device with its log saved:
   ```sh
   npm run tauri dev 2>&1 | tee ~/fiets-sync-$(hostname)-$(date +%F).log
   ```
   Sync logs under the targets `Sync` and `SyncEngine`.
3. A debug build uses `~/.local/share/dev.fiets/fiets-dev.db`. Copy it aside first; section 10
   needs a copy of a version-1 database too (one from v0.1.0).
4. Optional: `sqlite3`, to look at `sync_state` (the site id), `sync_peers` and `sync_clock`.
5. Call the devices **A** and **B** below. Give their profiles different FTPs and weights, a
   few different workouts and plans, and a ride each before connecting.

Tick the boxes as you go and note anything odd in the results table at the end.

## 4. Google Drive: signing in and the files

On A (desktop).

- [ ] Profile → Sync → Sync between devices: **Google Drive** is there. Click it: the browser opens
      Google's consent page. It asks only for "its own configuration data" and offline access.
- [ ] Allow: the browser says "Fiets is connected to Google Drive", the card says "Syncing
      through Google Drive (<account>)" within a few seconds, then "No other device syncs here
      yet.", and lists this device under its computer's name.
- [ ] The files are there, hidden (Drive settings → Manage apps → Fiets shows its hidden data
      size). Names look like `fiets-v1-<site>-0000000001.changes.json`.
- [ ] Deny on the consent page: the card goes back to off with an error, nothing is stored.
- [ ] Click a storage, then **Cancel** in the card before signing in: back to off at once.
      Then sign in again: it works.
- [ ] Restart Fiets: still connected, no browser opens (the refresh token from the keychain).
- [ ] Revoke Fiets at Google (Account → Third-party access), then **Sync now**: the card says the
      storage no longer accepts Fiets's access and offers **Connect again**, which works.
- [ ] Leave Fiets running over an hour (access tokens expire): rounds keep working; the log
      shows a refresh, no error in the card.
- [ ] **Turn off**: the card is off, the keychain entry `cloud sync` is gone, the files stay
      in the storage, the library and plans stay on the device.

Checks the Google registration (`LIMITATIONS.md`, Syncing between devices). Note the consent wording and any warning
screens ("unverified app").

## 5. Two devices: the data arrives

Connect A, then B, to the same storage (any; the folder works if both see it, e.g. a
Syncthing-synced directory).

- [ ] Within about 5 s on B: both devices are listed, by their names, B as "This device". A
      lists them too after its next round (at most 3 min, or **Sync now**).
- [ ] B's library has A's workouts and A's has B's, with their categories, tags and power
      profiles. A workout file imported on both before connecting is there once.
- [ ] The calendars have both devices' plans on the right days, with their notes. A plan of a
      library workout opens that workout.
- [ ] The profile: B (which connected last) asks which profile to keep, showing the fields
      that differ. **Keep this device's** puts B's profile on A too; on another try **Keep the
      synced one** keeps A's. A doesn't ask.
- [ ] Rides: each calendar has both devices' rides. A plan ridden on A shows as done on B.
      Opening A's ride on B says it was recorded on another device, with how hard it felt
      (change it on B → A has it) and no chart or upload. Deleting it on B deletes it on A.
- [ ] The pages refresh by themselves when the other device's changes arrive; no reload needed.

## 6. Devices

- [ ] Rename B on A → B shows the new name, and so does A after B's next round.
- [ ] Remove B on A (it asks first) → A no longer lists B; B's files are gone from the storage.
      On B, within a round: syncing is off, saying another device removed it; its data stays.
      Turn it on again on B: it comes back as a new device, nothing doubled.
- [ ] Copy A's database to B's data folder (B quit), start B, connect to the same storage:
      within two rounds one of them says the database was copied and now syncs as its own
      device; both are listed, nothing doubled or lost.
- [ ] Ride on A while B makes changes: A's card says syncing is paused while riding; the
      changes arrive within seconds of the workout ending.

## 7. Edits while both are online

Each step: change on one device, wait about 10 s, look at the other. Note the delay.

- [ ] Rename a workout on A → B. Change its blocks in the editor on B → A (the power profile
      changes too).
- [ ] Add and remove a tag on A → B. Change the category on B → A.
- [ ] Create a workout in the editor on B → A. Plan it, then delete it on A → gone on B; the
      plan stays on both, without its workout, as it does on one device.
- [ ] Plan a workout on A → B. Drag it to another day on B → A. Add a note on A → B. Delete
      it on B → A.
- [ ] Copy a plan's own intervals.icu workout to the library on A → B has it in the library.
- [ ] Change FTP, weight, date format and weight unit on A → B (the weight shown in B's unit).
- [ ] **Sync now** with nothing changed: nothing new in the storage (no empty files).

## 8. Offline edits and conflicts

Take B offline (Wi-Fi off, or stop the sync client for a folder). Make the changes on both,
then bring B back and press **Sync now** on both, twice.

- [ ] Different fields of one workout: A renames, B changes its blocks → both changes on both.
- [ ] The same field: A renames three times, then B once, later → both show B's name (the
      latest edit wins).
- [ ] A deletes a workout, B renames it → deleted on both.
- [ ] A deletes a plan, B moves it → deleted on both.
- [ ] A edits a plan's note, B deletes that plan's workout → the workout is gone on both, the
      plan stays with A's note and no workout; no error.
- [ ] Both plan the same workout for the same day → two plans (they are separate plans).
- [ ] Ten changes on B while offline, then online: one new file from B, all ten arrive.

## 9. Restarts, gaps and many files

- [ ] Quit A in the middle of a round (right after a change, before 5 s pass), start it again:
      the change goes up, nothing twice.
- [ ] Quit B, make changes on A for a while (several rounds), start B: it catches up in one
      round.
- [ ] Turn off on B, make changes on A, turn on again on B with the same storage: B merges
      everything, A's data is unchanged, B's old files aren't overwritten (B's numbers go on
      from where they were).
- [ ] Connect B to a *different* storage, then back: it starts over and merges again; nothing
      lost or doubled.
- [ ] More than 50 changes files from A (a script of small edits, or rename one workout 50
      times with **Sync now**): A writes a `.snapshot.json`, and on its next snapshot its
      older files are deleted. B keeps up throughout.
- [ ] A third device C connects after A's files were pruned: it gets everything from the
      snapshots.
- [ ] Delete one of A's changes files by hand in the storage: B waits (no error, A's later
      changes don't arrive) until A's next snapshot. Note how this shows in the card (known
      issue).
- [ ] A folder storage on iCloud Drive (macOS or Windows): let iCloud evict the `Fiets sync`
      folder ("Remove download"), then sync: the files download and merge, nothing is skipped.

## 10. Updating from v0.1.0

- [ ] Start this version with a copy of a real v0.1.0 database: it opens, a
      `<db>.v1-backup-<time>` file is beside it, every workout, plan, ride (with its chart and
      upload state) and setting is there, startup takes no noticeably longer.
- [ ] Connect sync: everything in it arrives on B (the backfilled rows).
- [ ] Start v0.1.0 on the backup file: it still opens (the backup is a complete v1 database).
- [ ] Start v0.1.0 on the migrated database: it refuses it as newer and keeps it unchanged.

## 11. intervals.icu together with sync

With intervals.icu connected on A only, then on both (decision 3).

- [ ] A connects → B's intervals.icu card says the plans are linked to A's athlete and offers
      to connect here too. B connects the same athlete: no question asked.
- [ ] A pulls a planned event from intervals.icu → the plan and its own workout reach B; B
      shows it linked.
- [ ] Both connected, both pull the same event before syncing → after syncing there is one plan
      on each device, and no second event on intervals.icu.
- [ ] Both connected, a new plan made on A → A creates its event; B, after syncing, doesn't
      create one (held back for an hour) and links the plan to A's event. One event in all.
- [ ] B signs in as another athlete → it asks first. Cancel: nothing changes. Connect anyway
      (signing in again): B's plans are unlinked, and A's card says another device connected
      intervals.icu as that athlete and asks to connect again.
- [ ] Delete a linked plan on B (intervals.icu disconnected there) → it goes on A, and A
      deletes the event on intervals.icu.
- [ ] After a merge, A's intervals.icu sync runs within a few seconds (the merged hook).

## 12. Android

On the phone, with the computer as the other device (folder isn't offered on Android).

- [ ] Google Drive: signing in through the loopback redirect works, or note Google's error
      page (decision 2). Note whether it finishes when the browser returns or only after
      switching to Fiets.
- [ ] Force-stop and start: still connected (the Keystore entry `cloud sync`), and the
      intervals.icu connection still works (its entry kept its old name).
- [ ] Sections 5 and 6 in short: a workout and a plan each way.
- [ ] Put Fiets in the background for 5 min, change something on the computer, open Fiets:
      the change arrives within seconds of opening (no background sync, decision 12).
- [ ] During a ride, change something on the computer: the phone's card says paused, the
      change arrives after the ride (decision 17).

## 13. Failures the rider can see

- [ ] Network off mid-round: the card shows an error, the next round (about 60 s) goes
      through once it's back, the error is gone.
- [ ] Storage full (a nearly full Google Drive, or a small loop-mounted folder): a clear error, no
      data lost, it syncs once there's room.
- [ ] The picked folder is removed or unmounted: an error naming the folder; plugging it back
      in recovers.
- [ ] A file from a "newer Fiets" (copy a changes file and set `"format_version": 2`): the
      card shows the update warning, everything else still syncs.
- [ ] Linux without a Secret Service: connecting fails with the keychain's error, not a
      silent state.

## Results

| Section | Step | Devices / storage | Time | What happened |
|---|---|---|---|---|
| | | | | |

Afterwards: add what broke to `KNOWN_ISSUES.md` (Syncing between devices), remove the
entries in `LIMITATIONS.md` a run answered, and turn a manual step that found a bug into an
automated test from section 2 where one can show it.
