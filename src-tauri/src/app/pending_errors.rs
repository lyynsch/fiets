use std::sync::{Mutex, PoisonError};

use super::error::AppError;

/** How many errors are held at most before the frontend takes them; later ones are logged. */
const LIMIT: usize = 32;

/**
 * The APP_ERRORs reported before the frontend listens. Tauri drops an event nobody listens to
 * yet, and the startup tasks (opening the database, setting up Bluetooth) often report before
 * the webview has registered its listener. So the APP_ERROR emitter holds every error here
 * until the frontend, already listening, takes them with `take_pending_app_errors`. After
 * that, errors pass straight through.
 */
#[derive(Debug)]
pub struct PendingAppErrors {
    // None once the frontend took them.
    held: Mutex<Option<Vec<AppError>>>,
}

impl Default for PendingAppErrors {
    fn default() -> PendingAppErrors {
        PendingAppErrors::new()
    }
}

impl PendingAppErrors {
    pub fn new() -> PendingAppErrors {
        PendingAppErrors {
            held: Mutex::new(Some(Vec::new())),
        }
    }

    /**
     * Holds `error` until the frontend takes it, or returns it to emit right away once the
     * frontend did.
     */
    pub fn hold_or_pass(&self, error: AppError) -> Option<AppError> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(held) = held.as_mut() else {
            return Some(error);
        };
        if held.len() < LIMIT {
            held.push(error);
        } else {
            log::error!("Dropping an error the frontend hasn't taken yet: {error}");
        }
        None
    }

    /**
     * The errors held so far, oldest first. Later ones pass through `hold_or_pass`, so the
     * frontend must listen before it takes these.
     */
    pub fn take(&self) -> Vec<AppError> {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_held_until_taken_and_pass_after() {
        let pending = PendingAppErrors::new();

        assert!(pending.hold_or_pass(AppError::NoTrainer).is_none());
        assert!(pending.hold_or_pass(AppError::BluetoothOff).is_none());
        let taken = pending.take();

        assert_eq!(kinds(&taken), ["noTrainer", "bluetoothOff"]);
        assert!(matches!(
            pending.hold_or_pass(AppError::NotConnected),
            Some(AppError::NotConnected)
        ));
        assert!(pending.take().is_empty(), "taken once");
    }

    #[test]
    fn holds_at_most_the_limit() {
        let pending = PendingAppErrors::new();

        for _ in 0..LIMIT + 5 {
            assert!(pending.hold_or_pass(AppError::NoTrainer).is_none());
        }

        assert_eq!(pending.take().len(), LIMIT);
    }

    fn kinds(errors: &[AppError]) -> Vec<&'static str> {
        errors.iter().map(AppError::kind).collect()
    }
}
