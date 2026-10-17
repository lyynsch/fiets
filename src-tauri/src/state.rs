use std::future::Future;

use tokio::sync::RwLock;

/**
 * App state for a service that can be missing or replaced at runtime (no Bluetooth adapter,
 * no trainer connected yet, a different trainer). Every slot is managed in `setup`, so reading
 * it never panics, and `handle.manage` (which can't replace state) is never called later.
 */
pub struct Slot<T>(RwLock<Option<T>>);

impl<T: Clone> Slot<T> {
    pub async fn get(&self) -> Option<T> {
        self.0.read().await.clone()
    }

    pub async fn set(&self, value: T) {
        *self.0.write().await = Some(value);
    }

    pub async fn clear(&self) {
        *self.0.write().await = None;
    }

    /**
     * Sets or clears the value and returns the previous one, so the caller can shut it down.
     */
    pub async fn replace(&self, value: Option<T>) -> Option<T> {
        std::mem::replace(&mut *self.0.write().await, value)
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

        let mut slot = self.0.write().await;
        if let Some(value) = slot.as_ref() {
            return Ok(value.clone());
        }

        let value = init().await?;
        *slot = Some(value.clone());
        Ok(value)
    }
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Slot(RwLock::new(None))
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
    async fn set_replaces_the_value() {
        let slot = Slot::<u8>::default();
        slot.set(1).await;

        slot.set(2).await;

        assert_eq!(slot.get().await, Some(2));
    }

    #[tokio::test]
    async fn replace_returns_the_previous_value() {
        let slot = Slot::<u8>::default();
        slot.set(1).await;

        assert_eq!(slot.replace(Some(2)).await, Some(1));
        assert_eq!(slot.replace(None).await, Some(2));
        assert_eq!(slot.get().await, None);
    }
}
