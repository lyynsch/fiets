//! One sync round with the cloud folder: merge the other devices' new files, upload this
//! device's changes, and now and then a snapshot, after which its older files go.
//!
//! Each device writes only its own files, `fiets-v1-<site>-<seq>.changes.json` (its changes
//! since the file before) and `...snapshot.json` (everything it had merged), so two devices never
//! write the same file and no storage needs locking. A device reads another's changes files in
//! order; when the next one is gone (pruned) it reads that device's latest snapshot instead,
//! which holds all of them. A file that hasn't arrived yet (a folder another program syncs)
//! leaves the files after it for a later round.
//!
//! A device the rider removed (on any device) is ignored, and its files are deleted. A file
//! under this device's name that it never wrote means its database was copied to another
//! device: this one starts over under a new name, so the two never write the same files.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::time::Duration;

use fiets_cloud::error::CloudError;
use fiets_cloud::folder::CloudFolder;
use fiets_store::error::{CodecError, StoreError};
use fiets_store::sync::{ChangeSet, ChangeSetKind, SyncLog};
use thiserror::Error;

const LOGGER_TARGET: &str = "SyncEngine";
const PREFIX: &str = "fiets-v1-";
/** A snapshot at least this often while the device changes anything */
pub const SNAPSHOT_INTERVAL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/** ... or once it has written this many changes files since the last one */
pub const SNAPSHOT_AFTER_FILES: u64 = 50;
/** How long a file under this device's name may stay unreadable before it counts as damaged */
pub const UNREADABLE_GRACE_MS: i64 = 60 * 60 * 1000;

#[derive(Debug, Error)]
pub enum RoundError {
    #[error(transparent)]
    Cloud(#[from] CloudError),
    #[error(transparent)]
    Storage(#[from] StoreError),
    /** A file under this device's name that can't be read: still arriving, or damaged */
    #[error("{name} in the storage can't be read yet ({reason}). Syncing waits for it.")]
    OwnFileUnreadable { name: String, reason: String },
}

impl RoundError {
    pub fn is_unauthorized(&self) -> bool {
        matches!(self, RoundError::Cloud(CloudError::Unauthorized(_)))
    }
}

/**
 * What a round did.
 */
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoundReport {
    /** Rows the other devices' changes wrote here */
    pub rows_changed: usize,
    /** Rows that couldn't be merged (from a newer Fiets) */
    pub skipped: usize,
    /** The other devices that have files in the folder */
    pub devices: usize,
    pub uploaded: bool,
    /** Problems that didn't stop the round, such as a device running a newer Fiets */
    pub warnings: Vec<String>,
    /** Another device removed this one: it no longer syncs */
    pub removed: bool,
    /** This database was a copy of another device's: it syncs as a new device from now on */
    pub started_over: bool,
}

/** A sync file's name, taken apart */
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct FileName<'a> {
    site: &'a str,
    seq: u64,
    kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Changes,
    Snapshot,
}

impl FileName<'_> {
    fn parse(name: &str) -> Option<FileName<'_>> {
        let rest = name.strip_prefix(PREFIX)?;
        let (rest, kind) = if let Some(rest) = rest.strip_suffix(".changes.json") {
            (rest, Kind::Changes)
        } else {
            (rest.strip_suffix(".snapshot.json")?, Kind::Snapshot)
        };
        let (site, seq) = rest.rsplit_once('-')?;
        let site_ok = !site.is_empty() && site.chars().all(|c| c.is_ascii_alphanumeric());
        site_ok.then_some(())?;
        Some(FileName {
            site,
            seq: seq.parse().ok()?,
            kind,
        })
    }
}

fn file_name(site: &str, seq: u64, kind: Kind) -> String {
    let kind = match kind {
        Kind::Changes => "changes",
        Kind::Snapshot => "snapshot",
    };
    format!("{PREFIX}{site}-{seq:010}.{kind}.json")
}

/**
 * Merges what is new from the other devices, then uploads this device's changes and, when
 * due, a snapshot. `now` is unix ms. A round on its own: an unreadable file under this
 * device's name is always waited for.
 */
#[cfg(test)]
pub async fn round(
    folder: &dyn CloudFolder,
    log: &SyncLog,
    device_name: &str,
    now: i64,
) -> Result<RoundReport, RoundError> {
    round_after(
        folder,
        log,
        device_name,
        now,
        &mut UnreadableOwnFile::default(),
    )
    .await
}

