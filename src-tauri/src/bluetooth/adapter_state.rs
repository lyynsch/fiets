use std::future::Future;
use std::pin::pin;
use std::time::Duration;

#[cfg(not(target_os = "android"))]
use btleplug::api::CentralState;
use futures::{Stream, StreamExt};
#[cfg(target_vendor = "apple")]
use objc2_core_bluetooth::{CBManager, CBManagerAuthorization};
use tokio::sync::watch;
use tokio::time::{interval_at, Instant, MissedTickBehavior};
use tokio_util::sync::CancellationToken;

use super::error::BluetoothError;

static LOGGER_TARGET: &str = "AdapterState";

/**
 * How often the state is read again between state changes. Some changes send no event (BlueZ
 * sends none when a USB adapter is unplugged), so the status would keep its last value.
 */
pub const REFRESH_INTERVAL: Duration = Duration::from_secs(15);

/**
 * Whether Bluetooth can be used. `Unavailable` and `Unauthorized` mean the adapter couldn't be
 * set up. `Unknown` is the state before that, after the adapter's event stream ended, and
 * whatever the platform doesn't report as on or off.
 */
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BluetoothStatus {
    On,
    Off,
    #[default]
    Unknown,
    /** No adapter, or the platform's Bluetooth service didn't answer */
    Unavailable,
    /** The OS denied Fiets access to Bluetooth */
    Unauthorized,
}

/**
 * The status for an adapter state. btleplug reports every CoreBluetooth state other than on
 * and off as `Unknown`, denied access among them, so on Apple platforms it asks CoreBluetooth.
 */
#[cfg(not(target_os = "android"))]
pub fn status_of(state: CentralState) -> BluetoothStatus {
    match state {
        CentralState::PoweredOn => BluetoothStatus::On,
        CentralState::PoweredOff => BluetoothStatus::Off,
        CentralState::Unknown => unknown_status(),
    }
}

/**
 * The status after setting up the adapter failed with `error`.
 */
pub fn status_after_failed_setup(error: &BluetoothError) -> BluetoothStatus {
    match error {
        BluetoothError::PermissionDenied => BluetoothStatus::Unauthorized,
        _ => BluetoothStatus::Unavailable,
    }
}

/**
 * Publishes each of the adapter's `statuses`, and the one `refresh` reads every
 * `REFRESH_INTERVAL`, until the stream ends or `token` is cancelled. Calls `powered_on` when
 * Bluetooth comes on after it was anything else. When the stream ends, nothing tells the state
 * any more, so the status becomes `Unknown`.
 */
pub async fn follow_adapter_state<F, Fut, R, RFut>(
    statuses: impl Stream<Item = BluetoothStatus>,
    status: &watch::Sender<BluetoothStatus>,
    token: &CancellationToken,
    mut refresh: R,
    mut powered_on: F,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = ()>,
    R: FnMut() -> RFut,
    RFut: Future<Output = BluetoothStatus>,
{
    let mut statuses = pin!(statuses);
    let mut refreshes = interval_at(Instant::now() + REFRESH_INTERVAL, REFRESH_INTERVAL);
    refreshes.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let new_status = tokio::select! {
            _ = token.cancelled() => return,
            status = statuses.next() => match status {
                Some(status) => status,
                None => break,
            },
            _ = refreshes.tick() => refresh().await,
        };

        let changed = status.send_if_modified(|current| {
            let changed = *current != new_status;
            *current = new_status;
            changed
        });
        if !changed {
            continue;
        }
        log::info!(target: &LOGGER_TARGET, "Bluetooth is {new_status:?}");
        if new_status == BluetoothStatus::On {
            powered_on().await;
        }
    }

    log::warn!(target: &LOGGER_TARGET, "The adapter's event stream ended, its state is unknown.");
    status.send_replace(BluetoothStatus::Unknown);
}

#[cfg(target_vendor = "apple")]
fn unknown_status() -> BluetoothStatus {
    // SAFETY: a class property without arguments. btleplug reads it the same way before it
    // sets up CoreBluetooth.
    let authorization = unsafe { CBManager::authorization_class() };
    if authorization == CBManagerAuthorization::Denied
        || authorization == CBManagerAuthorization::Restricted
    {
        BluetoothStatus::Unauthorized
    } else {
        BluetoothStatus::Unknown
    }
}

