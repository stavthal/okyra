//! The okyra extension relay, for `OKYRA_CONNECT=extension`.
//!
//! The daemon listens on 127.0.0.1 and the okyra extension connects to it.
//! The extension runs CDP through `chrome.debugger`, so the browser needs no
//! remote debugging port and shows no Allow prompt; it shows its "started
//! debugging this browser" bar instead.
//!
//! The extension can come and go (its service worker restarts, the browser
//! quits), so the relay keeps one [`Connection`] and swaps its socket. One
//! extension is relayed at a time: the first one in keeps the place.
//!
//! Both ends prove they know the shared token before any CDP flows, so a web
//! page cannot use the relay, and the extension never obeys a program that
//! took the port while okyra was away:
//!
//! ```text
//! extension -> daemon  {"okyra":"hello","version":1,"nonce":E}
//! daemon -> extension  {"okyra":"challenge","nonce":D,"proof":H(okyra-daemon),"instance":I}
//! extension -> daemon  {"okyra":"proof","proof":H(okyra-extension)}
//! daemon -> extension  {"okyra":"ready"}
//! ```
//!
//! `H(role)` is HMAC-SHA256 keyed with the token over `role\nE\nD`, in hex.
//! `I` names this daemon, so after a reconnect the extension knows whether
//! its debugger sessions still belong to someone. Then CDP flows as with a
//! browser, plus `{"okyra":"ping"}` from the extension every 15 s.

use std::io::Write as _;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, watch};
use tokio::task::{AbortHandle, JoinSet};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::{Message, Utf8Bytes};

use crate::connection::{EVENT_BUFFER, Link};
use crate::{Connection, Error, Event, Result};

#[cfg(any(test, feature = "fake-extension"))]
pub mod fake;

/// The port the extension tries unless its options page says otherwise.
pub const DEFAULT_PORT: u16 = 47_823;
const PROTOCOL_VERSION: u64 = 1;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const DAEMON: &str = "okyra-daemon";
const EXTENSION: &str = "okyra-extension";

/// How long relayed calls wait on the extension.
#[derive(Debug, Clone, Copy)]
pub struct RelayLimits {
    /// A call waits this long for the extension to connect. The extension
    /// retries every 2 s, and its alarm wakes a stopped worker every 30 s.
    pub connect: Duration,
    /// The extension sends a keepalive every 15 s; a socket silent for this
    /// long is dead, so the relay closes it, the calls waiting on it fail,
    /// and the extension may reconnect.
    pub silence: Duration,
}

impl Default for RelayLimits {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(35),
            silence: Duration::from_secs(45),
        }
    }
}

/// Why the relay turned an extension away. Sent as the WebSocket close
/// code, so the extension can tell its user what to fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    Protocol = 4000,
    BadToken = 4001,
    Busy = 4002,
    Version = 4003,
}

impl Refusal {
    fn frame(self) -> CloseFrame {
        let reason = match self {
            Self::Protocol => "not an okyra extension",
            Self::BadToken => "wrong token; paste the one okyra extension-token prints",
            Self::Busy => "another browser profile is connected to okyra",
            Self::Version => "update the okyra extension",
        };
        CloseFrame {
            code: (self as u16).into(),
            reason: Utf8Bytes::from_static(reason),
        }
    }
}

/// The listening relay. Dropping it stops listening and drops the extension.
pub struct Relay {
    pub connection: Connection,
    pub addr: SocketAddr,
    server: AbortHandle,
}

impl Relay {
    /// Listens on 127.0.0.1 only; port 0 picks a free one (see `addr`).
    pub async fn listen(port: u16, token: String, limits: RelayLimits) -> Result<Self> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let relay_error = |source| Error::Relay { addr, source };
        let listener = TcpListener::bind(addr).await.map_err(relay_error)?;
        let addr = listener.local_addr().map_err(relay_error)?;
        let (current, link) = watch::channel(None);
        let (events, _) = broadcast::channel(EVENT_BUFFER);
        let connection = Connection::new(link, events.clone(), Some(limits));
        let shared = Arc::new(Shared {
            token,
            instance: random_hex(16),
            current,
            events,
            limits,
        });
        let server = tokio::spawn(serve(listener, shared)).abort_handle();
        Ok(Self {
            connection,
            addr,
            server,
        })
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.server.abort();
    }
}

