//! Syncing the rider's data between their devices, without a server of Fiets's: each device
//! writes its changes as files into the rider's own cloud storage, and merges the other
//! devices' files. This module is the database's half: what changed here (`changes_since`,
//! `snapshot`), merging a peer's changes (`merge`) and where each device's files are up to.
//!
//! The model is cr-sqlite's, in plain SQL: triggers (`tables.rs`) record each local change of a
//! synced row in `sync_clock`, field by field. A field's version is a hybrid logical clock (the
//! time of the edit, kept ahead of every version seen); on a merge the higher version wins, a
//! tie goes to the greater site id, so every device ends with the same value whatever order the
//! files come in, and that is the latest edit. A row's existence is a field of its own whose
//! version is odd while it exists: a delete beats an edit made before it was seen.

mod merge;
pub(crate) mod tables;

use std::sync::Arc;

use rusqlite::{params, OptionalExtension, Transaction};

use crate::codec::changeset::ChangeSetCodec;
use crate::database::{unix_ms_now, Database};
use crate::error::StoreError;
use crate::retry::RetryPolicy;
use crate::user_profiles::{profile_in, UserProfile};

pub use merge::MergeReport;

/**
 * One field of one synced row, as a device last wrote it.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /** Which table, such as "workout" */
    pub entity: String,
    /** The row, as every device knows it */
    pub key: String,
    /** A group of columns, "" for whether the row exists */
    pub field: String,
    /** The group's values as a JSON array, None for "" */
    pub value: Option<String>,
    pub version: i64,
    /** The device that wrote it */
    pub site: String,
}

/**
 * What one device wrote into the cloud at once: its changes since its previous file, or a
 * snapshot of everything it has merged.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeSet {
    pub site: String,
    /** The device's file number: 1, 2, ... */
    pub seq: u64,
    pub kind: ChangeSetKind,
    /** Unix ms */
    pub created_at: i64,
    pub changes: Vec<Change>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeSetKind {
    /** The device's own changes since its file `seq - 1` */
    Changes,
    /** Everything the device had merged when it wrote file `seq`, its own changes up to it too */
    Snapshot,
}

impl ChangeSet {
    /** The file's bytes: versioned JSON */
    pub fn encode(&self) -> Result<Vec<u8>, StoreError> {
        Ok(ChangeSetCodec::encode(self)?.into_bytes())
    }

    /** Fails with `CodecError::UnknownVersion` for a file from a newer Fiets */
    pub fn decode(bytes: &[u8]) -> Result<ChangeSet, StoreError> {
        Ok(ChangeSetCodec::decode(bytes)?)
    }
}

/** Where the devices meet */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncProvider {
    GoogleDrive,
    /** A folder on this computer that another program keeps in step (iCloud Drive, Syncthing) */
    Folder,
}

/**
 * The cloud storage this device syncs through, and how far its own files are.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncAccount {
    pub provider: SyncProvider,
    /** Whose storage, as the provider says */
    pub account_name: Option<String>,
    /** The folder, for `SyncProvider::Folder` */
    pub folder: Option<String>,
    pub connected_at: i64,
    pub last_sync_at: Option<i64>,
    /** The local changes up to this version are uploaded */
    pub exported_version: i64,
    /** This device's next file */
    pub next_seq: u64,
    /** Its last snapshot's file, and when it was written */
    pub snapshot: Option<(u64, i64)>,
}

/** Another device, and how far its files are merged */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub site: String,
    pub applied_seq: u64,
    /** Unix ms, when a new file of theirs was last merged */
    pub seen_at: i64,
}

/**
 * A device that syncs, as the rider named it.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncDevice {
    pub site: String,
    pub name: String,
    pub this_device: bool,
    /** Unix ms, when a new file of theirs was last merged here; None for this device */
    pub seen_at: Option<i64>,
}

/**
 * The two profiles a device that just connected may keep: the one it had, and the one the
 * other devices' merged into it.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileChoice {
    pub this_device: UserProfile,
    pub synced: UserProfile,
}

/**
 * The local changes from a version on, up to `up_to`
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalChanges {
    pub changes: Vec<Change>,
    pub up_to: i64,
}

/**
 * The database's half of syncing. Each device's data stays its own until the rider connects a
 * cloud storage: the changes are recorded either way, so connecting later sends everything.
 */
#[derive(Clone)]
pub struct SyncLog {
    database: Database,
}

impl SyncLog {
    pub(crate) fn new(database: Database) -> SyncLog {
        SyncLog { database }
    }

