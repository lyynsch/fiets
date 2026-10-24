//! Test doubles for the workout code. Compiled for tests and the `testing` feature only.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

use crate::target::{Target, TargetSink};

/**
 * Records each change of the target with its offset from the start.
 */
#[derive(Debug)]
pub struct RecordingSink {
    start: Instant,
    targets: Mutex<Vec<(Duration, Target)>>,
}

impl RecordingSink {
    pub fn new() -> Arc<RecordingSink> {
        Arc::new(RecordingSink {
            start: Instant::now(),
            targets: Mutex::new(vec![]),
        })
    }

    pub fn targets(&self) -> Vec<(Duration, Target)> {
        self.lock().clone()
    }

    pub fn last(&self) -> Option<Target> {
        self.lock().last().map(|(_, target)| *target)
    }

    // Not `unwrap`: the `testing` feature compiles this outside `cfg(test)`, where clippy denies it.
    fn lock(&self) -> MutexGuard<'_, Vec<(Duration, Target)>> {
        self.targets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl TargetSink for RecordingSink {
    fn set(&self, target: Target) {
        let mut targets = self.lock();
        if targets.last().map(|(_, last)| *last) != Some(target) {
            targets.push((self.start.elapsed(), target));
        }
    }
}