/**
 * A round that follows the ones before: `unreadable` is what they found unreadable under this
 * device's name, so a file that stays so is deleted in the end.
 */
pub async fn round_after(
    folder: &dyn CloudFolder,
    log: &SyncLog,
    device_name: &str,
    now: i64,
    unreadable: &mut UnreadableOwnFile,
) -> Result<RoundReport, RoundError> {
    let mut site = log.site_id().await?;
    let names = folder.list().await?;
    let mut files: BTreeMap<&str, Vec<FileName<'_>>> = BTreeMap::new();
    for name in names.iter().filter_map(|name| FileName::parse(name)) {
        files.entry(name.site).or_default().push(name);
    }
    let mut report = RoundReport::default();

    for removed in log.removed_devices().await? {
        for file in files.remove(removed.as_str()).into_iter().flatten() {
            let name = file_name(file.site, file.seq, file.kind);
            if let Err(e) = folder.delete(&name).await {
                log::warn!(target: LOGGER_TARGET, "Could not delete {name} of a removed device: {e}");
            }
        }
    }

    if own_files_written_elsewhere(folder, log, &site, &files, now, unreadable).await? {
        log::warn!(target: LOGGER_TARGET, "Another device writes as this one (a copy of its database): starting over as a new device");
        log.start_over_as_new_device(device_name).await?;
        site = log.site_id().await?;
        report.started_over = true;
    }
    report.devices = files.keys().filter(|s| **s != site).count();
    if report.devices == 0 {
        log.refresh_profile_before().await?;
    }

    let peers: BTreeMap<String, u64> = log
        .peers()
        .await?
        .into_iter()
        .map(|peer| (peer.site, peer.applied_seq))
        .collect();
    for (peer, peer_files) in files.iter_mut().filter(|(s, _)| **s != site) {
        peer_files.sort();
        let applied = peers.get(*peer).copied().unwrap_or(0);
        if let Err(e) = pull(folder, log, peer_files, applied, &mut report).await {
            match e {
                RoundError::Storage(StoreError::Codec(CodecError::UnknownVersion(_))) => {
                    report.warnings.push(
                        "Another device runs a newer Fiets. Update Fiets here to sync its changes."
                            .into(),
                    );
                }
                e => return Err(e),
            }
        }
    }

    if log.removed().await? {
        report.removed = true;
        return Ok(report);
    }
    push(folder, log, &site, now, &mut report).await?;
    snapshot_and_prune(folder, log, &site, files.get(site.as_str()), now).await?;
    log.set_last_sync(now).await?;
    Ok(report)
}

/**
 * Looks at the files under this device's name that come after what it noted it wrote. Right
 * after connecting again they are its own from before: the next file comes after them. A
 * file it wrote and then stopped before noting holds nothing new to it. Any other is from a
 * copy of its database on another device: true.
 *
 * One that can't be read (half there, or damaged) is neither: the round waits for it, rather
 * than start over as a new device or write over it. Once it has stayed the same for
 * `UNREADABLE_GRACE_MS`, it is damaged for good: it is deleted (nobody can read it, and the
 * other devices wait for it) and the file before it is looked at instead. This device's
 * changes are still in its database, so its next file holds them again; a copy that wrote it
 * finds a file under its name it didn't write, and starts over with everything it has.
 */
