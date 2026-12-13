use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;

use crate::relay::RelayLimits;
use crate::{Error, Result};

/// Events kept for slow listeners before they lag.
pub(crate) const EVENT_BUFFER: usize = 4096;

/// How long a call waits for its reply unless the caller sets another
/// deadline. Long enough for a slow page or an awaited promise, short
/// enough that a dead socket or a tab stuck on a dialog fails the call.
pub const DEFAULT_CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// A CDP event, such as `Page.loadEventFired`.
#[derive(Debug, Clone)]
pub struct Event {
    pub method: String,
    pub params: Value,
    /// Set when the event belongs to an attached target (a tab).
    pub session_id: Option<String>,
}

/// Raw incoming message. Replies carry `id`; events carry `method`.
#[derive(Deserialize)]
struct Incoming {
    id: Option<u64>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
    result: Option<Value>,
    error: Option<ProtocolError>,
    #[serde(rename = "sessionId")]
    session_id: Option<String>,
}

#[derive(Deserialize)]
struct ProtocolError {
    code: i64,
    message: String,
}

type Reply = std::result::Result<Value, ProtocolError>;
/// Calls waiting for a reply on one socket. `None` once the socket is gone,
/// so a call made after that fails at once instead of waiting forever.
type Pending = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<Reply>>>>>;

/// One open WebSocket: a writer task sends what is queued here, and the
/// reader hands replies to the calls in `pending`.
pub(crate) struct Link {
    outgoing: mpsc::UnboundedSender<Message>,
    pending: Pending,
}

impl Link {
    /// Splits the socket. A task writes queued frames; the returned future
    /// reads replies and events until the socket closes or, with `silence`,
    /// says nothing for that long. The link closes when the future ends.
    pub(crate) fn open<S>(
        socket: WebSocketStream<S>,
        events: broadcast::Sender<Event>,
        silence: Option<Duration>,
    ) -> (Arc<Self>, impl Future<Output = ()> + Send + 'static)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (mut sink, mut stream) = socket.split();
        let (outgoing, mut queue) = mpsc::unbounded_channel::<Message>();
        tokio::spawn(async move {
            while let Some(frame) = queue.recv().await {
                let last = frame.is_close();
                if sink.send(frame).await.is_err() || last {
                    break;
                }
            }
        });

        let link = Arc::new(Self {
            outgoing,
            pending: Arc::new(Mutex::new(Some(HashMap::new()))),
        });
        let pending = link.pending.clone();
        let reading = async move {
            loop {
                let next = match silence {
                    Some(limit) => match tokio::time::timeout(limit, stream.next()).await {
                        Ok(next) => next,
                        Err(_) => break,
                    },
                    None => stream.next().await,
                };
                let Some(Ok(frame)) = next else { break };
                let Message::Text(text) = frame else { continue };
                // The extension's keepalive has neither id nor method, so
                // it falls through to the last arm.
                let Ok(msg) = serde_json::from_str::<Incoming>(&text) else {
                    continue;
                };
                match (msg.id, msg.method) {
                    (Some(id), _) => {
                        let reply = match msg.error {
                            Some(err) => Err(err),
                            None => Ok(msg.result.unwrap_or(Value::Null)),
                        };
                        let waiter = pending.lock().unwrap().as_mut().and_then(|p| p.remove(&id));
                        if let Some(tx) = waiter {
                            let _ = tx.send(reply);
                        }
                    }
                    (None, Some(method)) => {
                        let _ = events.send(Event {
                            method,
                            params: msg.params,
                            session_id: msg.session_id,
                        });
                    }
                    (None, None) => {}
                }
            }
            // Socket gone: dropping the senders wakes every waiting call with Closed.
            pending.lock().unwrap().take();
        };
        (link, reading)
    }

    pub(crate) fn is_open(&self) -> bool {
        self.pending.lock().unwrap().is_some()
    }

    /// Fails every waiting call and closes the socket with `frame`.
    pub(crate) fn close(&self, frame: Option<CloseFrame>) {
        self.pending.lock().unwrap().take();
        let _ = self.outgoing.send(Message::Close(frame));
    }
}

/// One WebSocket to the browser, shared by every caller.
///
/// A writer task owns the sink and a reader task owns the stream, so `call`
/// only queues a frame and awaits its reply. Many calls can be in flight.
/// Through the okyra extension's relay the socket can change: the extension
/// reconnects, and calls made while it is away wait for it, within limits.
#[derive(Clone)]
pub struct Connection {
    next_id: Arc<AtomicU64>,
    /// The socket in use. It never changes for a browser okyra started or
    /// attached to; the relay sets it each time the extension connects.
    link: watch::Receiver<Option<Arc<Link>>>,
    events: broadcast::Sender<Event>,
    /// Set for the relay, whose far end can go away without closing.
    relay: Option<RelayLimits>,
    /// How long `call` waits for a reply once the frame is sent.
    deadline: Duration,
}

