//! The e2e server: the app's real commands, state and database behind HTTP, without a window,
//! for the Playwright tests in `e2e/`. The tests run the frontend in a browser, where a shim
//! (`e2e/support/tauriShim.ts`) sends each `invoke` here and polls the events the app emits.
//!
//! The app is built on Tauri's mock runtime (`tauri::test`) by the same `build_app` as the
//! real one, with its database where the tests say, intervals.icu unconfigured and Bluetooth
//! left alone until a command asks for it. Commands go through Tauri's own IPC
//! (`get_ipc_response`), so they read their arguments and state as in the app.
//!
//! - `POST /invoke` with `{ "cmd", "args" }` answers `{ "ok": result }` or `{ "err": error }`,
//!   the error as the command rejects with it (an `AppError`, or Tauri's text).
//! - `GET /events?after=<seq>` answers the events emitted since, `[{ "seq", "event", "payload" }]`.
//! - `GET /health` answers once the app is set up.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use serde_json::{json, Value};
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
use tauri::test::{
    get_ipc_response, mock_builder, mock_context, noop_assets, MockRuntime, INVOKE_KEY,
};
use tauri::webview::InvokeRequest;
use tauri::{Listener as _, RunEvent, Url, WebviewWindow, WebviewWindowBuilder};
use thiserror::Error;
use tiny_http::{Header, Method, Request, Response, Server};

use crate::app::events;
use crate::{build_app, DatabaseFile, IntervalsSetup, Setup};

const LOGGER_TARGET: &str = "E2e";
/** The origin commands are invoked from, as in the app */
const APP_URL: &str = "http://tauri.localhost";

#[derive(Debug, Error)]
pub enum E2eServerError {
    #[error("Could not build the app: {0}")]
    App(#[from] tauri::Error),
    #[error("Could not listen on port {port}: {reason}")]
    Listen { port: u16, reason: String },
}

/**
 * Builds the app with its database at `database` and answers on 127.0.0.1:`port` until the
 * process is killed. The app runs its (mock) event loop on this thread, which also runs its
 * `setup`; `/health` answers once that is done.
 */
pub fn serve(port: u16, database: PathBuf) -> Result<(), E2eServerError> {
    let setup = Setup {
        database: DatabaseFile::At(database),
        intervals: IntervalsSetup::Unconfigured,
        bluetooth: false,
    };
    // The fs plugin reads the imported workout files, as in the app.
    let builder = mock_builder().plugin(tauri_plugin_fs::init());
    let app = build_app(builder, setup, mock_context(noop_assets()))?;
    let webview = WebviewWindowBuilder::new(&app, "main", Default::default()).build()?;

    let events = Arc::new(EventLog::default());
    for name in events::ALL {
        let log = Arc::clone(&events);
        app.listen_any(name, move |event| log.push(name, event.payload()));
    }

    let server = Server::http(("127.0.0.1", port)).map_err(|e| E2eServerError::Listen {
        port,
        reason: e.to_string(),
    })?;
    let ready = Arc::new(AtomicBool::new(false));
    let server_ready = Arc::clone(&ready);
    thread::spawn(move || {
        for request in server.incoming_requests() {
            let webview = webview.clone();
            let events = Arc::clone(&events);
            let ready = server_ready.load(Ordering::Acquire);
            // A command may wait on another (the database worker, a lock), so each gets a
            // thread.
            thread::spawn(move || respond(request, ready, &webview, &events));
        }
    });

    app.run(move |_, event| {
        if let RunEvent::Ready = event {
            ready.store(true, Ordering::Release);
            log::info!(target: LOGGER_TARGET, "Listening on http://127.0.0.1:{port}");
        }
    });
    Ok(())
}

fn respond(
    mut request: Request,
    ready: bool,
    webview: &WebviewWindow<MockRuntime>,
    events: &EventLog,
) {
    let method = request.method().clone();
    let url = request.url().to_owned();
    let response = match (&method, url.as_str()) {
        (Method::Options, _) => Response::from_string("").with_status_code(204),
        (_, _) if !ready => Response::from_string("Setting up").with_status_code(503),
        (Method::Get, "/health") => json_response(&json!("ok")),
        (Method::Get, url) if url.starts_with("/events") => {
            json_response(&events.after(after_seq(url)))
        }
        (Method::Post, "/invoke") => {
            let mut body = String::new();
            match request.as_reader().read_to_string(&mut body) {
                Ok(_) => json_response(&invoke(webview, &body)),
                Err(e) => Response::from_string(e.to_string()).with_status_code(400),
            }
        }
        _ => Response::from_string("Not found").with_status_code(404),
    };
    // The frontend comes from Vite's server, another origin.
    let response = [
        ("Access-Control-Allow-Origin", "*"),
        ("Access-Control-Allow-Headers", "content-type"),
        ("Access-Control-Allow-Methods", "GET, POST, OPTIONS"),
    ]
    .into_iter()
    .filter_map(|(name, value)| Header::from_bytes(name, value).ok())
    .fold(response, Response::with_header);
    if let Err(e) = request.respond(response) {
        log::warn!(target: LOGGER_TARGET, "Could not answer {method} {url}: {e}");
    }
}

/** Runs a command through Tauri's IPC, as the webview would */
fn invoke(webview: &WebviewWindow<MockRuntime>, body: &str) -> Value {
    let request: Value = match serde_json::from_str(body) {
        Ok(request) => request,
        Err(e) => return json!({ "err": format!("The request isn't JSON: {e}") }),
    };
    let Some(cmd) = request.get("cmd").and_then(Value::as_str) else {
        return json!({ "err": "The request has no cmd" });
    };
    let url = match APP_URL.parse::<Url>() {
        Ok(url) => url,
        Err(e) => return json!({ "err": e.to_string() }),
    };
    log::debug!(target: LOGGER_TARGET, "invoke {cmd}");
    let invoke = InvokeRequest {
        cmd: cmd.to_owned(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url,
        body: InvokeBody::Json(request.get("args").cloned().unwrap_or_else(|| json!({}))),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_owned(),
    };
    match get_ipc_response(webview, invoke) {
        Ok(InvokeResponseBody::Json(result)) => {
            json!({ "ok": serde_json::from_str::<Value>(&result).unwrap_or(Value::Null) })
        }
        Ok(InvokeResponseBody::Raw(bytes)) => json!({ "ok": bytes }),
        Err(error) => json!({ "err": error }),
    }
}

fn json_response(value: &Value) -> Response<std::io::Cursor<Vec<u8>>> {
    let response = Response::from_string(value.to_string());
    match Header::from_bytes("Content-Type", "application/json") {
        Ok(header) => response.with_header(header),
        Err(()) => response,
    }
}

/** The `after` of `/events?after=<seq>`, 0 without one */
fn after_seq(url: &str) -> usize {
    url.split_once("after=")
        .and_then(|(_, rest)| rest.split('&').next())
        .and_then(|seq| seq.parse().ok())
        .unwrap_or(0)
}

/**
 * Every event the app emitted, numbered from 1, kept for the test's whole run.
 */
#[derive(Default)]
struct EventLog {
    events: Mutex<Vec<Value>>,
}

impl EventLog {
    fn push(&self, event: &str, payload: &str) {
        let payload = serde_json::from_str::<Value>(payload).unwrap_or(Value::Null);
        let mut events = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        let seq = events.len() + 1;
        events.push(json!({ "seq": seq, "event": event, "payload": payload }));
    }

    fn after(&self, seq: usize) -> Value {
        let events = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        Value::Array(events.get(seq..).unwrap_or_default().to_vec())
    }
}
