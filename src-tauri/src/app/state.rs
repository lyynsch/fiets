use std::future::Future;

use tokio::sync::{watch, RwLock, RwLockReadGuard};

/**
 * App state for a service that can be missing or replaced at runtime (no Bluetooth adapter,
 * no trainer connected yet, a different trainer). Every slot is managed in `setup`, so reading
 * it never panics, and `handle.manage` (which can't replace state) is never called later.
 */
pub struct Slot<T> {
    value: RwLock<Option<T>>,
    // Bumped whenever the value is set or cleared.
    changes: watch::Sender<u64>,
}

impl<T: Clone> Slot<T> {
    pub async fn get(&self) -> Option<T> {
        self.value.read().await.clone()
    }

    /**
     * Changes whenever the value is set or cleared, after the slot holds the new value. Read
     * it with `get`.
     */
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /**
     * Holds the value for reading. It can't be replaced while the guard lives, so what the
     * reader starts with it happens before a `replace_after`'s `before`, not after it.
     */
    pub async fn read(&self) -> RwLockReadGuard<'_, Option<T>> {
        self.value.read().await
    }

    /**
     * Sets or clears the value and returns the previous one. The app replaces its trainer with
     * `replace_after`, tests set up slots with this.
     */
    #[cfg(test)]
    pub async fn replace(&self, value: Option<T>) -> Option<T> {
        self.replace_after(value, async {}).await
    }

    /**
     * Sets or clears the value and returns the previous one, so the caller can shut it down.
     * Runs `before` first, while holding the slot: readers wait, and the next one sees the new
     * value. So nothing can start on the old value after `before` ran.
     */
    pub async fn replace_after(
        &self,
        value: Option<T>,
        before: impl Future<Output = ()>,
    ) -> Option<T> {
        let mut slot = self.value.write().await;
        before.await;
        let previous = std::mem::replace(&mut *slot, value);
        drop(slot);
        self.announce_change();
        previous
    }

    /**
     * Returns the value, creating it with `init` if the slot is empty. A failed `init` leaves
     * the slot empty, so the next call tries again. Concurrent callers wait for one `init`.
     */
    pub async fn get_or_try_init<E, F, Fut>(&self, init: F) -> Result<T, E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        if let Some(value) = self.get().await {
            return Ok(value);
        }

        let mut slot = self.value.write().await;
        if let Some(value) = slot.as_ref() {
            return Ok(value.clone());
        }

        let value = init().await?;
        *slot = Some(value.clone());
        drop(slot);
        self.announce_change();
        Ok(value)
    }

    fn announce_change(&self) {
        self.changes
            .send_modify(|count| *count = count.wrapping_add(1));
    }
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Slot {
            value: RwLock::new(None),
            changes: watch::channel(0).0,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::{oneshot, Notify};
    use tokio::time::sleep;

    use super::*;

    #[tokio::test]
    async fn failed_init_is_retried() {
        let slot = Slot::<u8>::default();

        let first: Result<u8, &str> = slot.get_or_try_init(|| async { Err("no adapter") }).await;
        let second: Result<u8, &str> = slot.get_or_try_init(|| async { Ok(7) }).await;

        assert_eq!(first, Err("no adapter"));
        assert_eq!(second, Ok(7));
        assert_eq!(slot.get().await, Some(7));
    }

    #[tokio::test]
    async fn setting_and_clearing_are_announced() {
        let slot = Slot::<u8>::default();
        let mut changes = slot.changes();

        slot.get_or_try_init(|| async { Ok::<_, ()>(1) })
            .await
            .unwrap();
        assert!(changes.has_changed().unwrap());
        changes.mark_unchanged();

        slot.get_or_try_init(|| async { Ok::<_, ()>(2) })
            .await
            .unwrap();
        assert!(!changes.has_changed().unwrap(), "nothing was set");

        slot.replace(None).await;
        assert!(changes.has_changed().unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn a_reader_waits_for_a_replace_in_progress_and_sees_the_new_value() {
        let slot = Arc::new(Slot::<u8>::default());
        slot.replace(Some(1)).await;
        let (before_runs, before_ran) = oneshot::channel();
        let release = Arc::new(Notify::new());
        let replacing = tokio::spawn({
            let (slot, release) = (slot.clone(), release.clone());
            async move {
                let before = async {
                    let _ = before_runs.send(());
                    release.notified().await;
                };
                slot.replace_after(Some(2), before).await
            }
        });
        before_ran.await.unwrap();

        let reading = tokio::spawn({
            let slot = slot.clone();
            async move { *slot.read().await }
        });
        sleep(Duration::from_millis(10)).await;
        assert!(!reading.is_finished());
        release.notify_one();

        assert_eq!(replacing.await.unwrap(), Some(1));
        assert_eq!(reading.await.unwrap(), Some(2));
    }

    #[tokio::test]
    async fn replace_returns_the_previous_value() {
        let slot = Slot::<u8>::default();
        slot.replace(Some(1)).await;

        assert_eq!(slot.replace(Some(2)).await, Some(1));
        assert_eq!(slot.replace(None).await, Some(2));
        assert_eq!(slot.get().await, None);
    }
}
