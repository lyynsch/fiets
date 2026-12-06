//! What the providers share: the HTTP client and turning a failed response into a `CloudError`.

use std::time::Duration;

use reqwest::header::RETRY_AFTER;
use reqwest::{Response, StatusCode};

use crate::error::CloudError;

const LOGGER_TARGET: &str = "CloudHttp";
const USER_AGENT: &str = concat!("Fiets/", env!("CARGO_PKG_VERSION"));
/** A whole request, a file up or down included: the files are small */
const TIMEOUT: Duration = Duration::from_secs(60);

pub(crate) fn client() -> Result<reqwest::Client, CloudError> {
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(TIMEOUT)
        .build()?)
}

/** The response, or the error its status means, with what the body says */
pub(crate) async fn check(
    provider: &'static str,
    response: Response,
) -> Result<Response, CloudError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let retry_after = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse().ok())
        .map(Duration::from_secs);
    let body = response.text().await.unwrap_or_default();
    log::debug!(target: LOGGER_TARGET, "{provider} answered {status}: {body}");
    Err(match status {
        StatusCode::UNAUTHORIZED => CloudError::Unauthorized(provider),
        StatusCode::FORBIDDEN => CloudError::Forbidden {
            provider,
            message: short(&body),
        },
        StatusCode::INSUFFICIENT_STORAGE => CloudError::Full(provider),
        StatusCode::TOO_MANY_REQUESTS => CloudError::RateLimited(provider, retry_after),
        _ => CloudError::Http {
            provider,
            status: status.as_u16(),
            message: short(&body),
        },
    })
}

/** The body, shortened for a message */
fn short(body: &str) -> String {
    body.chars().take(300).collect()
}