#[cfg(not(any(target_vendor = "apple", target_os = "android")))]
fn unknown_status() -> BluetoothStatus {
    BluetoothStatus::Unknown
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use futures::channel::mpsc;
    use futures::stream;
    use tokio::time::timeout;

    use super::*;

    #[test]
    fn on_and_off_map_to_their_status() {
        assert_eq!(status_of(CentralState::PoweredOn), BluetoothStatus::On);
        assert_eq!(status_of(CentralState::PoweredOff), BluetoothStatus::Off);
    }

    #[cfg(not(target_vendor = "apple"))]
    #[test]
    fn an_unknown_state_is_unknown() {
        assert_eq!(status_of(CentralState::Unknown), BluetoothStatus::Unknown);
    }

    #[test]
    fn a_denied_permission_is_unauthorized_and_other_setup_errors_unavailable() {
        assert_eq!(
            status_after_failed_setup(&BluetoothError::PermissionDenied),
            BluetoothStatus::Unauthorized
        );
        assert_eq!(
            status_after_failed_setup(&BluetoothError::NoAdapter),
            BluetoothStatus::Unavailable
        );
        assert_eq!(
            status_after_failed_setup(&BluetoothError::Timeout),
            BluetoothStatus::Unavailable
        );
    }

    #[tokio::test(start_paused = true)]
    async fn each_state_change_is_published() {
        guard(async {
            let (states, events) = mpsc::unbounded();
            let (status, mut published) = watch::channel(BluetoothStatus::Unknown);
            let token = CancellationToken::new();
            let follow = follow_adapter_state(events, &status, &token, no_refresh, || async {});
            let check = async {
                states.unbounded_send(BluetoothStatus::Off).unwrap();
                published
                    .wait_for(|s| *s == BluetoothStatus::Off)
                    .await
                    .unwrap();
                states.unbounded_send(BluetoothStatus::On).unwrap();
                published
                    .wait_for(|s| *s == BluetoothStatus::On)
                    .await
                    .unwrap();
                token.cancel();
            };

            tokio::join!(follow, check);

            assert_eq!(*status.borrow(), BluetoothStatus::On);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn coming_back_on_calls_powered_on_once() {
        guard(async {
            let states = [
                BluetoothStatus::Off,
                BluetoothStatus::On,
                BluetoothStatus::On,
            ];
            let (status, _published) = watch::channel(BluetoothStatus::On);
            let mut powered_on = 0;

            follow_adapter_state(
                stream::iter(states),
                &status,
                &CancellationToken::new(),
                no_refresh,
                || {
                    powered_on += 1;
                    async {}
                },
            )
            .await;

            assert_eq!(powered_on, 1);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn staying_on_does_not_call_powered_on() {
        guard(async {
            let (status, _published) = watch::channel(BluetoothStatus::On);
            let mut powered_on = 0;

            follow_adapter_state(
                stream::iter([BluetoothStatus::On]),
                &status,
                &CancellationToken::new(),
                no_refresh,
                || {
                    powered_on += 1;
                    async {}
                },
            )
            .await;

            assert_eq!(powered_on, 0);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_status_is_unknown_when_the_stream_ends() {
        guard(async {
            let (status, _published) = watch::channel(BluetoothStatus::On);

            follow_adapter_state(
                stream::iter([BluetoothStatus::Off]),
                &status,
                &CancellationToken::new(),
                no_refresh,
                || async {},
            )
            .await;

            assert_eq!(*status.borrow(), BluetoothStatus::Unknown);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_cancelled_follow_keeps_the_status() {
        guard(async {
            let (status, _published) = watch::channel(BluetoothStatus::Off);
            let token = CancellationToken::new();
            token.cancel();

            follow_adapter_state(stream::pending(), &status, &token, no_refresh, || async {}).await;

            assert_eq!(*status.borrow(), BluetoothStatus::Off);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_change_without_an_event_is_found_by_the_next_refresh() {
        guard(async {
            let (status, mut published) = watch::channel(BluetoothStatus::On);
            let token = CancellationToken::new();
            let started = Instant::now();
            let follow = follow_adapter_state(
                stream::pending(),
                &status,
                &token,
                || async { BluetoothStatus::Unknown },
                || async {},
            );
            let check = async {
                published
                    .wait_for(|s| *s == BluetoothStatus::Unknown)
                    .await
                    .unwrap();
                token.cancel();
            };

            tokio::join!(follow, check);

            assert_eq!(started.elapsed(), REFRESH_INTERVAL);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_refresh_that_finds_bluetooth_back_on_calls_powered_on() {
        guard(async {
            let (status, mut published) = watch::channel(BluetoothStatus::Off);
            let token = CancellationToken::new();
            let mut powered_on = 0;
            let follow = follow_adapter_state(
                stream::pending(),
                &status,
                &token,
                || async { BluetoothStatus::On },
                || {
                    powered_on += 1;
                    async {}
                },
            );
            let check = async {
                published
                    .wait_for(|s| *s == BluetoothStatus::On)
                    .await
                    .unwrap();
                // Later refreshes find it on still.
                tokio::time::sleep(REFRESH_INTERVAL * 3).await;
                token.cancel();
            };

            tokio::join!(follow, check);

            assert_eq!(powered_on, 1);
        })
        .await;
    }

    /** For tests that end before the first refresh. */
    async fn no_refresh() -> BluetoothStatus {
        unreachable!("refreshed")
    }

    /**
     * Fails a test that deadlocks instead of hanging the suite.
     */
    async fn guard(test: impl std::future::Future<Output = ()>) {
        timeout(Duration::from_secs(60), test)
            .await
            .expect("deadlock or hang");
    }
}
