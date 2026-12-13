//! What a page logged and requested, for `console` and `network`.
//!
//! Requests are recorded from the start: the Network domain is on anyway for
//! settling and changes nothing in the page. Console messages need
//! `Runtime.enable`, which okyra keeps off by default, so they are recorded
//! only once the first `console` call turns it on for that page. The browser keeps
//! what the page logged before and sends it on enable, so that first call
//! still lists it.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use okyra_cdp::{Connection, Event};
use serde_json::{Value, json};
use tokio::sync::broadcast::{self, error::RecvError, error::TryRecvError};
use tokio::task::JoinHandle;

use crate::{Error, Result};

/// Requests kept for `network --body`; older ones are forgotten.
const KEPT_REQUESTS: usize = 500;
/// Console messages kept between two `console` calls.
const KEPT_MESSAGES: usize = 500;
/// Most lines one call prints; the newest are kept.
const MAX_LINES: usize = 50;
/// Longest console message and URL printed, in characters.
const MAX_TEXT: usize = 300;
const MAX_URL: usize = 160;
/// Longest response body returned, in characters.
const MAX_BODY: usize = 4000;

struct Request {
    id: u64,
    method: String,
    url: String,
    kind: String,
    status: Option<i64>,
    failed: Option<String>,
    bytes: Option<f64>,
}

struct Message {
    error: bool,
    line: String,
}

#[derive(Default)]
struct State {
    requests: VecDeque<Request>,
    /// CDP request id to ours, for the events that follow a request.
    ids: HashMap<String, u64>,
    next_id: u64,
    /// The highest request id a `network` call has listed.
    listed: u64,
    /// Console messages since the last `console` call.
    messages: VecDeque<Message>,
    dropped: usize,
}

/// Records one page's requests, and its console once asked. Dropping it
/// stops the recording.
pub(crate) struct Logs {
    state: Arc<Mutex<State>>,
    network: JoinHandle<()>,
    /// The console recorder once turned on. An async lock, held while the
    /// first call turns it on, so two calls at once cannot both do it.
    console: tokio::sync::Mutex<Option<JoinHandle<()>>>,
}

impl Drop for Logs {
    fn drop(&mut self) {
        self.network.abort();
        if let Some(task) = self.console.get_mut().take() {
            task.abort();
        }
    }
}

