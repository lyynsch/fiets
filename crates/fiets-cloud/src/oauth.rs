//! Signing in to a cloud storage with OAuth 2: the authorization code flow with PKCE, for an
//! app that can't keep a secret. The rider signs in in their browser, which comes back to a
//! listener on this device with a code that Fiets trades for tokens: a short-lived access
//! token and a refresh token that stays until the rider disconnects.

use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use reqwest::Url;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;
use uuid::Uuid;

use crate::error::CloudError;
use crate::http::{check, client as http_client};

const LOGGER_TARGET: &str = "CloudOAuth";

/**
 * Where the browser comes back to: `http://127.0.0.1:<port>/sync/callback`, on any free port
 * (Google takes any loopback port for a desktop client), so a busy port can't stop it.
 */
pub const CALLBACK_PATH: &str = "/sync/callback";
/** How long a request from the browser may take to arrive in full */
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REQUEST_BYTES: usize = 8 * 1024;
/** An access token is renewed this long before it runs out */
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);
/**
 * How long the code is tried while the network can't be reached. A phone (Android 15 and
 * later) cuts a background app off the network: the browser's answer comes in over
 * 127.0.0.1, but the exchange has to wait until the rider is back in Fiets. The code stays
 * valid for a few minutes.
 */
const EXCHANGE_PATIENCE: Duration = Duration::from_secs(3 * 60);
/** How often the exchange is tried again meanwhile */
const EXCHANGE_RETRY: Duration = Duration::from_secs(2);

/**
 * A provider's OAuth endpoints and Fiets's registration with it.
 */
#[derive(Debug, Clone)]
pub struct OAuthClient {
    /** For messages, such as "Google Drive" */
    pub provider: &'static str,
    pub authorize_url: &'static str,
    pub token_url: &'static str,
    pub client_id: String,
    /**
     * Google's desktop clients have one, which can't be kept secret in an app anyone can
     * download; Google knows and relies on PKCE.
     */
    pub client_secret: Option<String>,
    pub scope: Option<&'static str>,
    /** More query parameters for the authorize page, such as asking for a refresh token */
    pub extra: &'static [(&'static str, &'static str)],
}

/**
 * What signing in or renewing gave.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct Tokens {
    pub access: String,
    /** None when renewing keeps the one there was */
    pub refresh: Option<String>,
    pub expires_at: Option<Instant>,
}

/**
 * One sign-in: what the browser is sent to, and what Fiets needs to finish it.
 */
#[derive(Debug)]
pub struct SignIn {
    client: OAuthClient,
    verifier: String,
    state: String,
    redirect_uri: String,
    listener: TcpListener,
}

impl SignIn {
    /** Starts listening on 127.0.0.1, on a free port, for the browser to come back. */
    pub async fn start(client: OAuthClient) -> Result<SignIn, CloudError> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| CloudError::Loopback(e.to_string()))?;
        let port = listener
            .local_addr()
            .map_err(|e| CloudError::Loopback(e.to_string()))?
            .port();
        let redirect_uri = format!("http://127.0.0.1:{port}{CALLBACK_PATH}");
        Ok(SignIn {
            client,
            verifier: random_text(),
            state: Uuid::new_v4().simple().to_string(),
            redirect_uri,
            listener,
        })
    }

    /** The page the rider signs in on, to open in their browser */
    pub fn authorize_url(&self) -> Result<String, CloudError> {
        let challenge = challenge(&self.verifier);
        let mut params = vec![
            ("client_id", self.client.client_id.as_str()),
            ("redirect_uri", &self.redirect_uri),
            ("response_type", "code"),
            ("state", &self.state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ];
        if let Some(scope) = self.client.scope {
            params.push(("scope", scope));
        }
        params.extend(self.client.extra.iter().copied());
        let url = Url::parse_with_params(self.client.authorize_url, params)
            .map_err(|e| CloudError::Loopback(e.to_string()))?;
        Ok(url.into())
    }

    /**
     * Waits for the browser to come back, then trades its code for tokens. Requests that
     * aren't the answer (a favicon) are turned away and waited past. The caller bounds the
     * wait and can drop it to stop.
     */
    pub async fn finish(self) -> Result<Tokens, CloudError> {
        let code = loop {
            let (stream, _) = self
                .listener
                .accept()
                .await
                .map_err(|e| CloudError::Loopback(e.to_string()))?;
            if let Some(answer) = answer(stream, &self.state, self.client.provider).await {
                break answer?;
            }
        };
        while_offline(|| {
            let mut form = vec![
                ("grant_type", "authorization_code"),
                ("code", code.as_str()),
                ("code_verifier", self.verifier.as_str()),
                ("redirect_uri", self.redirect_uri.as_str()),
            ];
            if let Some(scope) = self.client.scope {
                form.push(("scope", scope));
            }
            token_request(&self.client, form)
        })
        .await
    }
}

