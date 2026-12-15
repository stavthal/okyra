//! A stand in for a browser's own remote debugging port, for tests: it
//! answers the CDP commands okyra sends to open and drive a tab, keeps its
//! tabs across sockets as a real browser does, and can lose a socket on
//! cue, so tests can see okyra find a dead link and reattach.
//!
//! It also plays the okyra extension's service worker, since a session
//! attached to a running browser opens tabs through the extension.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;

/// The worker URL okyra looks for; it matches `EXTENSION_ID` in the engine.
const WORKER_URL: &str = "chrome-extension://imekdappiefkdejdikiodppgaekcdmne/background.js";

/// What the fake does when it gets the command a test named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Closes the socket instead of answering, as a browser that quit.
    Drop,
    /// Never answers that or anything after it on the socket, which stays
    /// open: a half open link, as after a laptop slept.
    Stall,
    /// Never answers that one command but answers the rest: a slow tab on
    /// a link that still works.
    Ignore,
    /// Answers that one command with a CDP error: a tab that went away.
    Fail,
}

#[derive(Default)]
struct Tabs {
    /// Target id and URL of every open tab.
    open: Vec<(String, String)>,
    next: usize,
    /// The next command with this method gets this fault, once.
    fault: Option<(String, Fault)>,
}

pub struct FakeBrowser {
    pub addr: SocketAddr,
    tabs: Arc<Mutex<Tabs>>,
    sockets: Arc<AtomicUsize>,
    /// Bumped by `drop_sockets`; every socket served closes when it changes.
    generation: watch::Sender<u64>,
    server: tokio::task::AbortHandle,
}

impl FakeBrowser {
    pub async fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let tabs = Arc::new(Mutex::new(Tabs::default()));
        let sockets = Arc::new(AtomicUsize::new(0));
        let (generation, _) = watch::channel(0);
        let server = tokio::spawn(accept(
            listener,
            tabs.clone(),
            sockets.clone(),
            generation.clone(),
        ))
        .abort_handle();
        Self {
            addr,
            tabs,
            sockets,
            generation,
            server,
        }
    }

    /// The browser WebSocket URL, for `OKYRA_CONNECT` or `LaunchOptions`.
    pub fn url(&self) -> String {
        format!("ws://{}/devtools/browser/fake", self.addr)
    }

    /// How many sockets okyra has opened to this browser so far.
    pub fn sockets(&self) -> usize {
        self.sockets.load(Ordering::SeqCst)
    }

    /// Gives the next command with `method` this fault.
    pub fn fault_on(&self, method: &str, fault: Fault) {
        self.tabs.lock().unwrap().fault = Some((method.to_owned(), fault));
    }

    /// Closes every socket now; tabs stay open, as in a browser that only
    /// dropped its debugging connection.
    pub fn drop_sockets(&self) {
        self.generation.send_modify(|g| *g += 1);
    }

    /// The URL of every open tab.
    pub fn tabs(&self) -> Vec<String> {
        let tabs = self.tabs.lock().unwrap();
        tabs.open.iter().map(|(_, url)| url.clone()).collect()
    }

    /// Closes every tab, as a browser restart does.
    pub fn close_tabs(&self) {
        self.tabs.lock().unwrap().open.clear();
    }
}

impl Drop for FakeBrowser {
    fn drop(&mut self) {
        self.server.abort();
        self.drop_sockets();
    }
}