    /** This device's site id: random, made with the database */
    pub async fn site_id(&self) -> Result<String, StoreError> {
        self.database
            .read(RetryPolicy::Background, |tx| {
                Ok(tx.query_row("SELECT site_id FROM sync_state", [], |row| row.get(0))?)
            })
            .await
    }

    /** The version of the last local change: it goes up with each */
    pub async fn local_version(&self) -> Result<i64, StoreError> {
        self.database
            .read(RetryPolicy::Background, local_version)
            .await
    }

    pub async fn account(&self) -> Result<Option<SyncAccount>, StoreError> {
        self.database.read(RetryPolicy::Interactive, account).await
    }

    /**
     * Syncs through `provider` from now on, as `device_name` unless the device has a name.
     * Another storage than before starts over: every local change is uploaded again, every
     * peer's file merged again (which changes nothing that is merged already), and the
     * profile is kept aside for the rider to choose, should the other devices' differ.
     */
    pub async fn connect(
        &self,
        provider: SyncProvider,
        account_name: Option<&str>,
        folder: Option<&str>,
        device_name: &str,
    ) -> Result<SyncAccount, StoreError> {
        let account_name = account_name.map(str::to_owned);
        let folder = folder.map(str::to_owned);
        let device_name = device_name.to_owned();
        let now = unix_ms_now();
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                let same = account(tx)?.is_some_and(|previous| {
                    previous.provider == provider
                        && previous.account_name == account_name
                        && previous.folder == folder
                });
                if !same {
                    tx.execute("DELETE FROM sync_account", [])?;
                    tx.execute("DELETE FROM sync_peers", [])?;
                    tx.execute(
                        "INSERT INTO sync_account (id, provider, account_name, folder, connected_at)
                         VALUES (1, ?1, ?2, ?3, ?4)",
                        params![provider_name(provider), account_name, folder, now],
                    )?;
                    // The devices of another storage don't sync through this one: forgotten
                    // here only (not a change the others get), until their files say otherwise.
                    // Removed ones stay removed.
                    tx.execute_batch(
                        "UPDATE sync_state SET applying = 1;
                         DELETE FROM sync_clock WHERE entity = 'device'
                           AND row_key != (SELECT site_id FROM sync_state)
                           AND row_key IN (SELECT row_key FROM sync_clock
                                           WHERE entity = 'device' AND field = ''
                                             AND version % 2 = 1);
                         DELETE FROM sync_devices
                           WHERE site_id != (SELECT site_id FROM sync_state);
                         UPDATE sync_state SET applying = 0;",
                    )?;
                    tx.execute_batch(
                        "DELETE FROM sync_profile_before;
                         INSERT INTO sync_profile_before
                           (id, name, weight_g, ftp_w, date_format, weight_unit)
                         SELECT id, name, weight_g, ftp_w, date_format, weight_unit
                         FROM user_profile;",
                    )?;
                }
                tx.execute(
                    "INSERT INTO sync_devices (site_id, name)
                     VALUES ((SELECT site_id FROM sync_state), ?1) ON CONFLICT DO NOTHING",
                    [&device_name],
                )?;
                account(tx)?.ok_or(StoreError::SyncNotConnected)
            })
            .await
    }

    /**
     * Stops syncing: forgets the storage and how far each device's files are merged. The
     * data stays, and so does what changed, should the rider connect again.
     */
    pub async fn disconnect(&self) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Interactive, |tx| {
                tx.execute_batch(
                    "DELETE FROM sync_account; DELETE FROM sync_peers;
                     DELETE FROM sync_profile_before;",
                )?;
                Ok(())
            })
            .await
    }

    /**
     * Makes this device a new one to the others, named `device_name`: a new site id, its
     * own changes uploaded again under it from file 1. For a database that is a copy of
     * another device's (both would write the same files), and for a device another removed.
     */
    pub async fn start_over_as_new_device(&self, device_name: &str) -> Result<(), StoreError> {
        let device_name = device_name.to_owned();
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                let old: String =
                    tx.query_row("SELECT site_id FROM sync_state", [], |row| row.get(0))?;
                tx.execute_batch(
                    "UPDATE sync_state SET site_id = lower(hex(randomblob(16)));
                     UPDATE sync_account SET exported_version = 0, next_seq = 1,
                       snapshot_seq = NULL, snapshot_at = NULL;",
                )?;
                tx.execute(
                    "UPDATE sync_clock SET site_id = (SELECT site_id FROM sync_state)
                     WHERE site_id = ?1 AND db_version > 0",
                    [&old],
                )?;
                tx.execute(
                    "INSERT INTO sync_devices (site_id, name)
                     VALUES ((SELECT site_id FROM sync_state), ?1)",
                    [&device_name],
                )?;
                Ok(())
            })
            .await
    }

    /** The devices that sync through the storage, this one first */
    pub async fn devices(&self) -> Result<Vec<SyncDevice>, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, |tx| {
                let mut statement = tx.prepare(
                    "SELECT d.site_id, d.name, d.site_id = s.site_id, p.seen_at
                     FROM sync_devices d JOIN sync_state s
                     LEFT JOIN sync_peers p ON p.site_id = d.site_id
                     ORDER BY d.site_id != s.site_id, d.name COLLATE NOCASE, d.site_id",
                )?;
                let devices = statement.query_map([], |row| {
                    Ok(SyncDevice {
                        site: row.get(0)?,
                        name: row.get(1)?,
                        this_device: row.get(2)?,
                        seen_at: row.get(3)?,
                    })
                })?;
                Ok(devices.collect::<Result<_, _>>()?)
            })
            .await
    }

    /** Names a device, for every device. A name of spaces only is refused. */
    pub async fn rename_device(&self, site: &str, name: &str) -> Result<(), StoreError> {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(StoreError::EmptyName);
        }
        let site = site.to_owned();
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "UPDATE sync_devices SET name = ?1 WHERE site_id = ?2",
                    params![name, site],
                )?;
                Ok(())
            })
            .await
    }

    /**
     * Removes another device from syncing, on every device: its files are no longer read,
     * and it stops syncing once it hears of it. What it synced stays. This device can't be
     * removed; turn syncing off instead.
     */
    pub async fn remove_device(&self, site: &str) -> Result<(), StoreError> {
        let site = site.to_owned();
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "DELETE FROM sync_devices
                     WHERE site_id = ?1 AND site_id != (SELECT site_id FROM sync_state)",
                    [&site],
                )?;
                tx.execute("DELETE FROM sync_peers WHERE site_id = ?1", [&site])?;
                Ok(())
            })
            .await
    }

    /** The devices that were removed: their files are ignored */
    pub async fn removed_devices(&self) -> Result<Vec<String>, StoreError> {
        self.database
            .read(RetryPolicy::Background, |tx| {
                let mut statement = tx.prepare(
                    "SELECT row_key FROM sync_clock
                     WHERE entity = 'device' AND field = '' AND version % 2 = 0",
                )?;
                let sites = statement.query_map([], |row| row.get(0))?;
                Ok(sites.collect::<Result<_, _>>()?)
            })
            .await
    }

    /** Whether another device removed this one from syncing */
    pub async fn removed(&self) -> Result<bool, StoreError> {
        self.database
            .read(RetryPolicy::Background, |tx| {
                Ok(tx
                    .query_row(
                        "SELECT version % 2 = 0 FROM sync_clock
                         WHERE entity = 'device' AND field = ''
                           AND row_key = (SELECT site_id FROM sync_state)",
                        [],
                        |row| row.get(0),
                    )
                    .optional()?
                    .unwrap_or(false))
            })
            .await
    }

    /**
     * Whether a file under this device's name holds nothing this device hasn't seen: it wrote
     * it (and stopped before noting so). One that holds changes it never saw was written by a
     * copy of its database.
     */
    pub async fn wrote(&self, set: ChangeSet) -> Result<bool, StoreError> {
        let set = Arc::new(set);
        self.database
            .read(RetryPolicy::Background, move |tx| {
                let mut statement = tx.prepare(
                    "SELECT version FROM sync_clock
                     WHERE entity = ?1 AND row_key = ?2 AND field = ?3",
                )?;
                for change in &set.changes {
                    let version: Option<i64> = statement
                        .query_row(params![change.entity, change.key, change.field], |row| {
                            row.get(0)
                        })
                        .optional()?;
                    if version.is_none_or(|version| version < change.version) {
                        return Ok(false);
                    }
                }
                Ok(true)
            })
            .await
    }

    /**
     * The profiles to choose from after connecting, while the one this device had differs
     * from the merged one. `others` says whether other devices sync here yet: without them
     * there is nothing to choose yet. With them, the same profile settles it for good.
     */
    pub async fn profile_choice(&self, others: bool) -> Result<Option<ProfileChoice>, StoreError> {
        self.database
            .write(RetryPolicy::Background, move |tx| {
                let Some(this_device) = profile_in(tx, "sync_profile_before")? else {
                    return Ok(None);
                };
                match profile_in(tx, "user_profile")? {
                    Some(synced) if others && synced != this_device => Ok(Some(ProfileChoice {
                        this_device,
                        synced,
                    })),
                    Some(_) if others => {
                        tx.execute("DELETE FROM sync_profile_before", [])?;
                        Ok(None)
                    }
                    _ => Ok(None),
                }
            })
            .await
    }

    /**
     * While no other device's files have shown up in the storage, this device's profile as it
     * is now is the one to offer once they do: the rider may have edited it since connecting,
     * and a folder's sync client may bring the others' files late. Nothing once the choice is
     * settled.
     */
    pub async fn refresh_profile_before(&self) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Background, |tx| {
                tx.execute(
                    "UPDATE sync_profile_before
                     SET (name, weight_g, ftp_w, date_format, weight_unit) =
                       (SELECT name, weight_g, ftp_w, date_format, weight_unit
                        FROM user_profile WHERE id = 1)
                     WHERE id = 1 AND EXISTS (SELECT 1 FROM user_profile WHERE id = 1)",
                    [],
                )?;
                Ok(())
            })
            .await
    }

    /**
     * The rider chose: this device's profile goes back in place, as an edit made now, so it
     * wins on every device; or the synced one stays.
     */
    pub async fn keep_profile(&self, this_device: bool) -> Result<(), StoreError> {
        let now = unix_ms_now();
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                if this_device {
                    tx.execute(
                        "INSERT INTO user_profile
                           (id, name, weight_g, ftp_w, date_format, weight_unit, updated_at)
                         SELECT id, name, weight_g, ftp_w, date_format, weight_unit, ?1
                         FROM sync_profile_before WHERE id = 1
                         ON CONFLICT (id) DO UPDATE SET name = excluded.name,
                           weight_g = excluded.weight_g, ftp_w = excluded.ftp_w,
                           date_format = excluded.date_format,
                           weight_unit = excluded.weight_unit,
                           updated_at = excluded.updated_at",
                        [now],
                    )?;
                }
                tx.execute("DELETE FROM sync_profile_before", [])?;
                Ok(())
            })
            .await
    }

    /** The local changes after version `after`, oldest first */
    pub async fn changes_since(&self, after: i64) -> Result<LocalChanges, StoreError> {
        self.database
            .read(RetryPolicy::Background, move |tx| {
                let up_to = local_version(tx)?;
                let changes = changes(
                    tx,
                    "WHERE db_version > ?1 ORDER BY db_version, entity, row_key, field",
                    [after],
                )?;
                Ok(LocalChanges { changes, up_to })
            })
            .await
    }

    /** Every synced field this device has, its own changes up to `up_to` among them */
    pub async fn snapshot(&self) -> Result<LocalChanges, StoreError> {
        self.database
            .read(RetryPolicy::Background, |tx| {
                let up_to = local_version(tx)?;
                let changes = changes(tx, "ORDER BY entity, row_key, field", [])?;
                Ok(LocalChanges { changes, up_to })
            })
            .await
    }

    /** File `seq` with the local changes up to `up_to` is in the cloud */
    pub async fn uploaded(&self, seq: u64, up_to: i64) -> Result<(), StoreError> {
        let next = to_sql(seq.saturating_add(1));
        self.database
            .write(RetryPolicy::Background, move |tx| {
                tx.execute(
                    "UPDATE sync_account SET exported_version = max(exported_version, ?1),
                       next_seq = max(next_seq, ?2)",
                    params![up_to, next],
                )?;
                Ok(())
            })
            .await
    }

    /** The cloud has files of this device up to `seq` already: the next one comes after */
    pub async fn files_up_to(&self, seq: u64) -> Result<(), StoreError> {
        let next = to_sql(seq.saturating_add(1));
        self.database
            .write(RetryPolicy::Background, move |tx| {
                tx.execute(
                    "UPDATE sync_account SET next_seq = max(next_seq, ?1)",
                    [next],
                )?;
                Ok(())
            })
            .await
    }

    /** A snapshot went up as file `seq` */
    pub async fn snapshot_written(&self, seq: u64, at: i64) -> Result<(), StoreError> {
        let seq = to_sql(seq);
        self.database
            .write(RetryPolicy::Background, move |tx| {
                tx.execute(
                    "UPDATE sync_account SET snapshot_seq = ?1, snapshot_at = ?2",
                    params![seq, at],
                )?;
                Ok(())
            })
            .await
    }

    pub async fn set_last_sync(&self, at: i64) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Background, move |tx| {
                tx.execute("UPDATE sync_account SET last_sync_at = ?1", [at])?;
                Ok(())
            })
            .await
    }

    /** The other devices whose files were merged since connecting */
    pub async fn peers(&self) -> Result<Vec<Peer>, StoreError> {
        self.database
            .read(RetryPolicy::Background, |tx| {
                let mut statement = tx.prepare(
                    "SELECT site_id, applied_seq, seen_at FROM sync_peers ORDER BY site_id",
                )?;
                let peers = statement.query_map([], |row| {
                    Ok(Peer {
                        site: row.get(0)?,
                        applied_seq: from_sql(row.get(1)?),
                        seen_at: row.get(2)?,
                    })
                })?;
                Ok(peers.collect::<Result<_, _>>()?)
            })
            .await
    }

    /**
     * Merges a peer's file: each field that wins over the one here is kept and written into
     * the tables, then the peer is marked as merged up to the file. Merging a file again
     * changes nothing. A row that can't be written (a value from a newer Fiets) is skipped and
     * counted; its fields are kept for a later version.
     */
    pub async fn merge(&self, set: ChangeSet) -> Result<MergeReport, StoreError> {
        let set = Arc::new(set);
        let now = unix_ms_now();
        self.database
            .write(RetryPolicy::Background, move |tx| {
                let report = merge::merge(tx, &set.changes)?;
                tx.execute(
                    "INSERT INTO sync_peers (site_id, applied_seq, seen_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT (site_id) DO UPDATE SET
                       applied_seq = max(applied_seq, excluded.applied_seq),
                       seen_at = CASE WHEN excluded.applied_seq > applied_seq
                                      THEN excluded.seen_at ELSE seen_at END",
                    params![set.site, to_sql(set.seq), now],
                )?;
                Ok(report)
            })
            .await
    }
}

