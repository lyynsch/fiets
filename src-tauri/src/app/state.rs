use std::future::Future;

use tokio::sync::{watch, RwLock};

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
     * Sets or clears the value and returns the previous one, so the caller can shut it down.
     */
    pub async fn replace(&self, value: Option<T>) -> Option<T> {
        let previous = std::mem::replace(&mut *self.value.write().await, value);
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

    #[tokio::test]
    async fn replace_returns_the_previous_value() {
        let slot = Slot::<u8>::default();
        slot.replace(Some(1)).await;

        assert_eq!(slot.replace(Some(2)).await, Some(1));
        assert_eq!(slot.replace(None).await, Some(2));
        assert_eq!(slot.get().await, None);
    }
}
