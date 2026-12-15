//! `handoff`: shows the person a message in the tab and waits until they
//! say they are done, the address matches, or an element appears. For sign
//! ins, 2FA and CAPTCHAs, which okyra never does itself. Cuts model turns
//! and stuck runs: one step waits for the person, where an agent would
//! otherwise poll with a snapshot per turn or try the CAPTCHA.
//!
//! In the okyra extension the status overlay shows the message with a Done
//! button, and the toolbar button says Done too; the extension keeps the
//! click and `Okyra.handoffDone` reads it. In okyra's own browser the page
//! gets an overlay of its own, built like the extension's: one element
//! under `<html>`, outside `<body>`, with a closed shadow root, so
//! snapshots, text reads and extracts never see it.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Connection, METHOD_NOT_FOUND, Page, STATUS_TIMEOUT};
use crate::{Error, Result, StatusState, Until};

/// How long a handoff waits for the person by default: time for a sign in
/// with a code from a phone.
pub(crate) const TIMEOUT_MS: u64 = 300_000;
/// How often it looks at the page while the person works.
const POLL: Duration = Duration::from_millis(250);

/// Called as (message, fresh). Draws the overlay with `message` and a Done
/// button unless it is already there; `fresh` removes one left by an
/// earlier handoff first. A null message draws nothing (the extension
/// draws instead). Returns the address and whether Done was clicked.
const OVERLAY_JS: &str = r#"(message, fresh) => {
  const KEY = "__okyraHandoff";
  let ui = window[KEY];
  if (fresh && ui) { ui.host.remove(); ui = undefined; }
  if (message === null) return { url: location.href, done: false };
  if (!ui || !ui.host.isConnected) {
    const host = document.createElement("okyra-handoff");
    host.setAttribute("popover", "manual");
    host.setAttribute("style", "all: initial !important; display: block !important; position: fixed !important; " +
      "inset: 0 !important; z-index: 2147483647 !important; pointer-events: none !important; contain: strict !important;");
    const root = host.attachShadow({ mode: "closed" });
    const style = document.createElement("style");
    style.textContent = `
      :host { all: initial; }
      :host::backdrop { display: none !important; }
      * { box-sizing: border-box; }
      .frame { position: fixed; inset: 0; border: 3px solid #3b82f6; box-shadow: inset 0 0 16px rgba(59, 130, 246, 0.5); pointer-events: none; }
      .bar { position: fixed; right: 14px; bottom: 14px; display: flex; gap: 10px; align-items: center;
        max-width: min(520px, calc(100vw - 28px)); padding: 5px 5px 5px 14px; border-radius: 999px; color: #fff;
        background: #1d4ed8; font: 500 13px/1.4 system-ui, -apple-system, "Segoe UI", sans-serif;
        box-shadow: 0 2px 10px rgba(0, 0, 0, 0.3); pointer-events: auto; }
      .text { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
      button { all: unset; flex: none; cursor: pointer; padding: 4px 14px; border-radius: 999px; background: #fff; color: #1d4ed8; font-weight: 600; }
      button:disabled { cursor: default; opacity: 0.8; }
      button:focus-visible { outline: 2px solid #fff; outline-offset: 2px; }`;
    const frame = document.createElement("div");
    frame.className = "frame";
    const bar = document.createElement("div");
    bar.className = "bar";
    const text = document.createElement("span");
    text.className = "text";
    text.textContent = message;
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = "Done";
    bar.append(text, button);
    root.append(style, frame, bar);
    const state = { host, button, done: ui?.done ?? false };
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      state.done = true;
      button.disabled = true;
      button.textContent = "Thanks";
    });
    document.documentElement.append(host);
    try { host.showPopover(); } catch { /* no popovers here; it stays a fixed element */ }
    ui = window[KEY] = state;
  }
  return { url: location.href, done: ui.done };
}"#;

const CLEAR_JS: &str =
    r#"(() => { window.__okyraHandoff?.host.remove(); delete window.__okyraHandoff; })()"#;

/// Takes the message down when a handoff is dropped before it ends, as
/// when its client went away: no "Waiting for you" stays in the tab.
struct Cleanup {
    cdp: Connection,
    session_id: String,
    /// The idle status for the extension; None in okyra's own browser.
    idle: Option<Value>,
    armed: bool,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let cdp = self.cdp.clone();
        let session_id = self.session_id.clone();
        let idle = self.idle.take();
        runtime.spawn(async move {
            let taken_down = async {
                match idle {
                    Some(params) => cdp.call("Okyra.status", params).await,
                    // The overlay element sits in the DOM the worlds share.
                    None => {
                        let remove = json!({ "expression": "document.querySelector('okyra-handoff')?.remove()" });
                        cdp.call_session(&session_id, "Runtime.evaluate", remove).await
                    }
                }
            };
            let _ = tokio::time::timeout(STATUS_TIMEOUT, taken_down).await;
        });
    }
}

