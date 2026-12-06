# Syncing between devices: open decisions

_As of 2026-12-06, branch `feat/multi-device-sync`._

What is built is described in `docs/ARCHITECTURE.md` (Data flows → Syncing between devices);
what it does wrong today is in `KNOWN_ISSUES.md`. This file lists what still needs a decision,
each with the options and a recommendation. **Blocking** means sync can't ship to riders without
it.

## Decided while building (revisit if the reason changes)

| Decision | Why | Revisit if |
|---|---|---|
| **No cr-sqlite.** Its model (a per-field CRDT: a version per field, the site id breaking ties, a causal length for deletes) is written in SQL triggers and Rust in `fiets-store`. | It needs a nightly Rust toolchain and a native extension built for every platform (Android too). Its last release, 0.16.3, is old and it looks dormant. Its CRRs allow no UNIQUE keys besides the primary key and no checked foreign keys, so the v1 schema would have to be rebuilt table by table. | cr-sqlite is maintained again and ships for Android, or the synced tables grow so much that hand-written merge code gets costly. |
| **Rides don't sync**, as `todo.md` planned: the activities stay with intervals.icu. | It's the todo's split, and rides are the bulk of the data. | See decision 5. It has visible consequences. |
| **One flat folder of files, each device writing only its own**, not one shared database file. | Works on every storage, synced folders too, with no locking and no conflicted copies. | Never, probably. |
| **Opt-in**: nothing leaves the device until the rider picks a storage. "Turn off" forgets the storage and the token and keeps the data and the files. | As asked. | See decision 9. |
| **The schema goes to version 2** (the first migration), with a `VACUUM INTO` backup copy first. | The released v1 is frozen. | — |

## Blocking

### 1. Registering Fiets with Dropbox, Google and Microsoft

No build has client ids yet, so the three providers are untested against the real services
(the folder storage and the merge are tested). Someone has to own these registrations, as for
intervals.icu.

- **Dropbox**: an app with "App folder" access. New apps are in *development* status (up to
  500 users) until Dropbox approves them for *production*. The redirect URI must match exactly,
  port included: Fiets uses `http://127.0.0.1:41828/sync/callback`.
- **Google**: a "Desktop app" OAuth client with the `drive.appdata` scope. Find out whether that
  scope needs Google's app verification; an app in *testing* mode is limited to 100 listed
  test users, and its refresh tokens expire after 7 days.
- **Microsoft**: an Entra app registration for personal and work accounts, "Mobile and desktop
  applications", `http://localhost:41828/sync/callback`, `Files.ReadWrite.AppFolder` and
  `offline_access`. Publisher verification is optional, but without it work accounts may need
  their admin's consent.

**Recommendation:** register all three under the same account as the intervals.icu app, add the
ids as repository secrets (`release.yml` already passes them), and run
the manual checks in decision 16 before a release says "sync".

### 2. Signing in on Android (and later iOS)

Signing in uses a listener on 127.0.0.1, as intervals.icu does on Android today. Google steers
Android apps away from loopback redirects towards an *Android* client type, and Microsoft
expects MSAL or a `msauth://` redirect on Android. So the desktop registrations may not work
from the phone at all.

- **a)** Try the loopback flow on a phone with each provider and keep it where it works.
- **b)** Use a custom URL scheme (`dev.fiets://sync/callback`) through Tauri's deep-link plugin,
  registered as each provider's mobile redirect. That's more setup, but it's what the providers
  document.
- **c)** On Android, offer only the providers that work and say so.

**Recommendation:** a) first, since it costs an afternoon with the phone. If Google or Microsoft
refuse it, b) for them.

### 3. intervals.icu on more than one device

The plans' links to intervals.icu sync, but each device has its own connection. If two devices
are both connected and both push a new plan before they have synced with each other, two
events get created for one plan. The plan keeps one of them (whichever link wins), and the
other event is later pulled back in as a second plan. The opposite case is handled: two plans
pulled from the same event become one. Connecting another intervals.icu athlete on one device
also unlinks every plan on every device.

- **a)** Let only one device talk to intervals.icu. The others show its connection read-only
  ("connected on the laptop").
- **b)** Sync the account too, and have each device ask for its own token. Then hold back
  pushing a plan's *creation* to intervals.icu until the plan has gone through at least one
  sync round.
- **c)** Leave it as it is and document "connect intervals.icu on one device".

**Recommendation:** b). It keeps intervals.icu usable from the phone, the hold-back is small,
and the account row syncing also stops the "another athlete unlinks everything" surprise
(connecting another athlete would ask first).

## Should be decided before release

### 4. Apple: which iCloud

Apple has no public REST API for iCloud Drive that other apps' Linux or Android builds could
call.

| Apple option | Where it works | What it takes |
|---|---|---|
| **iCloud Drive as a folder** (built: "A folder…") | macOS (`~/Library/Mobile Documents/com~apple~CloudDocs`), Windows with iCloud for Windows | Nothing more. Files iCloud evicted (`.name.icloud`) are listed and read once downloaded. |
| **The app's own iCloud container** (`NSUbiquitousContainer`) | iOS, iPadOS, macOS: Apple devices only | The Apple Developer Program, an iCloud entitlement and a Swift plugin. Fits once iOS is built. |
| **A folder picked in the Files app** on iOS (a security-scoped bookmark) | iOS | A small Swift plugin. It reaches the same iCloud Drive folder the Mac uses. |
| **CloudKit** (Web Services / CloudKit JS for non-Apple platforms) | Everywhere, with an Apple ID sign-in in a web view | A CloudKit container and an API token, records instead of files, and a fourth backend. Its Web Services see little use. |