impl Connection {
    pub async fn connect(ws_url: &str) -> Result<Self> {
        let (socket, _) = tokio_tungstenite::connect_async(ws_url).await?;
        let (events, _) = broadcast::channel(EVENT_BUFFER);
        let (link, reading) = Link::open(socket, events.clone(), None);
        tokio::spawn(reading);
        let (_, link) = watch::channel(Some(link));
        Ok(Self::new(link, events, None))
    }

    pub(crate) fn new(
        link: watch::Receiver<Option<Arc<Link>>>,
        events: broadcast::Sender<Event>,
        relay: Option<RelayLimits>,
    ) -> Self {
        Self {
            next_id: Arc::new(AtomicU64::new(1)),
            link,
            events,
            relay,
            deadline: DEFAULT_CALL_TIMEOUT,
        }
    }

    /// The same connection with another reply deadline for every call.
    pub fn with_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    /// True while the socket in use is open. A socket that went quiet
    /// without closing still counts as open until a call times out on it
    /// and `close` is called; `check` finds that out.
    pub fn is_alive(&self) -> bool {
        self.link.borrow().as_ref().is_some_and(|l| l.is_open())
    }

    /// Closes the socket in use, which fails every call waiting on it and
    /// makes `is_alive` false. The relay waits for the extension again.
    pub fn close(&self) {
        if let Some(link) = self.link.borrow().as_ref() {
            link.close(None);
        }
    }

    /// One real round trip to the browser, `Browser.getVersion`, within
    /// `within` all told (waiting for the extension included).
    pub async fn check(&self, within: Duration) -> Result<Duration> {
        let started = std::time::Instant::now();
        let probe = self.send("Browser.getVersion", json!({}), None, within);
        match tokio::time::timeout(within, probe).await {
            Ok(Ok(_)) => Ok(started.elapsed()),
            Ok(Err(err)) => Err(err),
            Err(_) => Err(Error::CallTimeout {
                method: "Browser.getVersion".to_owned(),
                after: within,
            }),
        }
    }

    /// True when the okyra extension relays this connection. It opens tabs
    /// in its own profile and files them in tab groups, so callers open tabs
    /// with `Target.createTarget` alone.
    pub fn is_relay(&self) -> bool {
        self.relay.is_some()
    }

    /// Sends a browser level command and waits for its reply.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.send(method, params, None, self.deadline).await
    }

    /// Sends a command to an attached target, identified by its session id.
    pub async fn call_session(
        &self,
        session_id: &str,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        self.send(method, params, Some(session_id), self.deadline)
            .await
    }

    /// Subscribes to every event from now on.
    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    async fn send(
        &self,
        method: &str,
        params: Value,
        session_id: Option<&str>,
        deadline: Duration,
    ) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut frame = json!({ "id": id, "method": method, "params": params });
        if let Some(session_id) = session_id {
            frame["sessionId"] = json!(session_id);
        }

        let link = self.open_link().await?;
        let (tx, rx) = oneshot::channel();
        match link.pending.lock().unwrap().as_mut() {
            Some(pending) => pending.insert(id, tx),
            None => return Err(Error::Closed),
        };
        if link
            .outgoing
            .send(Message::text(frame.to_string()))
            .is_err()
        {
            if let Some(pending) = link.pending.lock().unwrap().as_mut() {
                pending.remove(&id);
            }
            return Err(Error::Closed);
        }

        // Every call has a deadline: a socket that went quiet without
        // closing (a sleeping laptop, a stuck browser) or a tab stuck on a
        // JavaScript dialog would otherwise hold the caller forever. Through
        // the relay a dead extension is also caught by its keepalive: after
        // `silence` without a word the relay closes the link, which fails
        // every call still waiting on it at once.
        match tokio::time::timeout(deadline, rx).await {
            Ok(Ok(Ok(result))) => Ok(result),
            Ok(Ok(Err(err))) => Err(Error::Protocol {
                method: method.to_owned(),
                code: err.code,
                message: err.message,
            }),
            Ok(Err(_)) if self.is_relay() => Err(Error::ExtensionGone),
            Ok(Err(_)) => Err(Error::Closed),
            Err(_) => {
                if let Some(pending) = link.pending.lock().unwrap().as_mut() {
                    pending.remove(&id);
                }
                Err(Error::CallTimeout {
                    method: method.to_owned(),
                    after: deadline,
                })
            }
        }
    }

    /// The socket to send on. Through the relay, waits for the extension to
    /// connect, but not forever.
    async fn open_link(&self) -> Result<Arc<Link>> {
        let Some(limits) = self.relay else {
            return self.link.borrow().clone().ok_or(Error::Closed);
        };
        let mut link = self.link.clone();
        let connected = async {
            link.wait_for(|l| l.as_ref().is_some_and(|l| l.is_open()))
                .await
                .map(|l| l.clone())
        };
        match tokio::time::timeout(limits.connect, connected).await {
            Ok(Ok(Some(link))) => Ok(link),
            Ok(Ok(None) | Err(_)) => Err(Error::Closed),
            Err(_) => Err(Error::NoExtension(limits.connect)),
        }
    }
}
