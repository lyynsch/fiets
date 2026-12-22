//! Whether the frontend shows the rider the question a `QUIT_REQUESTED` asks.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/**
 * How long the frontend has to say it shows the question. A quit asked for again after this,
 * with the question still unseen, goes through: nothing listens (an error page in place of the
 * app, a page reloading), and the window must not stay unclosable.
 */
pub const UNSEEN_LIMIT: Duration = Duration::from_secs(2);

/**
 * The quit asked for while riding that the frontend hasn't said it shows yet.
 */
#[derive(Debug, Default)]
pub struct QuitRequests {
    unseen_since: Mutex<Option<Instant>>,
}

impl QuitRequests {
    /**
     * A quit asked for at `now`: whether to ask the rider. False once an earlier question went
     * unseen for `UNSEEN_LIMIT`: then nothing can ask them.
     */
    pub fn ask(&self, now: Instant) -> bool {
        let mut unseen_since = self.unseen_since.lock().unwrap_or_else(PoisonError::into_inner);
        match *unseen_since {
            Some(since) if now.saturating_duration_since(since) >= UNSEEN_LIMIT => false,
            Some(_) => true,
            None => {
                *unseen_since = Some(now);
                true
            }
        }
    }

    /**
     * The frontend shows the question: the next quit is asked about again.
     */
    pub fn seen(&self) {
        *self.unseen_since.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_shown_is_asked_again_each_time() {
        let requests = QuitRequests::default();
        let now = Instant::now();

        assert!(requests.ask(now));
        requests.seen();
        assert!(requests.ask(now + 10 * UNSEEN_LIMIT));
        requests.seen();
        assert!(requests.ask(now + 20 * UNSEEN_LIMIT));
    }

    #[test]
    fn a_question_unseen_for_the_limit_lets_the_quit_through() {
        let requests = QuitRequests::default();
        let now = Instant::now();

        assert!(requests.ask(now));
        assert!(
            requests.ask(now + UNSEEN_LIMIT / 2),
            "the frontend may still be about to show it"
        );
        assert!(!requests.ask(now + UNSEEN_LIMIT));
    }
}
