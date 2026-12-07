//! Signing in to intervals.icu with OAuth 2: the authorization code flow with PKCE, for an app
//! that can't keep a secret. The rider signs in in their browser, which comes back to a
//! listener on 127.0.0.1 with a code that Fiets trades for a token. intervals.icu issues no
//! refresh tokens; the token works until the rider disconnects Fiets.

use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use reqwest::Url;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use uuid::Uuid;

use crate::api::{AccessToken, Athlete};
use crate::client::{check, http_client, BASE_URL};
use crate::error::IntervalsError;

const LOGGER_TARGET: &str = "IntervalsOAuth";

/** Planned workouts (read and write) and activities (upload) */
pub const SCOPES: &str = "ACTIVITY:WRITE,CALENDAR:WRITE";
/**
 * Where the browser comes back to: `http://127.0.0.1:41827/intervals/callback`, registered with
 * intervals.icu as it is. intervals.icu compares the port too, so it can't be any free one.
 */
pub const CALLBACK_PORT: u16 = 41827;
pub const CALLBACK_PATH: &str = "/intervals/callback";
/** How long a request from the browser may take to arrive in full */
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REQUEST_BYTES: usize = 8 * 1024;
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
 * One sign-in: what the browser is sent to, and what Fiets needs to finish it.
 */
#[derive(Debug)]
pub struct SignIn {
    client_id: String,
    verifier: String,
    state: String,
    redirect_uri: String,
    listener: TcpListener,
}

/**
 * What signing in gave: the token and whose it is.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct Authorization {
    pub token: AccessToken,
    pub athlete: Athlete,
    /** What the rider allowed, such as `SCOPES` */
    pub scope: Option<String>,
}

impl SignIn {
    /**
     * Starts listening on 127.0.0.1 for the browser to come back.
     */
    pub async fn start(client_id: &str) -> Result<SignIn, IntervalsError> {
        SignIn::start_on(client_id, CALLBACK_PORT).await
    }

    async fn start_on(client_id: &str, port: u16) -> Result<SignIn, IntervalsError> {
        let listener = TcpListener::bind(("127.0.0.1", port))
            .await
            .map_err(|e| IntervalsError::Loopback(format!("port {port}: {e}")))?;
        let port = listener
            .local_addr()
            .map_err(|e| IntervalsError::Loopback(e.to_string()))?
            .port();
        Ok(SignIn {
            client_id: client_id.to_owned(),
            verifier: random_text(),
            state: Uuid::new_v4().simple().to_string(),
            redirect_uri: format!("http://127.0.0.1:{port}{CALLBACK_PATH}"),
            listener,
        })
    }

    /** The page the rider signs in on, to open in their browser */
    pub fn authorize_url(&self) -> Result<String, IntervalsError> {
        let challenge = challenge(&self.verifier);
        let url = Url::parse_with_params(
            &format!("{BASE_URL}/oauth/authorize"),
            [
                ("client_id", self.client_id.as_str()),
                ("redirect_uri", &self.redirect_uri),
                ("response_type", "code"),
                ("scope", SCOPES),
                ("state", &self.state),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
            ],
        )
        .map_err(|e| IntervalsError::Loopback(e.to_string()))?;
        Ok(url.into())
    }

    /**
     * Waits for the browser to come back, then trades its code for a token. Requests that
     * aren't the answer (a favicon) are turned away and waited past. The caller bounds the
     * wait (the rider may never finish) and can drop it to stop.
     */
    pub async fn finish(self) -> Result<Authorization, IntervalsError> {
        let code = loop {
            let (stream, _) = self
                .listener
                .accept()
                .await
                .map_err(|e| IntervalsError::Loopback(e.to_string()))?;
            if let Some(answer) = answer(stream, &self.state).await {
                break answer?;
            }
        };
        while_offline(|| exchange(&self.client_id, &code, &self.verifier, &self.redirect_uri)).await
    }

    #[cfg(test)]
    fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }
}

/**
 * The code the browser brought, an error for a refusal, or None for a request that isn't the
 * answer. Each one gets a page saying what happened.
 */
async fn answer(mut stream: TcpStream, state: &str) -> Option<Result<String, IntervalsError>> {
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
        Err(IntervalsError::StateMismatch)
    } else if let Some(code) = query("code") {
        Ok(code)
    } else if query("error").as_deref() == Some("access_denied") {
        Err(IntervalsError::Denied)
    } else {
        Err(IntervalsError::InvalidResponse(
            "the browser came back without a code".into(),
        ))
    };
    let page = match &result {
        Ok(_) => "Done here. Go back to Fiets to finish connecting intervals.icu.",
        Err(IntervalsError::Denied) => "Fiets was not connected. You can close this window.",
        Err(_) => "Something went wrong. Close this window and try again in Fiets.",
    };
    respond(&mut stream, "200 OK", page).await;
    Some(result)
}

/** The request target of a GET, such as "/intervals/callback?code=..." */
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

