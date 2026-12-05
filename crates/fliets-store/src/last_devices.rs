use rusqlite::params;

use crate::database::{unix_ms_now, Database};
use crate::error::StoreError;
use crate::retry::RetryPolicy;

/** The `role` column's values, which never change */
const TRAINER: &str = "trainer";
const HEART_RATE_MONITOR: &str = "heart_rate_monitor";

/**
 * The trainer and the heart rate monitor the rider connected last, which the app connects
 * again when it starts. One row per role, saved over on each connect.
 */
#[derive(Clone)]
pub struct LastDevices {
    database: Database,
}

/**
 * What a remembered device was connected as.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceRole {
    Trainer,
    HeartRateMonitor,
}

/**
 * The device id (the platform's peripheral id) last connected in each role, None for a role
 * nothing was connected in, or that was disconnected since.
 */
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RememberedDevices {
    pub trainer: Option<String>,
    pub heart_rate_monitor: Option<String>,
}

impl LastDevices {
    pub(crate) fn new(database: Database) -> LastDevices {
        LastDevices { database }
    }

    pub async fn get(&self) -> Result<RememberedDevices, StoreError> {
        self.database
            .read(RetryPolicy::Interactive, |tx| {
                let mut statement = tx.prepare("SELECT role, device_id FROM last_devices")?;
                let rows = statement.query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?;
                let mut devices = RememberedDevices::default();
                for row in rows {
                    let (role, device_id) = row?;
                    match role.as_str() {
                        TRAINER => devices.trainer = Some(device_id),
                        HEART_RATE_MONITOR => devices.heart_rate_monitor = Some(device_id),
                        // The schema allows no other, but a newer one might.
                        _ => {}
                    }
                }
                Ok(devices)
            })
            .await
    }

    /**
     * Remembers `device_id` as the device connected last as `role`, over the one before.
     */
    pub async fn remember(&self, role: DeviceRole, device_id: &str) -> Result<(), StoreError> {
        let device_id = device_id.to_owned();
        let connected_at = unix_ms_now();
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "INSERT INTO last_devices (role, device_id, connected_at)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT (role) DO UPDATE SET
                       device_id = excluded.device_id,
                       connected_at = excluded.connected_at",
                    params![stored(role), device_id, connected_at],
                )?;
                Ok(())
            })
            .await
    }

    /**
     * Forgets the device remembered as `role`, so the next start connects none. Does nothing
     * when there is none.
     */
    pub async fn forget(&self, role: DeviceRole) -> Result<(), StoreError> {
        self.database
            .write(RetryPolicy::Interactive, move |tx| {
                tx.execute(
                    "DELETE FROM last_devices WHERE role = ?1",
                    params![stored(role)],
                )?;
                Ok(())
            })
            .await
    }
}

/** The role as the `role` column spells it */
fn stored(role: DeviceRole) -> &'static str {
    match role {
        DeviceRole::Trainer => TRAINER,
        DeviceRole::HeartRateMonitor => HEART_RATE_MONITOR,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tempfile::TempDir;

    use super::*;
    use crate::Store;

    // Real SQLite in a temp dir, in real time (see database.rs).

    #[tokio::test]
    async fn nothing_is_remembered_at_first() {
        let (_dir, devices) = last_devices();

        assert_eq!(devices.get().await.unwrap(), RememberedDevices::default());
    }

    #[tokio::test]
    async fn each_role_remembers_its_own_device() {
        let (_dir, devices) = last_devices();

        devices
            .remember(DeviceRole::Trainer, "trainer-1")
            .await
            .unwrap();
        devices
            .remember(DeviceRole::HeartRateMonitor, "hrm-1")
            .await
            .unwrap();

        assert_eq!(
            devices.get().await.unwrap(),
            RememberedDevices {
                trainer: Some("trainer-1".into()),
                heart_rate_monitor: Some("hrm-1".into()),
            }
        );
    }

    #[tokio::test]
    async fn the_device_connected_later_replaces_the_one_before() {
        let (dir, devices) = last_devices();
        devices
            .remember(DeviceRole::Trainer, "trainer-1")
            .await
            .unwrap();

        devices
            .remember(DeviceRole::Trainer, "trainer-2")
            .await
            .unwrap();
        devices
            .remember(DeviceRole::Trainer, "trainer-2")
            .await
            .unwrap();

        assert_eq!(
            devices.get().await.unwrap().trainer.as_deref(),
            Some("trainer-2")
        );
        assert_eq!(row_count(&dir), 1);
    }

    #[tokio::test]
    async fn forgetting_a_role_leaves_the_other() {
        let (_dir, devices) = last_devices();
        devices
            .remember(DeviceRole::Trainer, "trainer-1")
            .await
            .unwrap();
        devices
            .remember(DeviceRole::HeartRateMonitor, "hrm-1")
            .await
            .unwrap();

        devices.forget(DeviceRole::Trainer).await.unwrap();
        devices.forget(DeviceRole::Trainer).await.unwrap();

        assert_eq!(
            devices.get().await.unwrap(),
            RememberedDevices {
                trainer: None,
                heart_rate_monitor: Some("hrm-1".into()),
            }
        );
    }

    fn last_devices() -> (TempDir, LastDevices) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("fliets.db"), Arc::new(|_| {}));
        (dir, store.last_devices)
    }

    fn row_count(dir: &TempDir) -> i64 {
        rusqlite::Connection::open(dir.path().join("fliets.db"))
            .unwrap()
            .query_row("SELECT count(*) FROM last_devices", [], |row| row.get(0))
            .unwrap()
    }
}