async fn own_files_written_elsewhere(
    folder: &dyn CloudFolder,
    log: &SyncLog,
    site: &str,
    files: &BTreeMap<&str, Vec<FileName<'_>>>,
    now: i64,
    unreadable: &mut UnreadableOwnFile,
) -> Result<bool, RoundError> {
    let account = log.account().await?.ok_or(StoreError::SyncNotConnected)?;
    let mut after_noted: Vec<&FileName<'_>> = files
        .get(site)
        .into_iter()
        .flatten()
        .filter(|f| f.seq >= account.next_seq)
        .collect();
    after_noted.sort_by(|a, b| b.seq.cmp(&a.seq));
    let Some(newest) = after_noted.first() else {
        return Ok(false);
    };
    if account.next_seq <= 1 {
        log.files_up_to(newest.seq).await?;
        return Ok(false);
    }
    for last in after_noted {
        let name = file_name(site, last.seq, last.kind);
        let bytes = match folder.read(&name).await {
            Ok(bytes) => bytes,
            Err(CloudError::NotFound(_)) => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        let wrote = match ChangeSet::decode(&bytes) {
            Ok(set) => log.wrote(set).await?,
            // A newer Fiets with this device's name: not this one
            Err(StoreError::Codec(CodecError::UnknownVersion(_))) => false,
            Err(e) => {
                if !unreadable.damaged_for_good(&name, &bytes, now) {
                    return Err(RoundError::OwnFileUnreadable {
                        name,
                        reason: e.to_string(),
                    });
                }
                log::warn!(target: LOGGER_TARGET, "{name} has stayed unreadable, deleting it: {e}");
                folder.delete(&name).await?;
                *unreadable = UnreadableOwnFile::default();
                continue;
            }
        };
        *unreadable = UnreadableOwnFile::default();
        if !wrote {
            return Ok(true);
        }
        log.files_up_to(last.seq).await?;
        return Ok(false);
    }
    Ok(false)
}

/**
 * The unreadable file under this device's name a round last found: which, what it held and
 * since when. A round that finds it the same again knows how long it has been so.
 */
#[derive(Debug, Default)]
pub struct UnreadableOwnFile {
    seen: Option<Unreadable>,
}

#[derive(Debug)]
struct Unreadable {
    name: String,
    /** A hash of its bytes */
    content: u64,
    /** Unix ms */
    since: i64,
}

impl UnreadableOwnFile {
    /** Whether `name`, holding `bytes`, has been so for `UNREADABLE_GRACE_MS` at `now` */
    fn damaged_for_good(&mut self, name: &str, bytes: &[u8], now: i64) -> bool {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let content = hasher.finish();
        match &self.seen {
            Some(seen) if seen.name == name && seen.content == content => {
                now.saturating_sub(seen.since) >= UNREADABLE_GRACE_MS
            }
            _ => {
                self.seen = Some(Unreadable {
                    name: name.to_owned(),
                    content,
                    since: now,
                });
                false
            }
        }
    }
}

/** Merges one device's files after `applied`, in order, through a snapshot over a gap */
async fn pull(
    folder: &dyn CloudFolder,
    log: &SyncLog,
    files: &[FileName<'_>],
    mut applied: u64,
    report: &mut RoundReport,
) -> Result<(), RoundError> {
    let changes: Vec<u64> = files
        .iter()
        .filter(|f| f.kind == Kind::Changes && f.seq > applied)
        .map(|f| f.seq)
        .collect();
    let snapshot = files
        .iter()
        .filter(|f| f.kind == Kind::Snapshot && f.seq > applied)
        .map(|f| f.seq)
        .max();
    let next_missing = changes.first() != Some(&applied.saturating_add(1));
    if let (true, Some(snapshot)) = (next_missing, snapshot) {
        let Some(site) = files.first().map(|f| f.site) else {
            return Ok(());
        };
        if merge_file(folder, log, site, snapshot, Kind::Snapshot, report).await? {
            applied = snapshot;
        }
    }
    for seq in changes {
        if seq <= applied {
            continue;
        }
        if seq != applied.saturating_add(1) {
            // Not arrived yet, or pruned since the listing: a later round.
            break;
        }
        let Some(site) = files.first().map(|f| f.site) else {
            break;
        };
        if !merge_file(folder, log, site, seq, Kind::Changes, report).await? {
            break;
        }
        applied = seq;
    }
    Ok(())
}

/** Reads and merges one file. False if it is gone or isn't what its name says. */
async fn merge_file(
    folder: &dyn CloudFolder,
    log: &SyncLog,
    site: &str,
    seq: u64,
    kind: Kind,
    report: &mut RoundReport,
) -> Result<bool, RoundError> {
    let name = file_name(site, seq, kind);
    let bytes = match folder.read(&name).await {
        Ok(bytes) => bytes,
        Err(CloudError::NotFound(_)) => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let set = match ChangeSet::decode(&bytes) {
        Ok(set) => set,
        Err(e @ StoreError::Codec(CodecError::UnknownVersion(_))) => return Err(e.into()),
        Err(e) => {
            log::warn!(target: LOGGER_TARGET, "{name} can't be read, waiting for it: {e}");
            return Ok(false);
        }
    };
    if set.site != site || set.seq != seq {
        log::warn!(target: LOGGER_TARGET, "{name} holds file {} of {}, skipped", set.seq, set.site);
        return Ok(false);
    }
    let merged = log.merge(set).await?;
    log::info!(target: LOGGER_TARGET, "Merged {name}: {merged:?}");
    report.rows_changed += merged.rows;
    report.skipped += merged.skipped;
    Ok(true)
}

/** Uploads the local changes since the last upload, as this device's next file */
async fn push(
    folder: &dyn CloudFolder,
    log: &SyncLog,
    site: &str,
    now: i64,
    report: &mut RoundReport,
) -> Result<(), RoundError> {
    let account = log.account().await?.ok_or(StoreError::SyncNotConnected)?;
    let local = log.changes_since(account.exported_version).await?;
    if local.changes.is_empty() {
        return Ok(());
    }
    let seq = account.next_seq;
    let set = ChangeSet {
        site: site.to_owned(),
        seq,
        kind: ChangeSetKind::Changes,
        created_at: now,
        changes: local.changes,
    };
    folder
        .write(&file_name(site, seq, Kind::Changes), set.encode()?)
        .await?;
    log.uploaded(seq, local.up_to).await?;
    report.uploaded = true;
    Ok(())
}

/**
 * Writes a snapshot when one is due, then deletes this device's files that no other device
 * needs any more: its changes up to the snapshot before, and its older snapshots. A device
 * that was away longer reads the new snapshot.
 */
async fn snapshot_and_prune(
    folder: &dyn CloudFolder,
    log: &SyncLog,
    site: &str,
    own_files: Option<&Vec<FileName<'_>>>,
    now: i64,
) -> Result<(), RoundError> {
    let account = log.account().await?.ok_or(StoreError::SyncNotConnected)?;
    let last = account.next_seq.saturating_sub(1);
    let (previous_seq, previous_at) = account.snapshot.unwrap_or((0, account.connected_at));
    let interval = i64::try_from(SNAPSHOT_INTERVAL.as_millis()).unwrap_or(i64::MAX);
    let due = last > previous_seq
        && (last - previous_seq >= SNAPSHOT_AFTER_FILES
            || now.saturating_sub(previous_at) >= interval);
    if !due {
        return Ok(());
    }
    let snapshot = log.snapshot().await?;
    let set = ChangeSet {
        site: site.to_owned(),
        seq: last,
        kind: ChangeSetKind::Snapshot,
        created_at: now,
        changes: snapshot.changes,
    };
    folder
        .write(&file_name(site, last, Kind::Snapshot), set.encode()?)
        .await?;
    log.snapshot_written(last, now).await?;
    log::info!(target: LOGGER_TARGET, "Wrote snapshot {last}");

    for file in own_files.into_iter().flatten() {
        let old = match file.kind {
            Kind::Changes => file.seq <= previous_seq,
            Kind::Snapshot => file.seq < last,
        };
        if old {
            folder.delete(&file_name(site, file.seq, file.kind)).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use fiets_cloud::testing::MemoryFolder;
    use fiets_store::user_profiles::{DateFormat, UserProfile, WeightUnit};
    use fiets_store::workout_library::WorkoutLabels;
    use fiets_store::Store;
    use fiets_workout::workout_parser::{Block, Workout};

    use super::*;

    const DAY: i64 = 24 * 60 * 60 * 1000;

    // Real SQLite in a temp dir, in real time.

    #[test]
    fn a_file_name_comes_apart_again() {
        let name = file_name("ab12", 7, Kind::Snapshot);

        assert_eq!(name, "fiets-v1-ab12-0000000007.snapshot.json");
        assert_eq!(
            FileName::parse(&name),
            Some(FileName {
                site: "ab12",
                seq: 7,
                kind: Kind::Snapshot
            })
        );
        assert_eq!(FileName::parse("notes.txt"), None);
        assert_eq!(FileName::parse("fiets-v1-a-b-1.changes.json"), None);
    }

    #[tokio::test]
    async fn two_devices_editing_offline_end_with_the_same_data() {
        let folder = MemoryFolder::default();
        let ((_da, a), (_db, b)) = (device().await, device().await);
        a.profiles.save(&profile(Some(250))).await.unwrap();
        let entry = a
            .library
            .create(&workout("Threshold", 1.0), &WorkoutLabels::default())
            .await
            .unwrap();
        round(&folder, &a.sync, "Device", 0).await.unwrap();
        let first = round(&folder, &b.sync, "Device", 0).await.unwrap();
        assert!(first.rows_changed >= 2, "{first:?}");
        assert_eq!(first.devices, 1);

        // Offline on both
        a.library.rename(entry.id, "Threshold 2x20").await.unwrap();
        let on_b = b.library.list().await.unwrap()[0].id;
        b.plans.plan(on_b, 1_000, Some("from B")).await.unwrap();
        b.profiles.save(&profile(Some(265))).await.unwrap();

        round(&folder, &b.sync, "Device", 1).await.unwrap();
        round(&folder, &a.sync, "Device", 1).await.unwrap();
        round(&folder, &b.sync, "Device", 2).await.unwrap();

        for device in [&a, &b] {
            let library = device.library.list().await.unwrap();
            assert_eq!(library.len(), 1);
            assert_eq!(library[0].name, "Threshold 2x20");
            let plans = device.plans.list(0, i64::MAX).await.unwrap();
            assert_eq!(plans.len(), 1);
            assert_eq!(plans[0].note.as_deref(), Some("from B"));
            assert_eq!(plans[0].workout_name.as_deref(), Some("Threshold 2x20"));
            let ftp = device.profiles.get().await.unwrap().unwrap().ftp_w;
            assert_eq!(ftp, Some(265));
        }
    }

    #[tokio::test]
    async fn nothing_changed_uploads_nothing() {
        let folder = MemoryFolder::default();
        let (_dir, a) = device().await;
        a.profiles.save(&profile(Some(250))).await.unwrap();

        assert!(round(&folder, &a.sync, "Device", 0).await.unwrap().uploaded);
        assert!(!round(&folder, &a.sync, "Device", 1).await.unwrap().uploaded);
        assert_eq!(folder.names().len(), 1);
    }

    #[tokio::test]
    async fn a_device_that_connects_again_writes_after_its_files_in_the_folder() {
        let folder = MemoryFolder::default();
        let (_dir, a) = device().await;
        a.profiles.save(&profile(Some(250))).await.unwrap();
        round(&folder, &a.sync, "Device", 0).await.unwrap();

        a.sync.disconnect().await.unwrap();
        a.sync
            .connect(
                fiets_store::sync::SyncProvider::Folder,
                None,
                Some("/x"),
                "Device",
            )
            .await
            .unwrap();
        round(&folder, &a.sync, "Device", 1).await.unwrap();

        let site = a.sync.site_id().await.unwrap();
        assert_eq!(
            folder.names(),
            [
                file_name(&site, 1, Kind::Changes),
                file_name(&site, 2, Kind::Changes)
            ]
        );
    }

    #[tokio::test]
    async fn a_snapshot_prunes_older_files_and_brings_a_late_device_up_to_date() {
        let folder = MemoryFolder::default();
        let ((_da, a), (_dc, c)) = (device().await, device().await);
        let t0 = a.sync.account().await.unwrap().unwrap().connected_at;
        for ftp in 1..=3 {
            a.profiles.save(&profile(Some(200 + ftp))).await.unwrap();
            round(&folder, &a.sync, "Device", t0).await.unwrap();
        }
        // A week later: a snapshot of file 4, whose changes stay for now
        a.profiles.save(&profile(Some(250))).await.unwrap();
        round(&folder, &a.sync, "Device", t0 + 8 * DAY)
            .await
            .unwrap();
        // Another week: the files up to that snapshot go
        a.profiles.save(&profile(Some(260))).await.unwrap();
        round(&folder, &a.sync, "Device", t0 + 16 * DAY)
            .await
            .unwrap();

        let site = a.sync.site_id().await.unwrap();
        assert_eq!(
            folder.names(),
            [
                file_name(&site, 5, Kind::Changes),
                file_name(&site, 5, Kind::Snapshot)
            ]
        );
        round(&folder, &c.sync, "Device", t0 + 16 * DAY)
            .await
            .unwrap();
        assert_eq!(c.profiles.get().await.unwrap().unwrap().ftp_w, Some(260));
        assert_eq!(c.sync.peers().await.unwrap()[0].applied_seq, 5);
    }

    #[tokio::test]
    async fn a_file_that_has_not_arrived_holds_back_the_ones_after_it() {
        let folder = MemoryFolder::default();
        let ((_da, a), (_db, b)) = (device().await, device().await);
        a.profiles.save(&profile(Some(201))).await.unwrap();
        round(&folder, &a.sync, "Device", 0).await.unwrap();
        a.profiles.save(&profile(Some(202))).await.unwrap();
        round(&folder, &a.sync, "Device", 0).await.unwrap();
        let site = a.sync.site_id().await.unwrap();
        let first = file_name(&site, 1, Kind::Changes);
        let held = folder.read(&first).await.unwrap();
        folder.delete(&first).await.unwrap();

        round(&folder, &b.sync, "Device", 0).await.unwrap();
        assert_eq!(b.profiles.get().await.unwrap(), None);

        folder.write(&first, held).await.unwrap();
        round(&folder, &b.sync, "Device", 0).await.unwrap();
        assert_eq!(b.profiles.get().await.unwrap().unwrap().ftp_w, Some(202));
    }

    #[tokio::test]
    async fn a_device_on_a_newer_fiets_is_a_warning_not_a_failure() {
        let folder = MemoryFolder::default();
        let (_db, b) = device().await;
        folder
            .write(
                &file_name("ffff", 1, Kind::Changes),
                br#"{"format_version": 2}"#.to_vec(),
            )
            .await
            .unwrap();
        b.profiles.save(&profile(Some(250))).await.unwrap();

        let report = round(&folder, &b.sync, "Device", 0).await.unwrap();

        assert_eq!(report.warnings.len(), 1);
        assert!(report.uploaded);
    }

    #[tokio::test]
    async fn a_removed_device_s_files_go_and_it_stops_syncing() {
        let folder = MemoryFolder::default();
        let ((_da, a), (_db, b)) = (device().await, device().await);
        a.profiles.save(&profile(Some(250))).await.unwrap();
        b.profiles.save(&profile(Some(260))).await.unwrap();
        round(&folder, &a.sync, "A", 0).await.unwrap();
        round(&folder, &b.sync, "B", 0).await.unwrap();
        round(&folder, &a.sync, "A", 1).await.unwrap();
        let phone = b.sync.site_id().await.unwrap();

        a.sync.remove_device(&phone).await.unwrap();
        let report = round(&folder, &a.sync, "A", 2).await.unwrap();

        assert_eq!(report.devices, 0);
        assert!(folder.names().iter().all(|name| !name.contains(&phone)));
        b.profiles.save(&profile(Some(270))).await.unwrap();
        let removed = round(&folder, &b.sync, "B", 3).await.unwrap();
        assert!(removed.removed);
        assert!(!removed.uploaded, "it no longer writes");
        assert!(folder.names().iter().all(|name| !name.contains(&phone)));
    }

    #[tokio::test]
    async fn a_file_under_this_device_s_name_that_it_never_wrote_makes_it_a_new_device() {
        let folder = MemoryFolder::default();
        let (_dir, a) = device().await;
        a.profiles.save(&profile(Some(250))).await.unwrap();
        round(&folder, &a.sync, "Laptop", 0).await.unwrap();
        a.profiles.save(&profile(Some(255))).await.unwrap();
        round(&folder, &a.sync, "Laptop", 1).await.unwrap();
        let site = a.sync.site_id().await.unwrap();
        // A copy of the database, restored elsewhere, wrote its own file 3 meanwhile.
        let mut copy = a.sync.snapshot().await.unwrap().changes;
        for change in &mut copy {
            change.version += 1;
        }
        let set = ChangeSet {
            site: site.clone(),
            seq: 3,
            kind: ChangeSetKind::Changes,
            created_at: 2,
            changes: copy,
        };
        folder
            .write(&file_name(&site, 3, Kind::Changes), set.encode().unwrap())
            .await
            .unwrap();

        let report = round(&folder, &a.sync, "Laptop", 3).await.unwrap();

        assert!(report.started_over);
        let new = a.sync.site_id().await.unwrap();
        assert_ne!(new, site);
        assert!(folder.names().contains(&file_name(&new, 1, Kind::Changes)));
        assert_eq!(report.devices, 1, "the copy is the other device now");
    }

    #[tokio::test]
    async fn a_damaged_file_under_this_device_s_name_holds_the_round_back() {
        let folder = MemoryFolder::default();
        let (_dir, a) = device().await;
        a.profiles.save(&profile(Some(250))).await.unwrap();
        round(&folder, &a.sync, "Laptop", 0).await.unwrap();
        a.profiles.save(&profile(Some(255))).await.unwrap();
        let site = a.sync.site_id().await.unwrap();
        let next = a.sync.account().await.unwrap().unwrap().next_seq;
        let name = file_name(&site, next, Kind::Changes);
        // Written, then cut short by a sync client before it was noted
        folder
            .write(&name, b"{\"v\":1,\"site\"".to_vec())
            .await
            .unwrap();

        let error = round(&folder, &a.sync, "Laptop", 2).await.unwrap_err();

        assert!(
            matches!(error, RoundError::OwnFileUnreadable { .. }),
            "{error}"
        );
        assert_eq!(
            a.sync.site_id().await.unwrap(),
            site,
            "still the same device"
        );
        assert_eq!(folder.read(&name).await.unwrap(), b"{\"v\":1,\"site\"");
    }

    #[tokio::test]
    async fn a_file_under_this_device_s_name_that_stays_unreadable_is_written_again() {
        let folder = MemoryFolder::default();
        let (_dir, a) = device().await;
        a.profiles.save(&profile(Some(250))).await.unwrap();
        round(&folder, &a.sync, "Laptop", 0).await.unwrap();
        a.profiles.save(&profile(Some(255))).await.unwrap();
        let site = a.sync.site_id().await.unwrap();
        let next = a.sync.account().await.unwrap().unwrap().next_seq;
        let name = file_name(&site, next, Kind::Changes);
        let mut unreadable = UnreadableOwnFile::default();
        let start = 1_000_000;

        folder.write(&name, b"{\"v\":1".to_vec()).await.unwrap();
        assert!(
            round_after(&folder, &a.sync, "Laptop", start, &mut unreadable)
                .await
                .is_err()
        );
        // Still arriving: the wait starts again
        folder
            .write(&name, b"{\"v\":1,\"si".to_vec())
            .await
            .unwrap();
        assert!(round_after(
            &folder,
            &a.sync,
            "Laptop",
            start + UNREADABLE_GRACE_MS,
            &mut unreadable
        )
        .await
        .is_err());
        assert!(round_after(
            &folder,
            &a.sync,
            "Laptop",
            start + 2 * UNREADABLE_GRACE_MS - 1,
            &mut unreadable
        )
        .await
        .is_err());

        let report = round_after(
            &folder,
            &a.sync,
            "Laptop",
            start + 2 * UNREADABLE_GRACE_MS,
            &mut unreadable,
        )
        .await
        .unwrap();

        assert!(!report.started_over);
        assert_eq!(
            a.sync.site_id().await.unwrap(),
            site,
            "still the same device"
        );
        let written = ChangeSet::decode(&folder.read(&name).await.unwrap()).unwrap();
        assert_eq!(written.site, site, "its changes written again in its place");
        assert!(a.sync.wrote(written).await.unwrap());
    }

    #[tokio::test]
    async fn a_file_it_wrote_but_did_not_note_is_its_own() {
        let folder = MemoryFolder::default();
        let (_dir, a) = device().await;
        a.profiles.save(&profile(Some(250))).await.unwrap();
        round(&folder, &a.sync, "Laptop", 0).await.unwrap();
        a.profiles.save(&profile(Some(255))).await.unwrap();
        let site = a.sync.site_id().await.unwrap();
        let account = a.sync.account().await.unwrap().unwrap();
        let local = a
            .sync
            .changes_since(account.exported_version)
            .await
            .unwrap();
        let set = ChangeSet {
            site: site.clone(),
            seq: account.next_seq,
            kind: ChangeSetKind::Changes,
            created_at: 1,
            changes: local.changes,
        };
        folder
            .write(
                &file_name(&site, account.next_seq, Kind::Changes),
                set.encode().unwrap(),
            )
            .await
            .unwrap();

        let report = round(&folder, &a.sync, "Laptop", 2).await.unwrap();

        assert!(!report.started_over);
        assert_eq!(a.sync.site_id().await.unwrap(), site);
        assert_eq!(a.sync.account().await.unwrap().unwrap().next_seq, 4);
    }

    async fn device() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
        store
            .sync
            .connect(
                fiets_store::sync::SyncProvider::Folder,
                None,
                Some("/shared"),
                "Device",
            )
            .await
            .unwrap();
        (dir, store)
    }

    fn profile(ftp_w: Option<u16>) -> UserProfile {
        UserProfile {
            name: "Lyn".into(),
            weight_g: None,
            ftp_w,
            date_format: DateFormat::System,
            weight_unit: WeightUnit::Kg,
        }
    }

    fn workout(name: &str, power: f64) -> Workout {
        Workout {
            name: name.into(),
            blocks: vec![Block::SteadyState {
                duration_ms: 600_000,
                power,
                cadence: None,
            }],
            cues: vec![],
        }
    }
}
