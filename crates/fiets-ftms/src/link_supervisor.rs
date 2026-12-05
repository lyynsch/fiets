use std::pin::Pin;
use std::time::Duration;

use async_trait::async_trait;
use futures::{FutureExt, Stream, StreamExt};
use tokio::time::{self, timeout, MissedTickBehavior};
use tokio_util::sync::CancellationToken;

// `FitnessMachineService::connect` bounds itself with `CONNECT_TIMEOUT` too. Here it's a second
// bound, for any `Link`.
use crate::connectivity::{ConnectionError, CONNECT_TIMEOUT};

const LOGGER_TARGET: &str = "LinkSupervisor";

/**
 * How often the supervisor checks the link. btleplug's notification stream doesn't end on every
 * platform when the link drops, so polling is the one signal that works everywhere. The OS's
 * disconnect events (`LinkDrops`) come sooner where they arrive.
 */
const LINK_CHECK_INTERVAL: Duration = Duration::from_secs(2);
// Delay after the first failed reconnect attempt, doubled after each further failure.
const RECONNECT_DELAY_MIN: Duration = Duration::from_secs(1);
const RECONNECT_DELAY_MAX: Duration = Duration::from_secs(30);

/**
 * The connection the supervisor keeps up: `FitnessMachineService` or `HeartRateService` in the
 * app, a fake in tests.
 */
#[async_trait]
pub trait Link: Send + Sync {
    async fn is_connected(&self) -> bool;
    async fn connect(&self) -> Result<(), ConnectionError>;
    /** A check found the link up. It may have come back without `connect`. */
    async fn on_connected(&self);
    /** A check found the link down, before reconnecting. */
    async fn on_disconnected(&self);
    /**
     * The OS reported the link lost (`LinkDrops`). What was set up on it (the session, the
     * subscriptions, control) is gone, even if the link is up again by now.
     */
    async fn on_link_lost(&self);
}

/**
 * The OS's reports that the link was lost: the adapter's disconnect events for the peripheral
 * (`DeviceContext::link_drops` in the app). They come sooner than a check, and they catch a
 * link that dropped and came back between two checks, which a check takes for the old one.
 */
pub type LinkDrops = Pin<Box<dyn Stream<Item = ()> + Send>>;

/**
 * No reports: the checks alone find a lost link.
 */
pub fn no_link_drops() -> LinkDrops {
    Box::pin(futures::stream::pending())
}

/**
 * Checks the link every `LINK_CHECK_INTERVAL`, and right away when `drops` reports it lost,
 * and reconnects with backoff when it is down, until `token` is cancelled. Tells the link
 * about every check, so it can adopt a link that came back without `connect`, and about every
 * reported drop, so it forgets the old link first. Cancel the token before disconnecting on
 * purpose, or the supervisor connects again.
 */
pub async fn supervise_link(link: impl Link, mut drops: LinkDrops, token: CancellationToken) {
    let mut check = time::interval(LINK_CHECK_INTERVAL);
    check.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut drops_open = true;

    'supervise: loop {
        tokio::select! {
            _ = token.cancelled() => break,
            _ = check.tick() => {}
            dropped = drops.next(), if drops_open => {
                if dropped.is_none() {
                    drops_open = false;
                    continue;
                }
                log::info!(target: &LOGGER_TARGET, "The link was reported lost");
                tokio::select! {
                    _ = token.cancelled() => break,
                    _ = link.on_link_lost() => {}
                }
            }
        }
        if link.is_connected().await {
            tokio::select! {
                _ = token.cancelled() => break,
                _ = link.on_connected() => {}
            }
            continue;
        }

        log::info!(target: &LOGGER_TARGET, "The link is down, reconnecting");
        tokio::select! {
            _ = token.cancelled() => break,
            _ = link.on_disconnected() => {}
        }
        let mut retry_delay = RECONNECT_DELAY_MIN;
        loop {
            let result = tokio::select! {
                _ = token.cancelled() => break 'supervise,
                result = timeout(CONNECT_TIMEOUT, link.connect()) => result,
            };
            match result {
                Ok(Ok(())) => break,
                Ok(Err(e)) => {
                    log::warn!(target: &LOGGER_TARGET, "Reconnecting failed, retrying in {retry_delay:?}: {e}");
                }
                Err(_) => {
                    log::warn!(target: &LOGGER_TARGET, "Reconnecting timed out, retrying in {retry_delay:?}");
                }
            }

            tokio::select! {
                _ = token.cancelled() => break 'supervise,
                _ = time::sleep(retry_delay) => {}
            }
            retry_delay = next_reconnect_delay(retry_delay);
        }
        log::info!(target: &LOGGER_TARGET, "Reconnected");
        // Reported while reconnecting: about the old link, which is gone already.
        drops_open &= drain(&mut drops);
        check.reset();
    }
    log::debug!(target: &LOGGER_TARGET, "Stopped supervising the link");
}