struct Shared {
    token: String,
    /// Names this relay to the extension; new for every daemon.
    instance: String,
    /// The extension's socket while one is connected.
    current: watch::Sender<Option<Arc<Link>>>,
    events: broadcast::Sender<Event>,
    limits: RelayLimits,
}

impl Shared {
    fn taken(&self) -> bool {
        self.current.borrow().as_ref().is_some_and(|l| l.is_open())
    }
}

/// Accepts sockets until the relay is dropped, which aborts this task and,
/// with the set, every socket it serves.
async fn serve(listener: TcpListener, shared: Arc<Shared>) {
    let mut sockets = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    sockets.spawn(relay_extension(stream, shared.clone()));
                }
                // Out of file descriptors, say; do not spin.
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            },
            Some(_) = sockets.join_next() => {}
        }
    }
}

/// Closes the link when the task serving it ends or is aborted, so no call
/// waits on a socket nobody reads.
struct CloseOnDrop(Arc<Link>);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        self.0.close(None);
    }
}

async fn relay_extension(stream: TcpStream, shared: Arc<Shared>) {
    let Ok(mut socket) = tokio_tungstenite::accept_hdr_async(stream, check_origin).await else {
        return;
    };
    let checked = tokio::time::timeout(HANDSHAKE_TIMEOUT, handshake(&mut socket, &shared))
        .await
        .unwrap_or(Err(Refusal::Protocol));
    if let Err(refusal) = checked {
        eprintln!(
            "okyra relay: refused an extension: {}",
            refusal.frame().reason
        );
        let _ = socket.close(Some(refusal.frame())).await;
        return;
    }
    let (link, reading) = Link::open(socket, shared.events.clone(), Some(shared.limits.silence));
    let guard = CloseOnDrop(link.clone());
    // Checked again: another extension may have got in during the handshake.
    let placed = shared.current.send_if_modified(|slot| {
        let free = !slot.as_ref().is_some_and(|l| l.is_open());
        if free {
            *slot = Some(link.clone());
        }
        free
    });
    if !placed {
        link.close(Some(Refusal::Busy.frame()));
        return;
    }
    eprintln!("okyra relay: extension connected");
    reading.await;
    drop(guard);
    shared.current.send_if_modified(|slot| {
        let ours = slot.as_ref().is_some_and(|l| Arc::ptr_eq(l, &link));
        if ours {
            *slot = None;
        }
        ours
    });
    eprintln!("okyra relay: extension disconnected");
}

/// Web pages may open sockets to 127.0.0.1 too. They cannot pass the
/// handshake, and this turns them away before it.
#[allow(clippy::result_large_err)]
fn check_origin(
    request: &Request,
    response: Response,
) -> std::result::Result<Response, ErrorResponse> {
    let origin = request
        .headers()
        .get("origin")
        .and_then(|o| o.to_str().ok());
    match origin {
        Some(origin) if !origin.starts_with("chrome-extension://") => {
            let mut refused = ErrorResponse::new(Some("only the okyra extension".into()));
            *refused.status_mut() = http::StatusCode::FORBIDDEN;
            Err(refused)
        }
        _ => Ok(response),
    }
}

async fn handshake<S>(
    socket: &mut WebSocketStream<S>,
    shared: &Shared,
) -> std::result::Result<(), Refusal>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let hello = receive(socket).await?;
    if hello["okyra"] != "hello" {
        return Err(Refusal::Protocol);
    }
    if hello["version"] != PROTOCOL_VERSION {
        return Err(Refusal::Version);
    }
    let theirs = hello["nonce"]
        .as_str()
        .filter(|n| is_nonce(n))
        .ok_or(Refusal::Protocol)?;
    let ours = random_hex(32);
    let challenge = json!({
        "okyra": "challenge",
        "nonce": ours,
        "proof": proof(&shared.token, DAEMON, theirs, &ours),
        "instance": shared.instance,
    });
    send(socket, challenge).await?;
    let reply = receive(socket).await?;
    let given = reply["proof"].as_str().unwrap_or_default();
    if reply["okyra"] != "proof" || !proof_matches(&shared.token, EXTENSION, theirs, &ours, given) {
        return Err(Refusal::BadToken);
    }
    if shared.taken() {
        return Err(Refusal::Busy);
    }
    send(socket, json!({ "okyra": "ready" })).await
}