/**
 * `exchange` until it goes through or fails for another reason than the network, for at most
 * `EXCHANGE_PATIENCE`.
 */
async fn while_offline<T, F, Fut>(mut exchange: F) -> Result<T, CloudError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, CloudError>>,
{
    let deadline = tokio::time::Instant::now() + EXCHANGE_PATIENCE;
    loop {
        match exchange().await {
            Err(CloudError::Network(e)) if tokio::time::Instant::now() < deadline => {
                log::info!(target: LOGGER_TARGET, "Could not exchange the code yet, trying again: {e}");
                tokio::time::sleep(EXCHANGE_RETRY).await;
            }
            result => return result,
        }
    }
}

/** A new access token for the refresh token */
pub async fn refresh(client: &OAuthClient, refresh_token: &str) -> Result<Tokens, CloudError> {
    let mut form = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
    ];
    if let Some(scope) = client.scope {
        form.push(("scope", scope));
    }
    token_request(client, form).await
}

async fn token_request(
    client: &OAuthClient,
    mut form: Vec<(&str, &str)>,
) -> Result<Tokens, CloudError> {
    #[derive(Deserialize)]
    struct TokenJson {
        access_token: String,
        refresh_token: Option<String>,
        expires_in: Option<u64>,
    }

    form.push(("client_id", &client.client_id));
    if let Some(secret) = &client.client_secret {
        form.push(("client_secret", secret));
    }
    let response = http_client()?
        .post(client.token_url)
        .form(&form)
        .send()
        .await?;
    let response = match check(client.provider, response).await {
        // A refused grant is a 400: the refresh token was revoked, or the code used up.
        Err(CloudError::Http {
            status: 400,
            message,
            ..
        }) if message.contains("invalid_grant") => {
            return Err(CloudError::Unauthorized(client.provider));
        }
        other => other?,
    };
    let json: TokenJson = response.json().await?;
    Ok(Tokens {
        access: json.access_token,
        refresh: json.refresh_token,
        expires_at: json.expires_in.map(|seconds| {
            Instant::now() + Duration::from_secs(seconds).saturating_sub(EXPIRY_MARGIN)
        }),
    })
}

/**
 * The code the browser brought, an error for a refusal, or None for a request that isn't the
 * answer. Each one gets a page saying what happened.
 */
async fn answer(
    mut stream: TcpStream,
    state: &str,
    provider: &str,
) -> Option<Result<String, CloudError>> {
    let target = read_target(&mut stream).await?;
    let url = Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
    if url.path() != CALLBACK_PATH {
        respond(&mut stream, "404 Not Found", "Not found.").await;
        return None;
    }
    let query = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    let result = if query("state").as_deref() != Some(state) {
        Err(CloudError::StateMismatch)
    } else if let Some(code) = query("code") {
        Ok(code)
    } else if query("error").as_deref() == Some("access_denied") {
        Err(CloudError::Denied)
    } else {
        Err(CloudError::InvalidResponse(
            "the browser came back without a code".into(),
        ))
    };
    let page = match &result {
        Ok(_) => format!("Done here. Go back to Fiets to finish connecting {provider}."),
        Err(CloudError::Denied) => "Fiets was not connected. You can close this window.".into(),
        Err(_) => "Something went wrong. Close this window and try again in Fiets.".into(),
    };
    respond(&mut stream, "200 OK", &page).await;
    Some(result)
}