/**
 * Takes the drops reported so far without waiting. False once the stream ended.
 */
fn drain(drops: &mut LinkDrops) -> bool {
    loop {
        match drops.next().now_or_never() {
            Some(Some(())) => {}
            Some(None) => return false,
            None => return true,
        }
    }
}

fn next_reconnect_delay(delay: Duration) -> Duration {
    delay.saturating_mul(2).min(RECONNECT_DELAY_MAX)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    use futures::channel::mpsc;
    use tokio::sync::Mutex;
    use tokio::time::Instant;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn reconnects_after_the_link_drops() {
        let link = FakeLink::connected();
        let token = CancellationToken::new();
        let task = tokio::spawn(supervise_link(link.clone(), no_link_drops(), token.clone()));

        time::sleep(Duration::from_secs(5)).await;
        assert_eq!(link.attempts().await, 0);

        link.drop_link();
        time::sleep(LINK_CHECK_INTERVAL).await;

        assert_eq!(link.attempts().await, 1);
        assert!(link.is_connected().await);
        token.cancel();
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn tells_the_link_about_every_check() {
        let link = FakeLink::connected();
        let token = CancellationToken::new();
        let task = tokio::spawn(supervise_link(link.clone(), no_link_drops(), token.clone()));

        // The first tick is immediate, then one every interval.
        time::sleep(LINK_CHECK_INTERVAL * 2 + Duration::from_millis(1)).await;
        assert_eq!(link.ups.load(Ordering::SeqCst), 3);
        assert_eq!(link.downs.load(Ordering::SeqCst), 0);

        link.drop_link();
        time::sleep(LINK_CHECK_INTERVAL).await;

        assert_eq!(link.downs.load(Ordering::SeqCst), 1);
        assert_eq!(link.attempts().await, 1);
        token.cancel();
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn backs_off_between_failed_attempts() {
        let link = FakeLink::connected();
        link.drop_link();
        link.fail_next(5);
        let token = CancellationToken::new();
        let task = tokio::spawn(supervise_link(link.clone(), no_link_drops(), token.clone()));

        time::sleep(Duration::from_secs(120)).await;
        token.cancel();
        task.await.unwrap();

        let times = link.attempt_times().await;
        assert_eq!(times.len(), 6);
        let gaps: Vec<Duration> = times.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(
            gaps.windows(2).all(|g| g[1] > g[0]),
            "gaps should grow: {gaps:?}"
        );
        assert!(link.is_connected().await);
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_on_a_hanging_connect_and_retries() {
        let link = FakeLink::connected();
        link.drop_link();
        link.hang.store(true, Ordering::SeqCst);
        let token = CancellationToken::new();
        let task = tokio::spawn(supervise_link(link.clone(), no_link_drops(), token.clone()));

        time::sleep(CONNECT_TIMEOUT * 3).await;
        token.cancel();
        task.await.unwrap();

        assert!(link.attempts().await >= 2);
    }

    #[tokio::test(start_paused = true)]
    async fn does_not_reconnect_after_cancel() {
        let link = FakeLink::connected();
        let token = CancellationToken::new();
        let task = tokio::spawn(supervise_link(link.clone(), no_link_drops(), token.clone()));

        token.cancel();
        task.await.unwrap();
        link.drop_link();
        time::sleep(Duration::from_secs(60)).await;

        assert_eq!(link.attempts().await, 0);
        assert!(!link.is_connected().await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_reported_drop_resets_a_link_that_is_back_already() {
        let link = FakeLink::connected();
        let (drops, reports) = mpsc::unbounded();
        let token = CancellationToken::new();
        let task = tokio::spawn(supervise_link(
            link.clone(),
            Box::pin(reports),
            token.clone(),
        ));
        time::sleep(Duration::from_millis(10)).await;
        let ups = link.ups.load(Ordering::SeqCst);

        // Dropped and back between two checks: only the report tells.
        drops.unbounded_send(()).unwrap();
        time::sleep(Duration::from_millis(10)).await;

        assert_eq!(link.losts.load(Ordering::SeqCst), 1);
        assert_eq!(
            link.ups.load(Ordering::SeqCst),
            ups + 1,
            "the new link is adopted right away"
        );
        assert_eq!(link.attempts().await, 0);
        token.cancel();
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_reported_drop_reconnects_without_waiting_for_the_check() {
        let link = FakeLink::connected();
        let (drops, reports) = mpsc::unbounded();
        let token = CancellationToken::new();
        let task = tokio::spawn(supervise_link(
            link.clone(),
            Box::pin(reports),
            token.clone(),
        ));
        time::sleep(Duration::from_millis(10)).await;

        link.drop_link();
        drops.unbounded_send(()).unwrap();
        time::sleep(Duration::from_millis(10)).await;

        assert_eq!(link.attempts().await, 1);
        assert!(link.is_connected().await);
        token.cancel();
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn drops_reported_while_reconnecting_are_about_the_old_link() {
        let link = FakeLink::connected();
        link.drop_link();
        link.fail_next(2);
        let (drops, reports) = mpsc::unbounded();
        let token = CancellationToken::new();
        let task = tokio::spawn(supervise_link(
            link.clone(),
            Box::pin(reports),
            token.clone(),
        ));
        time::sleep(Duration::from_millis(10)).await;

        drops.unbounded_send(()).unwrap();
        drops.unbounded_send(()).unwrap();
        time::sleep(Duration::from_secs(10)).await;

        assert!(link.is_connected().await);
        assert_eq!(link.attempts().await, 3);
        assert_eq!(link.losts.load(Ordering::SeqCst), 0);
        token.cancel();
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn ended_reports_leave_the_checks() {
        let link = FakeLink::connected();
        let token = CancellationToken::new();
        let task = tokio::spawn(supervise_link(
            link.clone(),
            Box::pin(futures::stream::empty()),
            token.clone(),
        ));
        time::sleep(Duration::from_millis(10)).await;

        link.drop_link();
        time::sleep(LINK_CHECK_INTERVAL).await;

        assert_eq!(link.attempts().await, 1);
        token.cancel();
        task.await.unwrap();
    }

    #[test]
    fn reconnect_delay_doubles_up_to_the_maximum() {
        let mut delay = RECONNECT_DELAY_MIN;
        let mut delays = vec![];
        for _ in 0..7 {
            delay = next_reconnect_delay(delay);
            delays.push(delay.as_secs());
        }

        assert_eq!(delays, vec![2, 4, 8, 16, 30, 30, 30]);
    }

    #[derive(Debug, Default)]
    struct FakeLink {
        connected: AtomicBool,
        // Number of connect attempts that still fail.
        failures: AtomicUsize,
        hang: AtomicBool,
        attempts: Mutex<Vec<Instant>>,
        // Checks that found the link up and down.
        ups: AtomicUsize,
        downs: AtomicUsize,
        // Reported drops it was told about.
        losts: AtomicUsize,
    }

    impl FakeLink {
        fn connected() -> Arc<FakeLink> {
            let link = FakeLink::default();
            link.connected.store(true, Ordering::SeqCst);
            Arc::new(link)
        }

        fn drop_link(&self) {
            self.connected.store(false, Ordering::SeqCst);
        }

        fn fail_next(&self, count: usize) {
            self.failures.store(count, Ordering::SeqCst);
        }

        async fn attempts(&self) -> usize {
            self.attempts.lock().await.len()
        }

        async fn attempt_times(&self) -> Vec<Instant> {
            self.attempts.lock().await.clone()
        }
    }

    #[async_trait]
    impl Link for Arc<FakeLink> {
        async fn is_connected(&self) -> bool {
            self.connected.load(Ordering::SeqCst)
        }

        async fn connect(&self) -> Result<(), ConnectionError> {
            self.attempts.lock().await.push(Instant::now());
            if self.hang.load(Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
            let failures = self.failures.load(Ordering::SeqCst);
            if failures > 0 {
                self.failures.store(failures - 1, Ordering::SeqCst);
                return Err(ConnectionError::Unknown(String::from(
                    "simulated connect failure",
                )));
            }
            self.connected.store(true, Ordering::SeqCst);
            Ok(())
        }

        async fn on_connected(&self) {
            self.ups.fetch_add(1, Ordering::SeqCst);
        }

        async fn on_disconnected(&self) {
            self.downs.fetch_add(1, Ordering::SeqCst);
        }

        async fn on_link_lost(&self) {
            self.losts.fetch_add(1, Ordering::SeqCst);
        }
    }
}
