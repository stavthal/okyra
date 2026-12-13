//! Chrome DevTools Protocol client.
//!
//! Owns one long lived WebSocket to Chromium and matches replies to commands
//! by id. Events arrive on a broadcast channel so many listeners can watch
//! the same stream without polling. The socket goes to the browser's own
//! remote debugging port, or comes from the okyra extension (see `relay`).

mod connection;
mod error;
#[cfg(any(test, feature = "fake-browser"))]
pub mod fake_browser;
mod launch;
pub mod relay;

pub use connection::{Connection, DEFAULT_CALL_TIMEOUT, Event};
pub use error::{Error, Result};
pub use launch::{Browser, LaunchOptions, find_chromium};