impl Logs {
    /// Starts recording requests. Called before the page enables Network,
    /// so no early request is missed.
    pub(crate) fn watch(cdp: &Connection, session_id: &str) -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let network = record(cdp.events(), session_id, state.clone(), on_network);
        Self {
            state,
            network,
            console: tokio::sync::Mutex::new(None),
        }
    }

    /// The `console` lines since the last call; `errors` keeps only errors.
    /// The first call turns console capture on for this page.
    pub(crate) async fn console(
        &self,
        cdp: &Connection,
        session_id: &str,
        errors: bool,
    ) -> Result<String> {
        let mut console = self.console.lock().await;
        let first = console.is_none();
        if first {
            // Subscribed first: the replay of earlier messages arrives
            // before the enable replies, so it is all queued once they do.
            let mut events = cdp.events();
            cdp.call_session(session_id, "Runtime.enable", json!({}))
                .await?;
            cdp.call_session(session_id, "Log.enable", json!({}))
                .await?;
            loop {
                match events.try_recv() {
                    Ok(event) if event.session_id.as_deref() == Some(session_id) => {
                        on_console(&mut self.state.lock().unwrap(), &event);
                    }
                    Ok(_) | Err(TryRecvError::Lagged(_)) => {}
                    Err(_) => break,
                }
            }
            let task = record(events, session_id, self.state.clone(), on_console);
            *console = Some(task);
        }
        drop(console);
        let mut state = self.state.lock().unwrap();
        let dropped = std::mem::take(&mut state.dropped);
        let lines: Vec<String> = state
            .messages
            .drain(..)
            .filter(|m| m.error || !errors)
            .map(|m| m.line)
            .collect();
        let what = if errors { "errors" } else { "console messages" };
        let mut out = match (lines.is_empty(), first) {
            (true, true) => format!("no {what} yet; console capture is on for this page now"),
            (true, false) => format!("no {what} since the last call"),
            (false, _) => newest(&lines),
        };
        if dropped > 0 {
            out.push_str(&format!("\n({dropped} older messages were not kept)"));
        }
        Ok(out)
    }

    /// The `network` lines for requests since the last call whose URL
    /// contains `url`.
    pub(crate) fn network(&self, url: Option<&str>) -> String {
        let mut state = self.state.lock().unwrap();
        let listed = state.listed;
        let lines: Vec<String> = state
            .requests
            .iter()
            .filter(|r| r.id > listed && url.is_none_or(|u| r.url.contains(u)))
            .map(Request::line)
            .collect();
        state.listed = state.next_id;
        if lines.is_empty() {
            return "no requests since the last call".to_owned();
        }
        newest(&lines)
    }

    /// The response body of request `id`, as text, capped.
    pub(crate) async fn body(&self, cdp: &Connection, session_id: &str, id: u64) -> Result<String> {
        let request_id = {
            let state = self.state.lock().unwrap();
            state
                .ids
                .iter()
                .find(|(_, ours)| **ours == id)
                .map(|(theirs, _)| theirs.clone())
        };
        let Some(request_id) = request_id else {
            return Err(Error::Script(format!(
                "no request #{id}; it is older than the last {KEPT_REQUESTS} or not made yet"
            )));
        };
        let reply = cdp
            .call_session(
                session_id,
                "Network.getResponseBody",
                json!({ "requestId": request_id }),
            )
            .await?;
        let body = reply["body"].as_str().unwrap_or_default();
        let text = if reply["base64Encoded"] == true {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(body)
                .unwrap_or_default();
            match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(e) => return Ok(format!("binary body, {} bytes", e.into_bytes().len())),
            }
        } else {
            body.to_owned()
        };
        let length = text.chars().count();
        if length <= MAX_BODY {
            return Ok(text);
        }
        let head: String = text.chars().take(MAX_BODY).collect();
        Ok(format!("{head}\n... {} more characters", length - MAX_BODY))
    }
}

/// Spawns a task that hands this session's events to `handle`.
fn record(
    mut events: broadcast::Receiver<Event>,
    session_id: &str,
    state: Arc<Mutex<State>>,
    handle: fn(&mut State, &Event),
) -> JoinHandle<()> {
    let session_id = session_id.to_owned();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) if event.session_id.as_deref() == Some(session_id.as_str()) => {
                    handle(&mut state.lock().unwrap(), &event);
                }
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            }
        }
    })
}

fn on_network(state: &mut State, event: &Event) {
    let p = &event.params;
    let request_id = p["requestId"].as_str().unwrap_or_default();
    match event.method.as_str() {
        "Network.requestWillBeSent" => {
            let url = p["request"]["url"].as_str().unwrap_or_default();
            if url.starts_with("data:") || is_favicon(url) {
                return;
            }
            // A redirect reuses the request id; the hop before it ends here.
            if let Some(status) = p["redirectResponse"]["status"].as_i64()
                && let Some(request) = state.request(request_id)
            {
                request.status = Some(status);
            }
            state.next_id += 1;
            let id = state.next_id;
            state.ids.insert(request_id.to_owned(), id);
            state.requests.push_back(Request {
                id,
                method: p["request"]["method"].as_str().unwrap_or("GET").to_owned(),
                url: url.to_owned(),
                kind: p["type"].as_str().unwrap_or("other").to_lowercase(),
                status: None,
                failed: None,
                bytes: None,
            });
            if state.requests.len() > KEPT_REQUESTS
                && let Some(old) = state.requests.pop_front()
            {
                state.ids.retain(|_, ours| *ours != old.id);
            }
        }
        "Network.responseReceived" => {
            if let Some(request) = state.request(request_id) {
                request.status = p["response"]["status"].as_i64();
            }
        }
        "Network.loadingFinished" => {
            if let Some(request) = state.request(request_id) {
                request.bytes = p["encodedDataLength"].as_f64();
            }
        }
        "Network.loadingFailed" => {
            if let Some(request) = state.request(request_id) {
                request.failed = Some(p["errorText"].as_str().unwrap_or("failed").to_owned());
            }
        }
        _ => {}
    }
}

