//! Who controls a tab in the person's own browser: okyra (the agent) or
//! the person. The okyra extension sees the person's clicks, keys, scrolls
//! and typing in okyra's tabs and pauses okyra there (extension/control.js);
//! `Okyra.control` reads it. The tab comes back when the person is idle
//! for a while (8 s by default), clicks Give back, or Done on a handoff.
//!
//! An action that changes the page waits while the person has the tab,
//! then fails with `human_in_control` if they keep it. It cuts stuck runs
//! and wasted turns: an agent that fought the person for the mouse would
//! undo their work and have to redo its own.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{METHOD_NOT_FOUND, Page, STATUS_TIMEOUT};
use crate::{Error, Result};

/// The code that starts the error, and the extension's refusal of input.
pub(crate) const HUMAN_IN_CONTROL: &str = "human_in_control";
/// How long an action waits for the person by default. A little more than
/// the extension's 8 s idle time, so a short intervention just pauses it.
const DEFAULT_WAIT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(250);

/// `OKYRA_HUMAN_WAIT_MS`, else the default.
fn human_wait() -> Duration {
    std::env::var("OKYRA_HUMAN_WAIT_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map_or(DEFAULT_WAIT, Duration::from_millis)
}

fn agent() -> Value {
    json!({ "control": "agent" })
}

/// True when `control` (an `Okyra.control` reply) says the person has the tab.
pub(crate) fn is_human(control: &Value) -> bool {
    control["control"] == "human"
}

/// The extension's refusal of input to a tab the person took, as the same
/// error a wait that ran out gives.
pub(crate) fn from_refusal(err: Error) -> Error {
    match err {
        Error::Cdp(okyra_cdp::Error::Protocol { message, .. })
            if message.starts_with(HUMAN_IN_CONTROL) =>
        {
            Error::HumanInControl(
                "the person took the tab while okyra acted; wait, then check the page before you go on"
                    .to_owned(),
            )
        }
        other => other,
    }
}

impl Page {
    /// Who has the tab: `{"control": "agent"}`, or `{"control": "human",
    /// "idle_ms": .., "back_in_ms": ..}`. Always the agent outside
    /// extension mode, with an extension before 0.6.0, or one slow to answer.
    pub(super) async fn control(&self) -> Result<Value> {
        if !self.cdp.is_relay() {
            return Ok(agent());
        }
        let asked = self
            .cdp
            .call("Okyra.control", json!({ "targetId": self.target_id }));
        match tokio::time::timeout(STATUS_TIMEOUT, asked).await {
            Ok(Ok(reply)) if is_human(&reply) => Ok(reply),
            Ok(Ok(_)) => Ok(agent()),
            Ok(Err(okyra_cdp::Error::Protocol {
                code: METHOD_NOT_FOUND,
                ..
            }))
            | Err(_) => Ok(agent()),
            Ok(Err(err)) => Err(err.into()),
        }
    }

    /// Waits while the person has the tab; fails with `human_in_control`
    /// once they kept it past `OKYRA_HUMAN_WAIT_MS` (default 15 s).
    pub(super) async fn wait_for_control(&self) -> Result<()> {
        if !self.cdp.is_relay() {
            return Ok(());
        }
        let started = Instant::now();
        let limit = human_wait();
        loop {
            let control = self.control().await?;
            if !is_human(&control) {
                return Ok(());
            }
            if started.elapsed() >= limit {
                return Err(Error::HumanInControl(format!(
                    "the person is using this tab, so okyra is paused there (waited {} s). Do not \
                     retry at once: wait, or ask them to click Give back, then check the page",
                    limit.as_secs()
                )));
            }
            tokio::time::sleep(POLL).await;
        }
    }
}

/// The line a snapshot starts with while the person has the tab.
pub(crate) fn snapshot_note(control: &Value) -> String {
    let back = control["back_in_ms"]
        .as_u64()
        .unwrap_or_default()
        .div_ceil(1000);
    format!(
        "control human: the person is using this tab and okyra is paused; read, but wait before \
         you act (back after {back} s idle, or Give back)\n"
    )
}
