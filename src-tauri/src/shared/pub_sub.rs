use std::hash::Hash;
use std::collections::HashMap;

use async_trait::async_trait;

/**
 * Generic publisher interface.
 * T: Emitted data type
 */
#[async_trait]
pub trait Publisher<T> {
    type Subscriber: Fn(T);
    async fn subscribe(&self, subscriber: Self::Subscriber);
    async fn unsubscribe(&self, subscriber: Self::Subscriber);
    async fn notify(&self, data: T);
}