use tokio::sync::watch;

/**
 * How many rides the recovery at startup brought back (`Recovery::recover`): those an earlier
 * run was recording when it ended, from the file it kept at exit or from the journal. The
 * frontend takes the number once, to tell the rider. Recovery runs while the webview loads,
 * so `take` waits for it.
 */
#[derive(Debug)]
pub struct RecoveredRides {
    // None until the recovery is done.
    count: watch::Sender<Option<usize>>,
}

impl Default for RecoveredRides {
    fn default() -> RecoveredRides {
        RecoveredRides::new()
    }
}

impl RecoveredRides {
    pub fn new() -> RecoveredRides {
        RecoveredRides {
            count: watch::channel(None).0,
        }
    }

    /**
     * The recovery is done, and brought `count` rides back (0 also when it failed).
     */
    pub fn set(&self, count: usize) {
        self.count.send_replace(Some(count));
    }

    /**
     * The number of rides recovered, once the recovery is done. Later calls get 0, so the
     * rider is told once.
     */
    pub async fn take(&self) -> usize {
        let mut count = self.count.subscribe();
        // The sender lives in `self`, so this only ends once a count is set.
        let _ = count.wait_for(Option::is_some).await;
        self.count.send_replace(Some(0)).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::time::timeout;

    use super::*;

    #[tokio::test]
    async fn take_waits_for_the_recovery_and_tells_the_count_once() {
        let recovered = Arc::new(RecoveredRides::new());
        let taking = tokio::spawn({
            let recovered = recovered.clone();
            async move { recovered.take().await }
        });
        tokio::task::yield_now().await;
        assert!(!taking.is_finished());

        recovered.set(2);

        assert_eq!(taking.await.unwrap(), 2);
        assert_eq!(recovered.take().await, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn take_does_not_return_before_the_recovery_is_done() {
        let recovered = RecoveredRides::new();

        let taken = timeout(Duration::from_secs(60), recovered.take()).await;

        assert!(taken.is_err());
    }
}
