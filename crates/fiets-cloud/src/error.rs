use std::time::Duration;

use thiserror::Error;

/**
 * What went wrong with the cloud storage.
 */
#[derive(Debug, Error)]
pub enum CloudError {
    /** The storage no longer accepts Fiets's access: the rider has to connect again */
    #[error("{0} no longer accepts Fiets's access. Connect again in the profile.")]
    Unauthorized(&'static str),
    #[error("{provider} refused: {message}")]
    Forbidden {
        provider: &'static str,
        message: String,
    },
    /** The storage is full */
    #[error("{0} is full.")]
    Full(&'static str),
    #[error("{0} asked Fiets to slow down.")]
    RateLimited(&'static str, Option<Duration>),
    #[error("{provider} answered {status}: {message}")]
    Http {
        provider: &'static str,
        status: u16,
        message: String,
    },
    #[error("Could not reach the cloud storage: {0}")]
    Network(String),
    #[error("The cloud storage sent something Fiets can't read: {0}")]
    InvalidResponse(String),
    #[error("The file {0} isn't there.")]
    NotFound(String),
    /** A folder on this computer */
    #[error("The sync folder can't be used: {0}")]
    Folder(String),
    /** Signing in: the rider said no in the browser */
    #[error("Connecting was cancelled in the browser.")]
    Denied,
    /** Signing in: the browser didn't come back in time, or the rider stopped waiting */
    #[error("Connecting didn't finish. Try again.")]
    SignInAbandoned,
    /** Signing in: the answer wasn't for the request Fiets made */
    #[error("The answer from the browser didn't match Fiets's request. Try again.")]
    StateMismatch,
    #[error("Fiets couldn't wait for the browser to come back: {0}")]
    Loopback(String),
}

impl CloudError {
    /**
     * Whether calling again later may help: the network, a rate limit, a server error or a
     * folder that may come back (a drive that isn't mounted yet).
     */
    pub fn is_transient(&self) -> bool {
        match self {
            CloudError::Network(_) | CloudError::RateLimited(..) | CloudError::Folder(_) => true,
            CloudError::Http { status, .. } => *status >= 500 || *status == 408,
            _ => false,
        }
    }
}

impl From<reqwest::Error> for CloudError {
    fn from(error: reqwest::Error) -> CloudError {
        if error.is_decode() {
            CloudError::InvalidResponse(error.to_string())
        } else {
            CloudError::Network(error.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_network_a_rate_limit_and_server_errors_are_transient() {
        assert!(CloudError::Network("reset".into()).is_transient());
        assert!(CloudError::RateLimited("Google Drive", None).is_transient());
        assert!(http(503).is_transient());
        assert!(!http(400).is_transient());
        assert!(!CloudError::Unauthorized("Google Drive").is_transient());
        assert!(!CloudError::Full("Google Drive").is_transient());
    }

    fn http(status: u16) -> CloudError {
        CloudError::Http {
            provider: "Google Drive",
            status,
            message: String::new(),
        }
    }
}