/**
 * `exchange` until it goes through or fails for another reason than the network, for at most
 * `EXCHANGE_PATIENCE`.
 */
async fn while_offline<T, F, Fut>(mut exchange: F) -> Result<T, IntervalsError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, IntervalsError>>,
{
    let deadline = tokio::time::Instant::now() + EXCHANGE_PATIENCE;
    loop {
        match exchange().await {
            Err(IntervalsError::Network(e)) if tokio::time::Instant::now() < deadline => {
                log::info!(target: LOGGER_TARGET, "Could not exchange the code yet, trying again: {e}");
                tokio::time::sleep(EXCHANGE_RETRY).await;
            }
            result => return result,
        }
    }
}

/** Trades the browser's code for a token */
async fn exchange(
    client_id: &str,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
) -> Result<Authorization, IntervalsError> {
    #[derive(Deserialize)]
    struct TokenJson {
        access_token: String,
        scope: Option<String>,
        athlete: AthleteJson,
    }
    #[derive(Deserialize)]
    struct AthleteJson {
        id: String,
        name: Option<String>,
    }

    let response = http_client()?
        .post(format!("{BASE_URL}/api/oauth/token"))
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect_uri),
        ])
        .send()
        .await?;
    let json: TokenJson = check(response).await?.json().await?;
    log::info!(target: LOGGER_TARGET, "Connected to athlete {}", json.athlete.id);
    Ok(Authorization {
        token: AccessToken::new(json.access_token),
        athlete: Athlete {
            id: json.athlete.id,
            name: json.athlete.name,
        },
        scope: json.scope,
    })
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
    async fn the_authorize_url_asks_for_a_code_with_pkce() {
        let sign_in = SignIn::start_on("fiets", 0).await.unwrap();

        let url = Url::parse(&sign_in.authorize_url().unwrap()).unwrap();

        assert_eq!(url.host_str(), Some("intervals.icu"));
        assert_eq!(url.path(), "/oauth/authorize");
        let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query["client_id"], "fiets");
        assert_eq!(query["scope"], SCOPES);
        assert_eq!(query["code_challenge"], challenge(&sign_in.verifier));
        assert_eq!(query["code_challenge_method"], "S256");
        assert_eq!(query["redirect_uri"], sign_in.redirect_uri());
        assert!(sign_in.redirect_uri().starts_with("http://127.0.0.1:"));
        assert!(sign_in.redirect_uri().ends_with(CALLBACK_PATH));
    }

    #[tokio::test]
    async fn the_listener_takes_the_answer_past_other_requests() {
        let (listener, state) = listening().await;
        let port = listener.local_addr().unwrap().port();

        let waiting = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                if let Some(answer) = answer(stream, "s1").await {
                    return answer;
                }
            }
        });
        let favicon = get(port, "/favicon.ico").await;
        let page = get(port, &format!("{CALLBACK_PATH}?code=c0de&state={state}")).await;

        assert!(favicon.starts_with("HTTP/1.1 404"));
        assert!(page.contains("Go back to Fiets to finish connecting intervals.icu"));
        assert_eq!(waiting.await.unwrap().unwrap(), "c0de");
    }

    #[tokio::test(start_paused = true)]
    async fn the_code_is_tried_again_while_the_network_is_away_and_not_for_ever() {
        let tries = std::sync::atomic::AtomicUsize::new(0);
        let back_on_the_third: Result<&str, IntervalsError> = while_offline(|| {
            let n = tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            async move {
                if n < 2 {
                    Err(IntervalsError::Network("blocked".into()))
                } else {
                    Ok("tokens")
                }
            }
        })
        .await;
        assert_eq!(back_on_the_third.unwrap(), "tokens");

        let started = tokio::time::Instant::now();
        let never: Result<(), IntervalsError> =
            while_offline(|| async { Err(IntervalsError::Network("blocked".into())) }).await;
        assert!(matches!(never, Err(IntervalsError::Network(_))));
        assert!(started.elapsed() >= EXCHANGE_PATIENCE);

        let refused: Result<(), IntervalsError> =
            while_offline(|| async { Err(IntervalsError::Denied) }).await;
        assert!(matches!(refused, Err(IntervalsError::Denied)));
    }

    #[tokio::test]
    async fn a_refusal_and_a_wrong_state_are_errors() {
        for (query, expected) in [
            ("error=access_denied&state=s1", "Denied"),
            ("code=c0de&state=other", "StateMismatch"),
        ] {
            let (listener, _) = listening().await;
            let port = listener.local_addr().unwrap().port();
            let waiting = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                answer(stream, "s1").await.unwrap()
            });

            get(port, &format!("{CALLBACK_PATH}?{query}")).await;

            let error = waiting.await.unwrap().unwrap_err();
            assert!(format!("{error:?}").starts_with(expected), "{error:?}");
        }
    }

    async fn listening() -> (TcpListener, &'static str) {
        (TcpListener::bind(("127.0.0.1", 0)).await.unwrap(), "s1")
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