async fn receive<S>(socket: &mut WebSocketStream<S>) -> std::result::Result<Value, Refusal>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => {
                return serde_json::from_str(&text).map_err(|_| Refusal::Protocol);
            }
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            _ => return Err(Refusal::Protocol),
        }
    }
}

async fn send<S>(
    socket: &mut WebSocketStream<S>,
    message: Value,
) -> std::result::Result<(), Refusal>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    socket
        .send(Message::text(message.to_string()))
        .await
        .map_err(|_| Refusal::Protocol)
}

fn is_nonce(nonce: &str) -> bool {
    (32..=128).contains(&nonce.len()) && nonce.bytes().all(|b| b.is_ascii_hexdigit())
}

fn mac(token: &str, role: &str, extension_nonce: &str, daemon_nonce: &str) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(token.as_bytes()).expect("HMAC takes any key");
    mac.update(format!("{role}\n{extension_nonce}\n{daemon_nonce}").as_bytes());
    mac
}

/// What one side sends to show it knows the token.
fn proof(token: &str, role: &str, extension_nonce: &str, daemon_nonce: &str) -> String {
    hex(&mac(token, role, extension_nonce, daemon_nonce)
        .finalize()
        .into_bytes())
}

/// Compares in constant time, so timing tells nothing about the token.
fn proof_matches(
    token: &str,
    role: &str,
    extension_nonce: &str,
    daemon_nonce: &str,
    given: &str,
) -> bool {
    unhex(given).is_some_and(|bytes| {
        mac(token, role, extension_nonce, daemon_nonce)
            .verify_slice(&bytes)
            .is_ok()
    })
}

fn random_hex(len: usize) -> String {
    let mut bytes = vec![0; len];
    getrandom::getrandom(&mut bytes).expect("the system gives random bytes");
    hex(&bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

/// The relay port an `OKYRA_CONNECT` value names: `extension` is the default
/// port, `extension:9333` that one. None for every other target.
pub fn port(target: &str) -> Result<Option<u16>> {
    match target.strip_prefix("extension") {
        Some("") => Ok(Some(DEFAULT_PORT)),
        Some(rest) => match rest.strip_prefix(':').map(str::parse) {
            Some(Ok(port)) => Ok(Some(port)),
            _ => Err(Error::BadTarget(target.to_owned())),
        },
        None => Ok(None),
    }
}

/// `$XDG_CONFIG_HOME/okyra/extension-token`, else
/// `~/.config/okyra/extension-token`, next to the licence.
pub fn token_path() -> std::io::Result<PathBuf> {
    let base = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(".config"))
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "HOME is not set"))?,
    };
    Ok(base.join("okyra").join("extension-token"))
}

