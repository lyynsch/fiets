//! What the reconnect at startup (`session::reconnect_last_devices`) is doing, for the devices
//! page, and how the rider stops it.

use std::sync::{Mutex as StdMutex, MutexGuard, PoisonError};

use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::bluetooth::discovery::DeviceKind;

/**
 * The reconnect at startup, per kind: None when there is none, it connected, or another
 * device took its place.
 */
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReconnectStatus {
    pub trainer: Option<Reconnect>,
    pub heart_rate_monitor: Option<Reconnect>,
}

/** The remembered device of a kind, and how connecting it again goes. */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reconnect {
    pub device_id: String,
    pub state: ReconnectState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconnectState {
    /** Tried again every few seconds until it connects or the time is up */
    Searching,
    /** Not found in time, or it can't be used */
    GaveUp,
}

/**
 * The reconnect status, and its changes (RECONNECT_STATUS), with a way to stop each kind's
 * reconnect. Managed once; the reconnect reports to it, the commands stop it.
 */
#[derive(Debug)]
pub struct Reconnects {
    status: watch::Sender<ReconnectStatus>,
    searches: StdMutex<Searches>,
}

/**
 * One kind's reconnect from `Reconnects::begin`: stopped once `token` is cancelled, ended with
 * `Reconnects::end`.
 */
#[derive(Debug)]
pub struct Search {
    kind: DeviceKind,
    generation: u64,
    pub token: CancellationToken,
}

/** The running search of each kind, by generation, so a stopped one can't end a later one. */
#[derive(Debug, Default)]
struct Searches {
    next_generation: u64,
    trainer: Option<(u64, CancellationToken)>,
    heart_rate_monitor: Option<(u64, CancellationToken)>,
}

impl Default for Reconnects {
    fn default() -> Reconnects {
        Reconnects {
            status: watch::channel(ReconnectStatus::default()).0,
            searches: StdMutex::default(),
        }
    }
}

impl Search {
    pub fn kind(&self) -> DeviceKind {
        self.kind
    }
}

impl Reconnects {
    pub fn status(&self) -> ReconnectStatus {
        self.status.borrow().clone()
    }

    /** The status now, and each change. */
    pub fn subscribe(&self) -> watch::Receiver<ReconnectStatus> {
        self.status.subscribe()
    }

    /**
     * The reconnect of `device_id` as the `kind` starts searching, stopping an earlier one of
     * that kind.
     */
    pub fn begin(&self, kind: DeviceKind, device_id: &str) -> Search {
        let token = CancellationToken::new();
        let mut searches = self.searches();
        let generation = searches.next_generation;
        searches.next_generation = generation.wrapping_add(1);
        if let Some((_, earlier)) =
            search_of(&mut searches, kind).replace((generation, token.clone()))
        {
            earlier.cancel();
        }
        self.set(
            kind,
            Some(Reconnect {
                device_id: device_id.to_owned(),
                state: ReconnectState::Searching,
            }),
        );
        Search {
            kind,
            generation,
            token,
        }
    }

    /**
     * `search` ended: it connected or found the slot taken (`gave_up` false), or it gave up.
     * Does nothing once it was stopped.
     */
    pub fn end(&self, search: &Search, gave_up: bool) {
        let mut searches = self.searches();
        let running = search_of(&mut searches, search.kind);
        if running
            .as_ref()
            .is_none_or(|(generation, _)| *generation != search.generation)
        {
            return;
        }
        *running = None;
        let reconnect = self.status.borrow().clone();
        let reconnect = match reconnect_of_ref(&reconnect, search.kind) {
            Some(reconnect) if gave_up => Some(Reconnect {
                state: ReconnectState::GaveUp,
                ..reconnect.clone()
            }),
            _ => None,
        };
        self.set(search.kind, reconnect);
    }

    /**
     * Stops the reconnect of `kind`, if one runs, and forgets how it went: the rider chose
     * another device, disconnected, or asked to stop. A connect already under way finishes.
     */
    pub fn stop(&self, kind: DeviceKind) {
        if let Some((_, token)) = search_of(&mut self.searches(), kind).take() {
            token.cancel();
        }
        self.set(kind, None);
    }

    fn set(&self, kind: DeviceKind, reconnect: Option<Reconnect>) {
        self.status.send_if_modified(|status| {
            let current = reconnect_of(status, kind);
            let changed = *current != reconnect;
            *current = reconnect;
            changed
        });
    }

    fn searches(&self) -> MutexGuard<'_, Searches> {
        self.searches.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn search_of(searches: &mut Searches, kind: DeviceKind) -> &mut Option<(u64, CancellationToken)> {
    match kind {
        DeviceKind::Trainer => &mut searches.trainer,
        DeviceKind::HeartRateMonitor => &mut searches.heart_rate_monitor,
    }
}

fn reconnect_of(status: &mut ReconnectStatus, kind: DeviceKind) -> &mut Option<Reconnect> {
    match kind {
        DeviceKind::Trainer => &mut status.trainer,
        DeviceKind::HeartRateMonitor => &mut status.heart_rate_monitor,
    }
}

fn reconnect_of_ref(status: &ReconnectStatus, kind: DeviceKind) -> Option<&Reconnect> {
    match kind {
        DeviceKind::Trainer => status.trainer.as_ref(),
        DeviceKind::HeartRateMonitor => status.heart_rate_monitor.as_ref(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_is_searching_until_it_connects() {
        let reconnects = Reconnects::default();

        let search = reconnects.begin(DeviceKind::Trainer, "kickr");
        assert_eq!(reconnects.status().trainer, Some(searching("kickr")));
        assert_eq!(reconnects.status().heart_rate_monitor, None);

        reconnects.end(&search, false);
        assert_eq!(reconnects.status(), ReconnectStatus::default());
    }

    #[test]
    fn a_search_that_gives_up_says_so() {
        let reconnects = Reconnects::default();

        let search = reconnects.begin(DeviceKind::HeartRateMonitor, "h10");
        reconnects.end(&search, true);

        let gave_up = Reconnect {
            device_id: String::from("h10"),
            state: ReconnectState::GaveUp,
        };
        assert_eq!(reconnects.status().heart_rate_monitor, Some(gave_up));
    }

    #[test]
    fn stop_cancels_the_search_and_its_end_changes_nothing() {
        let reconnects = Reconnects::default();
        let search = reconnects.begin(DeviceKind::Trainer, "kickr");
        let mut changes = reconnects.subscribe();
        changes.mark_unchanged();

        reconnects.stop(DeviceKind::Trainer);
        assert!(search.token.is_cancelled());
        assert_eq!(reconnects.status(), ReconnectStatus::default());

        changes.mark_unchanged();
        reconnects.end(&search, true);
        assert_eq!(reconnects.status(), ReconnectStatus::default());
        assert!(!changes.has_changed().unwrap());
    }

    #[test]
    fn a_stopped_search_doesn_t_end_a_later_one() {
        let reconnects = Reconnects::default();
        let earlier = reconnects.begin(DeviceKind::Trainer, "kickr");
        let later = reconnects.begin(DeviceKind::Trainer, "neo");
        assert!(earlier.token.is_cancelled());

        reconnects.end(&earlier, false);

        assert_eq!(reconnects.status().trainer, Some(searching("neo")));
        assert!(!later.token.is_cancelled());
    }

    fn searching(device_id: &str) -> Reconnect {
        Reconnect {
            device_id: device_id.to_owned(),
            state: ReconnectState::Searching,
        }
    }
}
