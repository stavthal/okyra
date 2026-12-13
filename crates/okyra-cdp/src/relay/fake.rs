//! A stand in for the okyra extension, for tests: it connects to a relay,
//! runs the handshake as `extension/background.js` does, and answers CDP
//! commands however the test says.

use std::net::SocketAddr;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Message, http};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use super::{DAEMON, EXTENSION, PROTOCOL_VERSION, proof, proof_matches, random_hex};

/// Why the relay did not let the fake extension in.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The relay closed the socket with this code (4001 wrong token, 4002 busy).
    Closed(u16),
    /// The daemon's proof was wrong, so a real extension would leave.
    DaemonProof,
    /// No WebSocket: nothing listens, or the relay refused the upgrade.
    Handshake,
}

pub struct FakeExtension {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    /// The daemon instance the relay named in its challenge.
    pub instance: String,
}

impl FakeExtension {
    /// Connects as the okyra extension: checks the daemon knows `token`
    /// before proving it knows it too.
    pub async fn connect(addr: SocketAddr, token: &str) -> Result<Self, Refused> {
        Self::run(addr, token, "chrome-extension://okyra-fake", true).await
    }

    /// Like `connect`, from a page with this origin.
    pub async fn connect_from(
        addr: SocketAddr,
        token: &str,
        origin: &str,
    ) -> Result<Self, Refused> {
        Self::run(addr, token, origin, true).await
    }

    /// Answers the challenge without checking the daemon's proof, to see
    /// the relay refuse a wrong token itself.
    pub async fn connect_lying(addr: SocketAddr, token: &str) -> Result<Self, Refused> {
        Self::run(addr, token, "chrome-extension://okyra-fake", false).await
    }

    async fn run(
        addr: SocketAddr,
        token: &str,
        origin: &str,
        check: bool,
    ) -> Result<Self, Refused> {
        let mut request = format!("ws://{addr}/okyra")
            .into_client_request()
            .map_err(|_| Refused::Handshake)?;
        let origin = http::HeaderValue::from_str(origin).map_err(|_| Refused::Handshake)?;
        request.headers_mut().insert("Origin", origin);
        let (socket, _) = tokio_tungstenite::connect_async(request)
            .await
            .map_err(|_| Refused::Handshake)?;
        let mut fake = Self {
            socket,
            instance: String::new(),
        };
        let nonce = random_hex(32);
        fake.send(json!({ "okyra": "hello", "version": PROTOCOL_VERSION, "nonce": nonce }))
            .await;
        let challenge = fake.handshake_message().await?;
        let theirs = challenge["nonce"].as_str().unwrap_or_default();
        let given = challenge["proof"].as_str().unwrap_or_default();
        if check && !proof_matches(token, DAEMON, &nonce, theirs, given) {
            return Err(Refused::DaemonProof);
        }
        fake.instance = challenge["instance"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let mine = proof(token, EXTENSION, &nonce, theirs);
        fake.send(json!({ "okyra": "proof", "proof": mine })).await;
        match fake.handshake_message().await? {
            ready if ready["okyra"] == "ready" => Ok(fake),
            _ => Err(Refused::Handshake),
        }
    }

    async fn handshake_message(&mut self) -> Result<Value, Refused> {
        loop {
            match self.socket.next().await {
                Some(Ok(Message::Text(text))) => {
                    return serde_json::from_str(&text).map_err(|_| Refused::Handshake);
                }
                Some(Ok(Message::Close(Some(frame)))) => {
                    return Err(Refused::Closed(frame.code.into()));
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return Err(Refused::Handshake),
            }
        }
    }

    /// The next CDP command okyra sent, or None once the relay closed.
    pub async fn command(&mut self) -> Option<Value> {
        loop {
            match self.socket.next().await? {
                Ok(Message::Text(text)) => return serde_json::from_str(&text).ok(),
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }

    pub async fn send(&mut self, message: Value) {
        let _ = self.socket.send(Message::text(message.to_string())).await;
    }

    pub async fn reply(&mut self, command: &Value, result: Value) {
        self.send(json!({ "id": command["id"], "result": result }))
            .await;
    }

    /// Answers every command with what `answer` returns, a result or a CDP
    /// error, then sends the events `answer` pushed, until the relay closes
    /// the socket.
    pub async fn serve(
        mut self,
        mut answer: impl FnMut(&Value, &mut Vec<Value>) -> Result<Value, Value>,
    ) {
        while let Some(command) = self.command().await {
            let mut events = Vec::new();
            match answer(&command, &mut events) {
                Ok(result) => self.reply(&command, result).await,
                Err(error) => {
                    self.send(json!({ "id": command["id"], "error": error }))
                        .await
                }
            }
            for event in events {
                self.send(event).await;
            }
        }
    }

    /// Leaves the way a stopped service worker does.
    pub async fn close(mut self) {
        let _ = self.socket.close(None).await;
    }
}