fn on_console(state: &mut State, event: &Event) {
    let p = &event.params;
    let message = match event.method.as_str() {
        "Runtime.consoleAPICalled" => {
            let kind = p["type"].as_str().unwrap_or("log");
            let text: Vec<String> = p["args"]
                .as_array()
                .map(|args| args.iter().map(remote_text).collect())
                .unwrap_or_default();
            let at = &p["stackTrace"]["callFrames"][0];
            let error = matches!(kind, "error" | "assert");
            let level = match kind {
                "warning" => "warn",
                "assert" => "error",
                other => other,
            };
            Message {
                error,
                line: line(level, &text.join(" "), place(at)),
            }
        }
        "Runtime.exceptionThrown" => {
            let details = &p["exceptionDetails"];
            let text = details["exception"]["description"]
                .as_str()
                .and_then(|d| d.lines().next())
                .map(|first| format!("Uncaught {first}"))
                .unwrap_or_else(|| details["text"].as_str().unwrap_or("Uncaught").to_owned());
            Message {
                error: true,
                line: line("error", &text, place(details)),
            }
        }
        "Log.entryAdded" => {
            let entry = &p["entry"];
            let level = match entry["level"].as_str().unwrap_or("info") {
                "verbose" => return,
                "warning" => "warn",
                other => other,
            };
            if entry["url"].as_str().is_some_and(is_favicon) {
                return;
            }
            let url = entry["url"].as_str().map(|u| short(u, MAX_URL));
            Message {
                error: level == "error",
                line: line(level, entry["text"].as_str().unwrap_or_default(), url),
            }
        }
        _ => return,
    };
    state.messages.push_back(message);
    if state.messages.len() > KEPT_MESSAGES {
        state.messages.pop_front();
        state.dropped += 1;
    }
}

impl State {
    fn request(&mut self, request_id: &str) -> Option<&mut Request> {
        let id = *self.ids.get(request_id)?;
        self.requests.iter_mut().rev().find(|r| r.id == id)
    }
}

impl Request {
    /// `#3 POST 500 fetch 61 B http://host/api/save`
    fn line(&self) -> String {
        let status = match (&self.failed, self.status) {
            (Some(error), _) => format!("failed {error}"),
            (None, Some(status)) => status.to_string(),
            (None, None) => "pending".to_owned(),
        };
        let size = self.bytes.map(size).unwrap_or_else(|| "-".to_owned());
        format!(
            "#{} {} {status} {} {size} {}",
            self.id,
            self.method,
            self.kind,
            short(&self.url, MAX_URL)
        )
    }
}

fn size(bytes: f64) -> String {
    match bytes {
        b if b < 1000.0 => format!("{b} B"),
        b if b < 1_000_000.0 => format!("{:.1} kB", b / 1000.0),
        b => format!("{:.1} MB", b / 1_000_000.0),
    }
}

/// `error Save failed: 500 (app.js:31)`
fn line(level: &str, text: &str, at: Option<String>) -> String {
    let text = short(text.trim(), MAX_TEXT);
    match at {
        Some(at) => format!("{level} {text} ({at})"),
        None => format!("{level} {text}"),
    }
}

/// `app.js:31` from a call frame or exception details: the file name and
/// line, since the full URL is the page's own most of the time.
fn place(at: &Value) -> Option<String> {
    let url = at["url"].as_str().filter(|u| !u.is_empty())?;
    let file = url
        .rsplit('/')
        .next()
        .filter(|f| !f.is_empty())
        .unwrap_or(url);
    let line = at["lineNumber"].as_u64().map_or(0, |l| l + 1);
    Some(format!("{}:{line}", short(file, MAX_URL)))
}

/// The browser asks for `/favicon.ico` on its own, not the page; that
/// request and its 404 are left out.
fn is_favicon(url: &str) -> bool {
    url.ends_with("/favicon.ico")
}