There's no option for Linux or Android at all (no iCloud client exists there).

**Recommendation:** keep the folder for macOS and Windows now. When iOS is built, add a
Files-app folder picker on iOS that points at the same `Fiets sync` folder, so a Mac and an
iPhone meet in iCloud Drive with no new backend. Skip CloudKit unless someone without a Mac
asks for iCloud.

### 5. Rides on the other devices

Since rides don't sync, a plan ridden on the laptop shows as *missed* in the phone's calendar,
and each device's history only has its own rides. intervals.icu doesn't fix this, because
Fiets uploads to it but never downloads activities.

- **a)** Sync a ride's *summary* row only: start, end, status, the workout and plan links,
  perceived effort and summary columns, a few hundred bytes. The detail and chart open only
  on the device that recorded it.
- **b)** Sync whole rides (`completed_workouts.data`, which is about 100 to 300 kB per hour of
  JSON). That's the simplest for the rider, but a lot of data for a phone.
- **c)** Download activities from intervals.icu as rides.
- **d)** Keep it as it is.

**Recommendation:** a). The calendar is right everywhere, and it fits the sync model: one more
entity, keyed by `recording_id`. Its perceived effort is already a column.

### 6. How a conflict on the same field is decided

Today a field's version counts its changes, as in cr-sqlite. If the phone renames a workout
three times offline and the laptop renames it once, later, the phone wins, because three changes
beat one even though the laptop's was the latest. Deletes win over concurrent edits.

- **a)** Keep counters. They're immune to wrong clocks, but "latest" isn't what wins.
- **b)** Hybrid logical clocks (wall time plus a counter): the latest edit wins, unless a
  device's clock is far off. This means a new format version and a migration of the clock's
  versions.

**Recommendation:** b) before release. It's what riders expect, and changing it later would
mean a second file format. Keep "a delete wins".

### 7. The first sync of two devices that both have data

Connecting a second device merges everything. The profile is decided field by field, and for
equal versions the device with the greater random site id wins, so it's effectively a coin
toss. The same workout file imported on both devices becomes one workout, but two identical
workouts made in the editor stay two.

- **a)** When a device connects to a folder that already has other devices' files, ask:
  "Keep this device's profile, or the other's?"
- **b)** Leave the coin toss as it is and document it.

**Recommendation:** a), for the profile only. Duplicates in the library are easy to delete.

### 8. Encrypting the files

The files are plain JSON in the rider's storage: name, weight, FTP, workouts, plans and notes.
The provider can read them.

- **a)** Leave them plain, as now. PRIVACY.md says so.
- **b)** Optional end-to-end encryption with a passphrase entered on each device (for example
  XChaCha20-Poly1305 with a key from Argon2).

**Recommendation:** a) for the first release, b) on request. A forgotten passphrase loses the
cloud copy, but every device still has everything.

### 9. What "Turn off" should offer

Today it forgets the token and leaves this device's files in the storage, and the other devices
keep merging them.

- Offer "Also delete this device's files from the storage"?
- Offer "Remove a device", so its files stop being read and listed among the other devices?
- Show device names? The files would then carry a name such as "Lyn's laptop" (see PRIVACY.md).

**Recommendation:** a device name (the OS host name, editable) and "Remove a device" in the card.
Delete the files only when asked.

### 10. A copied database

A database restored from a backup onto a second device keeps the first one's site id. The two
then write files under the same name and overwrite each other.

**Recommendation:** detect it. If the folder has a file of "this" device with a higher number
than this database has written, take a new site id, then upload everything again. It's cheap,
and it also covers a restore on the same device.

## Can wait

11. **A folder on Android** (Syncthing users would want it): it needs the Storage Access
    Framework (`content://` trees) behind `CloudFolder`. The folder option is hidden on mobile
    today.
12. **Syncing in the background on phones**: today sync runs only while Fiets is open (at
    start, after changes, every 3 minutes). WorkManager on Android and BGTaskScheduler on iOS
    could run a round now and then.
13. **The timings**: polling every 5 s for local changes, a pull every 3 minutes, a snapshot
    every 7 days or 50 files. Fine for now; check the providers' rate limits once real users
    sync (Google's per-user quota is generous, Dropbox's isn't documented).
14. **Tombstones and the clock grow forever**: every deleted row keeps a clock row. That's tiny
    for this data. Compact it once all devices have seen a snapshot newer than the delete.
15. **Devices on different Fiets versions**: a newer sync file format is refused with a warning
    in the card. A newer *stored* format inside a value, such as blocks `format_version` 2, is
    merged, but the older Fiets can't open that workout. Should a device refuse to sync until it
    is updated? Recommendation: keep the warning, and say in release notes when a version
    changes a synced format.
16. **The manual test**: add a "Syncing" section to `docs/HARDWARE_TEST.md` (it isn't hardware,
    but it's the manual script): two devices per provider, offline edits on both, a delete
    against an edit, connecting a third device after the snapshots, turning off and on again.
17. **Syncing during a ride**: rounds keep running while riding. They're short and on other
    threads, but pausing them during a workout would remove any doubt.