/** The request target of a GET, such as "/sync/callback?code=..." */
async fn read_target(stream: &mut TcpStream) -> Option<String> {
    let mut request = Vec::new();
    let mut buffer = [0_u8; 1024];
    let read = async {
        while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < MAX_REQUEST_BYTES {
            let n = stream.read(&mut buffer).await.ok()?;
            if n == 0 {
                break;
            }
            request.extend_from_slice(buffer.get(..n)?);
        }
        Some(())
    };
    tokio::time::timeout(READ_TIMEOUT, read).await.ok()??;
    let text = String::from_utf8_lossy(&request);
    let mut parts = text.lines().next()?.split_whitespace();
    (parts.next()? == "GET").then_some(())?;
    parts.next().map(str::to_owned)
}

async fn respond(stream: &mut TcpStream, status: &str, text: &str) {
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Fiets</title>\
         <body style=\"font-family:sans-serif;padding:3rem\"><p>{text}</p></body>"
    );
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if let Err(e) = stream.write_all(response.as_bytes()).await {
        log::debug!(target: LOGGER_TARGET, "Could not answer the browser: {e}");
    }
    let _ = stream.shutdown().await;
}

/** 64 random characters from the PKCE alphabet (two v4 UUIDs: 244 random bits) */
fn random_text() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/** The S256 code challenge of a verifier */
fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn the_challenge_is_rfc_7636s() {
        // RFC 7636, Appendix B
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[tokio::test]
    async fn the_authorize_url_asks_for_a_code_with_pkce_and_the_provider_s_extras() {
        let sign_in = SignIn::start(crate::google_drive::oauth_client("app".into(), None))
            .await
            .unwrap();

        let url = Url::parse(&sign_in.authorize_url().unwrap()).unwrap();

        assert_eq!(url.host_str(), Some("accounts.google.com"));
        let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query["client_id"], "app");
        assert_eq!(query["code_challenge"], challenge(&sign_in.verifier));
        assert_eq!(query["code_challenge_method"], "S256");
        assert_eq!(query["access_type"], "offline");
        assert_eq!(
            query["scope"],
            "https://www.googleapis.com/auth/drive.appdata"
        );
        assert!(query["redirect_uri"].starts_with("http://127.0.0.1:"));
        assert!(query["redirect_uri"].ends_with(CALLBACK_PATH));
    }

    #[tokio::test]
    async fn the_listener_takes_the_answer_past_other_requests() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let waiting = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                if let Some(answer) = answer(stream, "s1", "Google Drive").await {
                    return answer;
                }
            }
        });
        let favicon = get(port, "/favicon.ico").await;
        let page = get(port, &format!("{CALLBACK_PATH}?code=c0de&state=s1")).await;

        assert!(favicon.starts_with("HTTP/1.1 404"));
        assert!(page.contains("Go back to Fiets to finish connecting Google Drive"));
        assert_eq!(waiting.await.unwrap().unwrap(), "c0de");
    }

    #[tokio::test(start_paused = true)]
    async fn the_code_is_tried_again_while_the_network_is_away_and_not_for_ever() {
        let tries = std::sync::atomic::AtomicUsize::new(0);
        let back_on_the_third: Result<&str, CloudError> = while_offline(|| {
            let n = tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            async move {
                if n < 2 {
                    Err(CloudError::Network("blocked".into()))
                } else {
                    Ok("tokens")
                }
            }
        })
        .await;
        assert_eq!(back_on_the_third.unwrap(), "tokens");

        let started = tokio::time::Instant::now();
        let never: Result<(), CloudError> =
            while_offline(|| async { Err(CloudError::Network("blocked".into())) }).await;
        assert!(matches!(never, Err(CloudError::Network(_))));
        assert!(started.elapsed() >= EXCHANGE_PATIENCE);

        let refused: Result<(), CloudError> =
            while_offline(|| async { Err(CloudError::Denied) }).await;
        assert!(matches!(refused, Err(CloudError::Denied)));
    }

    #[tokio::test]
    async fn a_refusal_and_a_wrong_state_are_errors() {
        for (query, expected) in [
            ("error=access_denied&state=s1", "Denied"),
            ("code=c0de&state=other", "StateMismatch"),
        ] {
            let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let waiting = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                answer(stream, "s1", "Google Drive").await.unwrap()
            });

            get(port, &format!("{CALLBACK_PATH}?{query}")).await;

            let error = waiting.await.unwrap().unwrap_err();
            assert!(format!("{error:?}").starts_with(expected), "{error:?}");
        }
    }

    /** What a browser's GET of `target` gets back */
    async fn get(port: u16, target: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream
            .write_all(format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response
    }
}