/// A console argument as text: a string as it is, an object by its
/// preview, such as `{status: 500, ok: false}`.
fn remote_text(arg: &Value) -> String {
    if let Some(text) = arg["value"].as_str() {
        return text.to_owned();
    }
    if let Some(preview) = arg["preview"]["properties"].as_array()
        && arg["subtype"] != "error"
    {
        let fields: Vec<String> = preview
            .iter()
            .map(|f| {
                let value = f["value"].as_str().unwrap_or_default();
                if f["type"] == "string" {
                    format!("{}: {value:?}", f["name"].as_str().unwrap_or_default())
                } else {
                    format!("{}: {value}", f["name"].as_str().unwrap_or_default())
                }
            })
            .collect();
        let more = if arg["preview"]["overflow"] == true {
            ", ..."
        } else {
            ""
        };
        return if arg["subtype"] == "array" {
            format!("[{}{more}]", fields.join(", "))
        } else {
            format!("{{{}{more}}}", fields.join(", "))
        };
    }
    match (&arg["value"], arg["description"].as_str()) {
        (Value::Null, Some(description)) => description.to_owned(),
        (Value::Null, None) => arg["unserializableValue"]
            .as_str()
            .or(arg["type"].as_str())
            .unwrap_or_default()
            .to_owned(),
        (value, _) => value.to_string(),
    }
}

/// The newest MAX_LINES lines, with a note on how many came before.
fn newest(lines: &[String]) -> String {
    let skip = lines.len().saturating_sub(MAX_LINES);
    let mut out = String::new();
    if skip > 0 {
        out.push_str(&format!("({skip} earlier lines not shown)\n"));
    }
    out.push_str(&lines[skip..].join("\n"));
    out
}

fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let head: String = text.chars().take(max - 3).collect();
    format!("{head}...")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(method: &str, params: Value) -> Event {
        Event {
            method: method.to_owned(),
            params,
            session_id: Some("s".to_owned()),
        }
    }

    #[test]
    fn a_request_line_shows_method_status_type_size_and_url() {
        let mut state = State::default();
        on_network(
            &mut state,
            &event(
                "Network.requestWillBeSent",
                json!({ "requestId": "9.1", "type": "Fetch",
                        "request": { "method": "POST", "url": "http://h/api/save" } }),
            ),
        );
        on_network(
            &mut state,
            &event(
                "Network.responseReceived",
                json!({ "requestId": "9.1", "response": { "status": 500 } }),
            ),
        );
        on_network(
            &mut state,
            &event(
                "Network.loadingFinished",
                json!({ "requestId": "9.1", "encodedDataLength": 1530 }),
            ),
        );
        assert_eq!(
            state.requests[0].line(),
            "#1 POST 500 fetch 1.5 kB http://h/api/save"
        );
    }

    #[test]
    fn console_lines_name_the_level_text_and_place() {
        let mut state = State::default();
        on_console(
            &mut state,
            &event(
                "Runtime.consoleAPICalled",
                json!({ "type": "error",
                        "args": [{ "type": "string", "value": "Save failed:" },
                                 { "type": "object", "preview": { "properties": [
                                     { "name": "status", "type": "number", "value": "500" },
                                     { "name": "error", "type": "string", "value": "disk full" } ] } }],
                        "stackTrace": { "callFrames": [{ "url": "http://h/js/app.js", "lineNumber": 30 }] } }),
            ),
        );
        on_console(
            &mut state,
            &event(
                "Runtime.consoleAPICalled",
                json!({ "type": "log", "args": [{ "type": "number", "value": 3 }] }),
            ),
        );
        let lines: Vec<&str> = state.messages.iter().map(|m| m.line.as_str()).collect();
        assert_eq!(
            lines,
            [
                r#"error Save failed: {status: 500, error: "disk full"} (app.js:31)"#,
                "log 3"
            ]
        );
        assert!(state.messages[0].error && !state.messages[1].error);
    }

    #[test]
    fn only_the_newest_lines_print() {
        let lines: Vec<String> = (1..=60).map(|n| n.to_string()).collect();
        let out = newest(&lines);
        assert!(out.starts_with("(10 earlier lines not shown)\n11\n"));
        assert!(out.ends_with("\n60"));
    }
}
