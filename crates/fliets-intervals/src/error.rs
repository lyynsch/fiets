use std::time::Duration;

use thiserror::Error;

/**
 * What went wrong talking to intervals.icu.
 */
#[derive(Debug, Error)]
pub enum IntervalsError {
    /** The token was revoked or never valid: the rider has to connect again */
    #[error("intervals.icu no longer accepts Fliets's access. Connect again in the profile.")]
    Unauthorized,
    #[error("intervals.icu refused Fliets's access: {0}")]
    Forbidden(String),
    /** Too many calls; try again after the time intervals.icu asked for, if it said */
    #[error("intervals.icu asked Fliets to slow down.")]
    RateLimited { retry_after: Option<Duration> },
    #[error("intervals.icu answered {status}: {message}")]
    Http { status: u16, message: String },
    #[error("Could not reach intervals.icu: {0}")]
    Network(String),
    #[error("intervals.icu sent something Fliets can't read: {0}")]
    InvalidResponse(String),
    /** Signing in: the rider said no in the browser */
    #[error("Connecting to intervals.icu was cancelled in the browser.")]
    Denied,
    /** Signing in: the browser didn't come back in time, or the rider stopped waiting */
    #[error("Connecting to intervals.icu didn't finish. Try again.")]
    SignInAbandoned,
    /** Signing in: the answer wasn't for the request Fliets made */
    #[error("The answer from intervals.icu didn't match Fliets's request. Try again.")]
    StateMismatch,
    #[error("Fliets couldn't wait for the browser to come back: {0}")]
    Loopback(String),
}

impl IntervalsError {
    /**
     * Whether calling again later may help: the network, a rate limit or a server error.
     * Anything else needs the rider (connect again) or won't change.
     */
    pub fn is_transient(&self) -> bool {
        match self {
            IntervalsError::Network(_) | IntervalsError::RateLimited { .. } => true,
            IntervalsError::Http { status, .. } => *status >= 500 || *status == 408,
            _ => false,
        }
    }
}

impl From<reqwest::Error> for IntervalsError {
    fn from(error: reqwest::Error) -> IntervalsError {
        if error.is_decode() {
            IntervalsError::InvalidResponse(error.to_string())
        } else {
            IntervalsError::Network(error.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_network_a_rate_limit_and_server_errors_are_transient() {
        assert!(IntervalsError::Network("reset".into()).is_transient());
        assert!(IntervalsError::RateLimited { retry_after: None }.is_transient());
        assert!(http(503).is_transient());
        assert!(!http(400).is_transient());
        assert!(!http(404).is_transient());
        assert!(!IntervalsError::Unauthorized.is_transient());
    }

    fn http(status: u16) -> IntervalsError {
        IntervalsError::Http {
            status,
            message: String::new(),
        }
    }
}
