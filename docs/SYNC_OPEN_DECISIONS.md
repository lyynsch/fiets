# Syncing between devices: decisions

_As of 2026-12-07, branch `feat/sync-decisions`._

What is built is described in `docs/ARCHITECTURE.md` (Data flows → Syncing between devices);
what it does wrong today is in `KNOWN_ISSUES.md`; how to try it by hand is
`docs/SYNC_TEST_PLAN.md`. This file lists what was decided and what still needs deciding.
**Blocking** means sync can't ship to riders without it.

## Decided

| Decision | Why | Revisit if |
|---|---|---|
| **No cr-sqlite.** Its model (a version per field, the site id breaking ties, a causal length for deletes) is written in SQL triggers and Rust in `fiets-store`. | It needs a nightly Rust toolchain and a native extension built for every platform (Android too), and looks dormant. Its CRRs allow no UNIQUE keys besides the primary key and no checked foreign keys. | cr-sqlite is maintained again and ships for Android. |
| **One flat folder of files, each device writing only its own**, not one shared database file. | Works on every storage, synced folders too, with no locking and no conflicted copies. | Never, probably. |
| **Opt-in**: nothing leaves the device until the rider picks a storage. "Turn off" forgets the storage and the token and keeps the data and the files. | As asked. | — |
| **The schema goes to version 2** (the first migration), with a `VACUUM INTO` backup copy first. Version 2 is unreleased, so it was still edited for the decisions below. | The released v1 is frozen. | Once v2 ships it is frozen too. |
| **Google Drive and a folder only.** Dropbox and OneDrive were removed. | One registration to own and verify first. | Riders ask for another storage: `CloudFolder` makes one a file in `fiets-cloud`. |
| **intervals.icu on more than one device (3):** the account row syncs; each device signs in for its own token. A plan made on another device isn't created on intervals.icu here for an hour (`HOLD_BACK_MS`), by which time the device that made it has. Connecting another athlete than the plans are linked to asks first; a device whose account was changed elsewhere forgets its token and says so. | Keeps intervals.icu usable from the phone without duplicate events. | Duplicates turn up anyway (a device offline for over an hour that made a plan). |
| **Apple (4):** iCloud Drive as a folder on macOS and Windows. A Files-app folder picker on iOS once iOS is built. No CloudKit. | No public iCloud Drive API for other platforms. | Someone without a Mac asks for iCloud. |
| **Rides (5):** a ride's summary syncs (start, end, status, times, workout, plan, perceived effort), keyed by its recording id. Its chart, numbers and upload stay on the device that recorded it (`recorded_here`). | The calendar and plan status are right everywhere, for a few hundred bytes a ride. | Riders want the chart everywhere: sync `data` too, or download activities from intervals.icu. |
| **Conflicts (6):** the latest edit wins: a field's version is a hybrid logical clock (wall ms × 65536 + a counter), raised past every version merged. A delete still wins over a concurrent edit. | What riders expect. | A device with a clock far ahead wins until real time catches up (`KNOWN_ISSUES.md`). |
| **First sync (7):** when this device's profile and the synced one differ after connecting, the card asks which to keep. While no other device's files are in the storage, this device's profile as it is now is the one offered once they come (a folder's sync client may bring them late); the device whose profile lost the merge is the one asked. | The coin toss surprised. | — |
| **Encryption (8):** the files stay plain JSON. | A passphrase is easy to lose; PRIVACY.md says the provider can read them. | Riders ask: XChaCha20-Poly1305 with an Argon2 key, optional. |
| **Devices (9):** each device has a name (the computer's name, editable on any device) and can be removed from another: its files are deleted and ignored, and when it next syncs it turns syncing off and starts over as a new device. Turning off never deletes files. | The card shows who syncs. | — |
| **A copied database (10):** a file under this device's id that it didn't write (a later number than it noted, with changes it hasn't got) makes it take a new site id and upload everything again. A file there it can't read (half there, damaged) holds the round back instead, until it has stayed the same for an hour: then it is deleted and written again (`UNREADABLE_GRACE_MS`). | Two devices writing under one name would overwrite each other. | — |
| **Different Fiets versions (15):** a newer sync file format is refused with a warning in the card; release notes say when a version changes a synced format. | — | — |
| **The manual test (16):** `docs/SYNC_TEST_PLAN.md`. | — | — |
| **During a ride (17):** rounds pause while a workout runs or is paused, and go on when it ends. | Removes any doubt about the ride. | — |

## Blocking

### 1. Registering Fiets with Google

No build has a Google client id yet, so Google Drive is untested against the real service (the
folder storage and the merge are tested).

- A "Desktop app" OAuth client with the `drive.appdata` scope. Find out whether that scope needs
  Google's app verification; an app in *testing* mode is limited to 100 listed test users, and
  its refresh tokens expire after 7 days.
- Desktop clients accept a loopback redirect on any port, which Fiets now uses
  (`http://127.0.0.1:<any>/sync/callback`).

**Recommendation:** register it under the same account as the intervals.icu app, add
`FIETS_GOOGLE_CLIENT_ID` and `FIETS_GOOGLE_CLIENT_SECRET` as repository secrets (`release.yml`
passes them), and run `docs/SYNC_TEST_PLAN.md` before a release says "sync".

### 2. Signing in on Android (and later iOS)

Signing in uses a listener on 127.0.0.1, as intervals.icu does on Android today. Google steers
Android apps away from loopback redirects towards an *Android* client type.

**Recommendation:** try the loopback flow on a phone first. If Google refuses it, a custom URL
scheme (`dev.fiets://sync/callback`) through Tauri's deep-link plugin. Needs a phone.

## Can wait

11. **A folder on Android** (Syncthing users would want it): it needs the Storage Access
    Framework (`content://` trees) behind `CloudFolder`. The folder option is hidden on mobile
    today.
12. **Syncing in the background on phones**: today sync runs only while Fiets is open (at
    start, after changes, every 3 minutes). WorkManager on Android and BGTaskScheduler on iOS
    could run a round now and then.
13. **The timings**: polling every 5 s for local changes, a pull every 3 minutes, a snapshot
    every 7 days or 50 files. Check Google's rate limits once real riders sync.
14. **Tombstones and the clock grow forever**: every deleted row keeps a clock row. That's tiny
    for this data. Compact it once all devices have seen a snapshot newer than the delete.