/// The token in `path`, made on first use: 32 random bytes in hex, in a
/// file only this user can read. The same token serves every daemon, so it
/// is pasted into the extension once.
pub fn load_or_create_token(path: &Path) -> std::io::Result<String> {
    let read = |path: &Path| -> std::io::Result<String> {
        let token = std::fs::read_to_string(path)?.trim().to_owned();
        if token.is_empty() {
            return Err(std::io::Error::other(format!(
                "{} is empty; delete it to make a new token",
                path.display()
            )));
        }
        Ok(token)
    };
    match read(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        found => return found,
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(path) {
        Ok(mut file) => {
            let token = random_hex(32);
            file.write_all(token.as_bytes())?;
            Ok(token)
        }
        // Another okyra made it first; use theirs.
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => read(path),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeExtension;
    use super::*;

    const TOKEN: &str = "okyra-test-token";

    /// The same vectors are in extension/test/relay.test.mjs, so the two
    /// sides cannot drift apart. Made with Python's hmac module.
    #[test]
    fn proofs_match_the_shared_vectors() {
        let (extension, daemon) = ("a".repeat(64), "b".repeat(64));
        assert_eq!(
            proof(TOKEN, DAEMON, &extension, &daemon),
            "822d380c9eb3a22caafa0ee67b04d3525a56d7885429167a917032a5fdb1395b"
        );
        assert_eq!(
            proof(TOKEN, EXTENSION, &extension, &daemon),
            "07380a4c3d26ec02820c5e335ef6bc4f8c9ca72f3e1937bbb4b03f16b8ea95e7"
        );
        let good = proof(TOKEN, EXTENSION, &extension, &daemon);
        assert!(proof_matches(TOKEN, EXTENSION, &extension, &daemon, &good));
        assert!(!proof_matches(
            "other", EXTENSION, &extension, &daemon, &good
        ));
        assert!(!proof_matches(TOKEN, DAEMON, &extension, &daemon, &good));
        assert!(!proof_matches(TOKEN, EXTENSION, &extension, &daemon, "zz"));
    }

    #[test]
    fn connect_values_name_the_relay_port() {
        assert_eq!(port("extension").unwrap(), Some(DEFAULT_PORT));
        assert_eq!(port("extension:9333").unwrap(), Some(9333));
        assert!(matches!(port("extension:x"), Err(Error::BadTarget(_))));
        assert!(matches!(port("extensions"), Err(Error::BadTarget(_))));
        assert_eq!(port("brave").unwrap(), None);
        assert_eq!(port("ws://127.0.0.1:9222/x").unwrap(), None);
    }

    #[test]
    fn the_token_is_made_once_and_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("okyra/extension-token");
        let token = load_or_create_token(&path).unwrap();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(load_or_create_token(&path).unwrap(), token);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::write(&path, "\n").unwrap();
        assert!(
            load_or_create_token(&path).is_err(),
            "an empty file is not a token"
        );
    }

    fn quick() -> RelayLimits {
        RelayLimits {
            connect: Duration::from_millis(300),
            silence: Duration::from_millis(300),
        }
    }

    async fn relay(limits: RelayLimits) -> Relay {
        Relay::listen(0, TOKEN.to_owned(), limits).await.unwrap()
    }

    #[tokio::test]
    async fn calls_and_events_go_through_the_extension() {
        let relay = relay(RelayLimits::default()).await;
        let cdp = relay.connection.clone();
        assert!(cdp.is_relay());
        let mut ext = FakeExtension::connect(relay.addr, TOKEN).await.unwrap();
        let mut events = cdp.events();

        let call = tokio::spawn(async move {
            cdp.call_session("s1", "Page.enable", json!({ "x": 1 }))
                .await
        });
        let command = ext.command().await.unwrap();
        assert_eq!(command["method"], "Page.enable");
        assert_eq!(command["sessionId"], "s1");
        assert_eq!(command["params"], json!({ "x": 1 }));
        ext.reply(&command, json!({ "ok": true })).await;
        assert_eq!(call.await.unwrap().unwrap(), json!({ "ok": true }));

        ext.send(json!({ "okyra": "ping" })).await;
        ext.send(json!({ "method": "Page.loadEventFired", "params": { "timestamp": 1 }, "sessionId": "s1" }))
            .await;
        let event = events.recv().await.unwrap();
        assert_eq!(
            event.method, "Page.loadEventFired",
            "the keepalive is no event"
        );
        assert_eq!(event.session_id.as_deref(), Some("s1"));

        let failing = relay.connection.clone();
        let call = tokio::spawn(async move { failing.call("Nope.nope", json!({})).await });
        let command = ext.command().await.unwrap();
        ext.send(json!({ "id": command["id"], "error": { "code": -32601, "message": "no such method" } }))
            .await;
        let err = call.await.unwrap().unwrap_err();
        assert!(matches!(err, Error::Protocol { code: -32601, .. }), "{err}");
    }

    #[tokio::test]
    async fn a_wrong_token_and_a_web_page_are_turned_away() {
        let relay = relay(RelayLimits::default()).await;
        assert_eq!(
            FakeExtension::connect(relay.addr, "wrong").await.err(),
            Some(fake::Refused::DaemonProof),
            "the extension must not trust a daemon that does not know its token"
        );
        assert_eq!(
            FakeExtension::connect_lying(relay.addr, "wrong")
                .await
                .err(),
            Some(fake::Refused::Closed(4001))
        );
        assert_eq!(
            FakeExtension::connect_from(relay.addr, TOKEN, "https://example.com")
                .await
                .err(),
            Some(fake::Refused::Handshake)
        );
    }

    #[tokio::test]
    async fn the_first_extension_keeps_its_place() {
        let relay = relay(RelayLimits::default()).await;
        let _first = FakeExtension::connect(relay.addr, TOKEN).await.unwrap();
        assert_eq!(
            FakeExtension::connect(relay.addr, TOKEN).await.err(),
            Some(fake::Refused::Closed(4002))
        );
    }

    #[tokio::test]
    async fn calls_fail_clearly_without_the_extension() {
        let relay = relay(quick()).await;
        let err = relay
            .connection
            .call("Browser.getVersion", json!({}))
            .await
            .unwrap_err();
        assert!(matches!(err, Error::NoExtension(_)), "{err}");
        assert!(err.to_string().contains("did not connect"), "{err}");

        // Connected but silent, as a hung browser: the keepalive is missed,
        // so the call fails instead of hanging.
        let mut ext = FakeExtension::connect(relay.addr, TOKEN).await.unwrap();
        let cdp = relay.connection.clone();
        let call = tokio::spawn(async move { cdp.call("Browser.getVersion", json!({})).await });
        ext.command().await.unwrap();
        let err = call.await.unwrap().unwrap_err();
        assert!(matches!(err, Error::ExtensionGone), "{err}");
    }

    #[tokio::test]
    async fn a_slow_reply_from_a_live_extension_is_fine() {
        let relay = relay(quick()).await;
        let mut ext = FakeExtension::connect(relay.addr, TOKEN).await.unwrap();
        let cdp = relay.connection.clone();
        let call = tokio::spawn(async move {
            cdp.call_session("s1", "Runtime.evaluate", json!({ "awaitPromise": true }))
                .await
        });
        let command = ext.command().await.unwrap();
        // Three times the silence limit, with keepalives in between.
        for _ in 0..9 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            ext.send(json!({ "okyra": "ping" })).await;
        }
        ext.reply(&command, json!({ "result": { "value": 1 } }))
            .await;
        assert_eq!(call.await.unwrap().unwrap()["result"]["value"], 1);
    }

    #[tokio::test]
    async fn the_extension_can_reconnect_without_a_restart() {
        let relay = relay(RelayLimits {
            connect: Duration::from_secs(5),
            silence: Duration::from_secs(5),
        })
        .await;
        let first = FakeExtension::connect(relay.addr, TOKEN).await.unwrap();
        let instance = first.instance.clone();

        // A call in flight when the extension goes fails at once.
        let cdp = relay.connection.clone();
        let call = tokio::spawn(async move { cdp.call("Browser.getVersion", json!({})).await });
        let mut first = first;
        first.command().await.unwrap();
        first.close().await;
        assert!(matches!(call.await.unwrap(), Err(Error::ExtensionGone)));

        // A call made while it is away waits for it to come back.
        let cdp = relay.connection.clone();
        let call = tokio::spawn(async move { cdp.call("Browser.getVersion", json!({})).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let mut second = FakeExtension::connect(relay.addr, TOKEN).await.unwrap();
        assert_eq!(second.instance, instance, "same daemon, same instance");
        let command = second.command().await.unwrap();
        second.reply(&command, json!({ "product": "Fake/1" })).await;
        assert_eq!(call.await.unwrap().unwrap()["product"], "Fake/1");
    }

    #[tokio::test]
    async fn a_silent_extension_is_dropped() {
        let relay = relay(quick()).await;
        let mut silent = FakeExtension::connect(relay.addr, TOKEN).await.unwrap();
        assert!(
            silent.command().await.is_none(),
            "the relay closes a silent socket"
        );
        // Its place is free again.
        FakeExtension::connect(relay.addr, TOKEN).await.unwrap();
    }
}
