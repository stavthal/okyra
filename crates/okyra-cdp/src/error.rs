use std::io;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no Chromium found; set OKYRA_CHROME to a Chromium based browser binary")]
    NoChromium,
    #[error("failed to start the browser: {0}")]
    Launch(#[source] io::Error),
    #[error("browser exited before printing its DevTools address")]
    NoDevToolsUrl,
    #[error("browser exited before printing its DevTools address; it said: {0}")]
    Exited(String),
    #[error(
        "the browser could not start its sandbox, which is usual in containers and as root; \
         set OKYRA_NO_SANDBOX=1 if the container is your isolation boundary"
    )]
    NoSandbox,
    #[error(
        "{} is missing or empty; turn on remote debugging in the browser at \
         chrome://inspect/#remote-debugging (brave://inspect in Brave)",
        .0.display()
    )]
    NotDebuggable(std::path::PathBuf),
    #[error(
        "the browser did not accept the connection within {0:?}; click Allow on its \
         remote debugging prompt, then retry"
    )]
    NotAllowed(std::time::Duration),
    #[error("websocket: {0}")]
    WebSocket(#[from] tokio_tungstenite::tungstenite::Error),
    #[error("bad CDP message: {0}")]
    Json(#[from] serde_json::Error),
    #[error("CDP error {code} on {method}: {message}")]
    Protocol {
        method: String,
        code: i64,
        message: String,
    },
    #[error("connection to the browser closed; okyra reattaches on the next call")]
    Closed,
    #[error(
        "the browser sent no reply to {method} within {after:?}; the tab may show a \
         dialog, or the link to the browser is dead (okyra checks it and reattaches)"
    )]
    CallTimeout {
        method: String,
        after: std::time::Duration,
    },
    #[error("timed out after {0:?}")]
    Timeout(std::time::Duration),
    #[error("bad OKYRA_CONNECT {0:?}: write extension, or extension:<port>")]
    BadTarget(String),
    #[error("okyra extension token: {0}")]
    Token(#[source] io::Error),
    #[error("cannot listen on {addr} for the okyra extension: {source}")]
    Relay {
        addr: std::net::SocketAddr,
        #[source]
        source: io::Error,
    },
    #[error(
        "the okyra extension did not connect within {0:?}; open the browser profile that has \
         it and check its options page says connected (README: Attach without prompts)"
    )]
    NoExtension(std::time::Duration),
    #[error(
        "the okyra extension disconnected or stopped answering; the next call waits for it \
         to come back"
    )]
    ExtensionGone,
}

impl Error {
    /// True when the link to the browser failed under a call: the socket
    /// closed, the extension left, or no reply came in time. A new link may
    /// make the same call work.
    pub fn is_link_failure(&self) -> bool {
        matches!(
            self,
            Self::Closed | Self::ExtensionGone | Self::CallTimeout { .. }
        )
    }
}