/// What ended a handoff, and the address then.
type Finished = (&'static str, String);

impl Page {
    pub(super) async fn handoff(
        &self,
        message: &str,
        until_url: Option<&str>,
        until: Option<&str>,
        timeout: Duration,
    ) -> Result<Value> {
        let relayed = self.cdp.is_relay();
        if relayed {
            // Fails on an extension without the Done button, before any sign.
            self.handed_back().await?;
            let mut params = self.status_params(StatusState::Waiting, Some(message), None, None);
            params["handoff"] = json!(true);
            self.cdp.call("Okyra.status", params).await?;
        }
        let mut cleanup = Cleanup {
            cdp: self.cdp.clone(),
            session_id: self.session_id.clone(),
            idle: relayed.then(|| self.status_params(StatusState::Idle, None, None, None)),
            armed: true,
        };
        let started = Instant::now();
        let mut fresh = true;
        let finished = loop {
            // A navigation the person starts fails a look or two over CDP;
            // the next one sees the new page.
            let last_error = match self
                .handoff_check(relayed, message, fresh, until_url, until)
                .await
            {
                Ok(Some(finished)) => break Ok(finished),
                Ok(None) => {
                    fresh = false;
                    None
                }
                // A script error is the target's own fault, such as a bad
                // selector, and would fail every look until the timeout.
                Err(err @ Error::Script(_)) => break Err(err),
                Err(err) => Some(err.to_string()),
            };
            if started.elapsed() >= timeout {
                let last = last_error.map_or(String::new(), |e| format!(" (last check: {e})"));
                break Err(Error::Handoff(format!(
                    "the person did not finish {message:?} within {} s; ask them, or hand off again with a longer timeout_ms{last}",
                    timeout.as_secs()
                )));
            }
            tokio::time::sleep(POLL).await;
        };
        cleanup.armed = false;
        self.end_handoff(relayed).await;
        let (by, url) = finished?;
        Ok(json!({ "by": by, "url": url, "waited_ms": started.elapsed().as_millis() as u64 }))
    }

    /// One look: Done clicked, then the address, then the target.
    async fn handoff_check(
        &self,
        relayed: bool,
        message: &str,
        fresh: bool,
        until_url: Option<&str>,
        until: Option<&str>,
    ) -> Result<Option<Finished>> {
        let shown = if relayed {
            Value::Null
        } else {
            json!(format!("Waiting for you: {message}"))
        };
        let state = self
            .evaluate(&format!("({OVERLAY_JS})({shown}, {fresh})"))
            .await?;
        let url = state["url"].as_str().unwrap_or_default().to_owned();
        let done = if relayed {
            self.handed_back().await?
        } else {
            state["done"] == true
        };
        if done {
            return Ok(Some(("person", url)));
        }
        if until_url.is_some_and(|pattern| url_matches(pattern, &url)) {
            return Ok(Some(("url", url)));
        }
        if let Some(target) = until {
            let shown = Until {
                visible: Some(target.to_owned()),
                ..Until::default()
            };
            if self.until_holds(&shown).await?.is_some() {
                return Ok(Some(("selector", url)));
            }
        }
        Ok(None)
    }

    /// True once the person clicked Done in the extension.
    async fn handed_back(&self) -> Result<bool> {
        let asked = json!({ "targetId": self.target_id });
        match self.cdp.call("Okyra.handoffDone", asked).await {
            Ok(reply) => Ok(reply["done"] == true),
            Err(okyra_cdp::Error::Protocol {
                code: METHOD_NOT_FOUND,
                ..
            }) => Err(Error::Extension(
                "this okyra extension has no Done button; reload it on brave://extensions to get 0.5.1"
                    .to_owned(),
            )),
            Err(err) => Err(err.into()),
        }
    }

    /// Takes the message down. Best effort: the tab may be gone.
    async fn end_handoff(&self, relayed: bool) {
        if relayed {
            let params = self.status_params(StatusState::Idle, None, None, None);
            let _ =
                tokio::time::timeout(STATUS_TIMEOUT, self.cdp.call("Okyra.status", params)).await;
        } else {
            let _ = self.evaluate(CLEAR_JS).await;
        }
    }
}

/// True when `url` holds `pattern`, or, for a pattern with `*`, matches it
/// whole with `*` standing for any text.
fn url_matches(pattern: &str, url: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(last) = parts.next_back() else {
        return url.contains(pattern);
    };
    let Some(mut rest) = url.strip_prefix(first) else {
        return false;
    };
    for part in parts {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

#[cfg(test)]
mod tests {
    use super::url_matches;

    #[test]
    fn a_url_matches_a_part_or_a_star_pattern() {
        let url = "https://bank.example.com/account/overview?tab=1";
        assert!(url_matches("/account", url));
        assert!(!url_matches("/login", url));
        assert!(url_matches("*/account*", url));
        assert!(url_matches("https://*.example.com/*", url));
        assert!(url_matches("*tab=1", url));
        assert!(!url_matches("*tab=2", url));
        assert!(
            !url_matches("http://*", url),
            "a pattern matches the whole address"
        );
        assert!(url_matches("*", url));
        assert!(!url_matches("*account*account*", url));
    }
}