async fn accept(
    listener: TcpListener,
    tabs: Arc<Mutex<Tabs>>,
    sockets: Arc<AtomicUsize>,
    generation: watch::Sender<u64>,
) {
    while let Ok((stream, _)) = listener.accept().await {
        sockets.fetch_add(1, Ordering::SeqCst);
        let tabs = tabs.clone();
        let mut closing = generation.subscribe();
        tokio::spawn(async move {
            let Ok(socket) = tokio_tungstenite::accept_async(stream).await else {
                return;
            };
            let (mut sink, mut stream) = socket.split();
            let mut stalled = false;
            loop {
                let frame = tokio::select! {
                    frame = stream.next() => frame,
                    _ = closing.changed() => return,
                };
                let Some(Ok(Message::Text(text))) = frame else {
                    return;
                };
                let Ok(command) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let fault = {
                    let mut tabs = tabs.lock().unwrap();
                    match &tabs.fault {
                        Some((method, _)) if command["method"] == method.as_str() => {
                            tabs.fault.take().map(|(_, f)| f)
                        }
                        _ => None,
                    }
                };
                match fault {
                    // Dropping both halves closes the TCP stream with no reply.
                    Some(Fault::Drop) => return,
                    Some(Fault::Stall) => stalled = true,
                    Some(Fault::Ignore) => continue,
                    Some(Fault::Fail) | None => {}
                }
                if stalled {
                    continue;
                }
                let answered = if fault == Some(Fault::Fail) {
                    Err("injected failure".to_owned())
                } else {
                    answer(&tabs, &command)
                };
                let mut reply = match answered {
                    Ok(result) => json!({ "id": command["id"], "result": result }),
                    Err(message) => json!({
                        "id": command["id"],
                        "error": { "code": -32000, "message": message },
                    }),
                };
                if let Some(session) = command.get("sessionId") {
                    reply["sessionId"] = session.clone();
                }
                if sink.send(Message::text(reply.to_string())).await.is_err() {
                    return;
                }
            }
        });
    }
}

/// The result for `command`, or the message of a CDP error.
fn answer(tabs: &Mutex<Tabs>, command: &Value) -> Result<Value, String> {
    let params = &command["params"];
    let mut tabs = tabs.lock().unwrap();
    Ok(match command["method"].as_str().unwrap_or_default() {
        "Browser.getVersion" => json!({
            "product": "FakeBrowser/1.0",
            "userAgent": "Mozilla/5.0 Chrome/1.0",
        }),
        "Target.getTargets" => {
            let mut infos = vec![json!({
                "targetId": "worker",
                "type": "service_worker",
                "url": WORKER_URL,
            })];
            infos.extend(
                tabs.open
                    .iter()
                    .map(|(id, url)| json!({ "targetId": id, "type": "page", "url": url })),
            );
            json!({ "targetInfos": infos })
        }
        "Target.createTarget" => {
            let id = new_tab(&mut tabs, "about:blank");
            json!({ "targetId": id })
        }
        "Target.attachToTarget" => {
            let target = params["targetId"].as_str().unwrap_or_default();
            if target != "worker" && !tabs.open.iter().any(|(id, _)| id == target) {
                return Err(format!("No target with given id found: {target}"));
            }
            json!({ "sessionId": format!("session-{target}") })
        }
        "Target.closeTarget" => {
            let target = params["targetId"].as_str().unwrap_or_default();
            if !tabs.open.iter().any(|(id, _)| id == target) {
                return Err(format!("No target with given id found: {target}"));
            }
            tabs.open.retain(|(id, _)| id != target);
            json!({ "success": true })
        }
        // okyra runs its own scripts in an isolated world.
        "Page.createIsolatedWorld" => json!({ "executionContextId": 1 }),
        "Runtime.evaluate" => {
            let expression = params["expression"].as_str().unwrap_or_default();
            // The engine asks the extension's worker to open a marked tab.
            if expression.starts_with("chrome.tabs.create")
                && let Some(start) = expression.find("about:blank#okyra")
            {
                let mark: String = expression[start..]
                    .chars()
                    .take_while(|c| *c != '"')
                    .collect();
                new_tab(&mut tabs, &mark);
                return Ok(json!({ "result": { "type": "number", "value": tabs.next } }));
            }
            json!({ "result": { "type": "string", "value": "ok" } })
        }
        _ => json!({}),
    })
}

fn new_tab(tabs: &mut Tabs, url: &str) -> String {
    tabs.next += 1;
    let id = format!("tab-{}", tabs.next);
    tabs.open.push((id.clone(), url.to_owned()));
    id
}
