use std::sync::Arc;

use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::error::CloudError;
use crate::oauth::{refresh, OAuthClient, Tokens};

/** Called with a new refresh token, when a provider gives one while renewing */
pub type RefreshTokenSink = Arc<dyn Fn(String) + Send + Sync>;

/**
 * The access token a provider's calls use, renewed with the refresh token when it runs out or
 * the provider stops taking it.
 */
pub struct TokenSource {
    client: OAuthClient,
    state: Mutex<State>,
    on_new_refresh_token: RefreshTokenSink,
}

struct State {
    refresh: String,
    access: Option<(String, Option<Instant>)>,
}

impl TokenSource {
    /**
     * `tokens` from signing in, if there are: else the first call renews. `on_new_refresh_token`
     * keeps one the provider replaces (Microsoft does).
     */
    pub fn new(
        client: OAuthClient,
        refresh_token: String,
        tokens: Option<Tokens>,
        on_new_refresh_token: RefreshTokenSink,
    ) -> TokenSource {
        TokenSource {
            client,
            state: Mutex::new(State {
                refresh: refresh_token,
                access: tokens.map(|t| (t.access, t.expires_at)),
            }),
            on_new_refresh_token,
        }
    }

    pub fn provider(&self) -> &'static str {
        self.client.provider
    }

    /** A token that works now, as far as Fiets can tell */
    pub async fn access(&self) -> Result<String, CloudError> {
        let mut state = self.state.lock().await;
        if let Some((token, expires_at)) = &state.access {
            if expires_at.is_none_or(|at| Instant::now() < at) {
                return Ok(token.clone());
            }
        }
        let tokens = refresh(&self.client, &state.refresh).await?;
        if let Some(new_refresh) = tokens.refresh.filter(|new| *new != state.refresh) {
            state.refresh = new_refresh.clone();
            (self.on_new_refresh_token)(new_refresh);
        }
        state.access = Some((tokens.access.clone(), tokens.expires_at));
        Ok(tokens.access)
    }

    /** The provider refused the token: the next call renews it */
    pub async fn invalidate(&self) {
        self.state.lock().await.access = None;
    }
}

/**
 * Runs `call` with a token, and once more with a renewed one if the provider refused the
 * first: it may have run out early.
 */
pub(crate) async fn with_token<T, F, Fut>(tokens: &TokenSource, call: F) -> Result<T, CloudError>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = Result<T, CloudError>>,
{
    let token = tokens.access().await?;
    match call(token).await {
        Err(CloudError::Unauthorized(_)) => {
            tokens.invalidate().await;
            call(tokens.access().await?).await
        }
        result => result,
    }
}
