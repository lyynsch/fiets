//! Test doubles for the workout code. Compiled for tests only.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::Instant;

use crate::ride::target::{Target, TargetSink};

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
        self.targets.lock().unwrap().clone()
    }

    pub fn last(&self) -> Option<Target> {
        self.targets
            .lock()
            .unwrap()
            .last()
            .map(|(_, target)| *target)
    }
}

impl TargetSink for RecordingSink {
    fn set(&self, target: Target) {
        let mut targets = self.targets.lock().unwrap();
        if targets.last().map(|(_, last)| *last) != Some(target) {
            targets.push((self.start.elapsed(), target));
        }
    }
}