fn local_version(tx: &Transaction<'_>) -> Result<i64, StoreError> {
    Ok(tx.query_row("SELECT db_version FROM sync_state", [], |row| row.get(0))?)
}

fn account(tx: &Transaction<'_>) -> Result<Option<SyncAccount>, StoreError> {
    let row = tx
        .query_row(
            "SELECT provider, account_name, folder, connected_at, last_sync_at,
               exported_version, next_seq, snapshot_seq, snapshot_at
             FROM sync_account",
            [],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    SyncAccount {
                        provider: SyncProvider::Folder,
                        account_name: row.get(1)?,
                        folder: row.get(2)?,
                        connected_at: row.get(3)?,
                        last_sync_at: row.get(4)?,
                        exported_version: row.get(5)?,
                        next_seq: from_sql(row.get(6)?),
                        snapshot: match (row.get::<_, Option<i64>>(7)?, row.get(8)?) {
                            (Some(seq), Some(at)) => Some((from_sql(seq), at)),
                            _ => None,
                        },
                    },
                ))
            },
        )
        .optional()?;
    let Some((provider, mut account)) = row else {
        return Ok(None);
    };
    // The schema allows no other; a newer one might, and this version can't use it.
    let Some(provider) = provider_from_name(&provider) else {
        return Ok(None);
    };
    account.provider = provider;
    Ok(Some(account))
}

fn changes<P: rusqlite::Params>(
    tx: &Transaction<'_>,
    filter: &str,
    params: P,
) -> Result<Vec<Change>, StoreError> {
    let mut statement = tx.prepare(&format!(
        "SELECT entity, row_key, field, value, version, site_id FROM sync_clock {filter}"
    ))?;
    let rows = statement.query_map(params, |row| {
        Ok(Change {
            entity: row.get(0)?,
            key: row.get(1)?,
            field: row.get(2)?,
            value: row.get(3)?,
            version: row.get(4)?,
            site: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn provider_name(provider: SyncProvider) -> &'static str {
    match provider {
        SyncProvider::GoogleDrive => "google_drive",
        SyncProvider::Folder => "folder",
    }
}

fn provider_from_name(name: &str) -> Option<SyncProvider> {
    match name {
        "google_drive" => Some(SyncProvider::GoogleDrive),
        "folder" => Some(SyncProvider::Folder),
        _ => None,
    }
}

fn to_sql(seq: u64) -> i64 {
    i64::try_from(seq).unwrap_or(i64::MAX)
}

fn from_sql(seq: i64) -> u64 {
    u64::try_from(seq).unwrap_or(0)
}

#[cfg(test)]
mod tests;
