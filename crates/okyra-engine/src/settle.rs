//! Knows when a page has stopped changing, from pushed events only.
//!
//! The network side counts requests between `Network.requestWillBeSent` and
//! `loadingFinished` or `loadingFailed`. The DOM side is a MutationObserver
//! that calls a CDP binding, which arrives here as `Runtime.bindingCalled`.
//! The same binding reports short timers a user action started (a click
//! handler's `setTimeout(show, 300)`), which change the page when they fire.
//! okyra keeps the Runtime domain off, and then the browser adds a binding
//! to the documents that exist when it is added, not to later ones. So the
//! binding is added again after every navigation, and the observer, which
//! starts with each document, takes it off `window` once it is there.
//! A page is settled once the main frame is not loading, nothing counted is
//! in flight, no such timer is pending and nothing has happened for a quiet
//! window. Waiting sleeps only until the moment the
//! answer could change, and wakes early on any new activity.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use okyra_cdp::Connection;
use serde_json::json;
use tokio::sync::{broadcast::error::RecvError, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::{Error, Result};

pub(crate) const BINDING: &str = "__okyraMutated";

/// Requests running longer than this (long polls, streams) stop blocking.
/// A main frame navigation always blocks, however slow, through `loading`.
const LONG_REQUEST: Duration = Duration::from_secs(3);

/// Pending short timers stop blocking this long after a wait starts, so a
/// timer chain that never ends (a ticker started by a click) cannot stall
/// every action.
const TIMER_CAP: Duration = Duration::from_secs(3);

/// Prefix of the binding payload that carries the pending timer count.
const TIMERS: &str = "timers:";

/// Installed in every document, in the page's own world: only there does it
/// see the page's timers. It keeps out of the page's globals: it takes the
/// binding off `window` whenever okyra adds it, and keeps its state in a
/// closure. Until the binding arrives it looks for it every 20 ms, for up
/// to 3 s, and then sends what it has. Style only changes are animation
/// noise.
///
/// In the top frame it also counts pending short timers (1 s or less)
/// started within 1.5 s of a user action or the document start, and the
/// timers those start, three deep. Deeper chains and timers started by
/// uncounted timers (polling loops, tickers) are not counted.
pub(crate) const OBSERVER_JS: &str = r#"(() => {
  const setTimer = window.setTimeout, clearTimer = window.clearTimeout;
  let binding = null;
  const take = () => {
    if (typeof window.__okyraMutated !== "function") return;
    binding = window.__okyraMutated;
    delete window.__okyraMutated;
  };
  const mutated = (payload) => { take(); if (binding) binding(payload); };
  let report = () => {};
  const look = (tries) => {
    take();
    if (binding) { mutated(""); report(); } else if (tries > 0) setTimer(() => look(tries - 1), 20);
  };
  look(150);
  new MutationObserver((records) => {
    if (records.some((r) => r.type !== "attributes" || r.attributeName !== "style")) mutated("");
  }).observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
  if (window !== window.top) return;

  const SHORT_MS = 1000, AFTER_INPUT_MS = 1500, MAX_DEPTH = 3;
  let lastInput = performance.now();
  for (const type of ["pointerdown", "pointerover", "keydown", "input", "change", "submit", "click", "scroll", "load"]) {
    addEventListener(type, () => { lastInput = performance.now(); }, { capture: true, passive: true });
  }
  const pending = new Set();
  report = () => mutated("timers:" + pending.size);
  // The timer callback running now: null for none, 0 for an uncounted one,
  // else the depth of a counted one in its chain.
  let running = null;
  window.setTimeout = function (fn, delay, ...args) {
    if (typeof fn !== "function") return setTimer.call(this, fn, delay, ...args);
    const depth = running === null ? (performance.now() - lastInput < AFTER_INPUT_MS ? 1 : 0) : running && running + 1;
    const counted = (Number(delay) || 0) <= SHORT_MS && depth >= 1 && depth <= MAX_DEPTH;
    const id = setTimer.call(this, function () {
      const outer = running;
      running = counted ? depth : 0;
      if (counted) pending.delete(id);
      try { return fn.apply(this, arguments); } finally { running = outer; if (counted) report(); }
    }, delay, ...args);
    if (counted) { pending.add(id); report(); }
    return id;
  };
  window.clearTimeout = function (id) {
    if (pending.delete(id)) report();
    return clearTimer.call(this, id);
  };
})()"#;

struct State {
    in_flight: HashMap<String, Instant>,
    /// The main frame is between starting and stopping a load.
    loading: bool,
    /// Short timers a user action started that have not fired yet.
    timers: u64,
    /// Documents the main frame has committed, so a cache can tell when
    /// its document was replaced.
    documents: u64,
    last_activity: Instant,
    /// The last DOM mutation the observer reported, for `wait_dom`.
    last_dom: Instant,
}

impl State {
    fn touch(&mut self) {
        self.last_activity = Instant::now();
    }

    /// Start of the oldest request that still blocks, if any.
    fn oldest_blocking(&self, now: Instant) -> Option<Instant> {
        self.in_flight
            .values()
            .copied()
            .filter(|started| now.duration_since(*started) < LONG_REQUEST)
            .min()
    }
}

/// Watches one page's events. Dropping it stops the watcher task.
pub(crate) struct Settle {
    state: Arc<Mutex<State>>,
    changed: watch::Receiver<()>,
    task: JoinHandle<()>,
}

impl Drop for Settle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Settle {
    /// `main_frame` is the page's target id, which CDP also uses as the id
    /// of its main frame.
    pub(crate) fn watch(cdp: &Connection, session_id: &str, main_frame: &str) -> Self {
        let state = Arc::new(Mutex::new(State {
            in_flight: HashMap::new(),
            loading: false,
            timers: 0,
            documents: 0,
            last_activity: Instant::now(),
            last_dom: Instant::now(),
        }));
        let main_frame = main_frame.to_owned();
        let (notify, changed) = watch::channel(());
        let mut events = cdp.events();
        let cdp = cdp.clone();
        let session_id = session_id.to_owned();
        let task_state = state.clone();

        let task = tokio::spawn(async move {
            loop {
                let event = match events.recv().await {
                    Ok(event) => event,
                    // Missed events could hide a finished request; start clean.
                    Err(RecvError::Lagged(_)) => {
                        let mut state = task_state.lock().unwrap();
                        state.in_flight.clear();
                        state.touch();
                        continue;
                    }
                    Err(RecvError::Closed) => return,
                };
                if event.session_id.as_deref() != Some(session_id.as_str()) {
                    continue;
                }
                if event.method == "Page.frameNavigated" {
                    let (cdp, session_id) = (cdp.clone(), session_id.clone());
                    tokio::spawn(async move { Settle::rebind(&cdp, &session_id).await });
                }
                let request_id = || {
                    event.params["requestId"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                };
                {
                    let mut state = task_state.lock().unwrap();
                    match event.method.as_str() {
                        "Network.requestWillBeSent" => {
                            state.in_flight.insert(request_id(), Instant::now());
                        }
                        "Network.loadingFinished" | "Network.loadingFailed" => {
                            state.in_flight.remove(&request_id());
                        }
                        "Runtime.bindingCalled" if event.params["name"] == BINDING => {
                            if let Some(count) = event.params["payload"]
                                .as_str()
                                .and_then(|p| p.strip_prefix(TIMERS))
                            {
                                state.timers = count.parse().unwrap_or(0);
                            } else {
                                state.last_dom = Instant::now();
                            }
                        }
                        "Page.frameStartedLoading" if event.params["frameId"] == main_frame => {
                            // The old document's timers die with it.
                            state.loading = true;
                            state.timers = 0;
                        }
                        "Page.frameStoppedLoading" if event.params["frameId"] == main_frame => {
                            state.loading = false;
                        }
                        "Page.frameNavigated" if event.params["frame"]["id"] == main_frame => {
                            state.documents += 1;
                        }
                        "Page.frameStartedLoading" | "Page.frameNavigated" => {}
                        _ => continue,
                    }
                    state.touch();
                }
                let _ = notify.send(());
            }
        });

        Self {
            state,
            changed,
            task,
        }
    }

    /// Adds the binding to the documents that exist now, including one that
    /// was just committed. Adding it again is a no op until it is removed.
    async fn rebind(cdp: &Connection, session_id: &str) {
        let _ = cdp
            .call_session(
                session_id,
                "Runtime.removeBinding",
                json!({ "name": BINDING }),
            )
            .await;
        let _ = cdp
            .call_session(session_id, "Runtime.addBinding", json!({ "name": BINDING }))
            .await;
    }

    /// How many documents the main frame has committed so far.
    pub(crate) fn documents(&self) -> u64 {
        self.state.lock().unwrap().documents
    }

    /// Turns on the events this watcher needs, for one attached page.
    pub(crate) async fn enable(cdp: &Connection, session_id: &str) -> Result<()> {
        cdp.call_session(session_id, "Network.enable", json!({}))
            .await?;
        cdp.call_session(session_id, "Runtime.addBinding", json!({ "name": BINDING }))
            .await?;
        cdp.call_session(
            session_id,
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": OBSERVER_JS }),
        )
        .await?;
        Ok(())
    }

    /// Waits until the DOM has not changed for `quiet`, whatever the
    /// network does. The "DOM stable" ready signal: a page is usable once
    /// its content stops moving, often long before its last image or
    /// tracker finishes. Gives up after `timeout`.
    pub(crate) async fn wait_dom(&self, quiet: Duration, timeout: Duration) -> Result<Duration> {
        let started = Instant::now();
        let give_up = started + timeout;
        let mut changed = self.changed.clone();
        changed.mark_unchanged();
        loop {
            let now = Instant::now();
            let quiet_since = self.state.lock().unwrap().last_dom.max(started);
            if now.duration_since(quiet_since) >= quiet {
                return Ok(started.elapsed());
            }
            if now >= give_up {
                return Err(Error::Timeout(timeout, "the DOM to stop changing"));
            }
            tokio::select! {
                alive = changed.changed() => {
                    if alive.is_err() {
                        return Err(Error::Cdp(okyra_cdp::Error::Closed));
                    }
                }
                _ = tokio::time::sleep_until((quiet_since + quiet).min(give_up)) => {}
            }
        }
    }

    /// Waits until the page has been quiet for `quiet`. Gives up after
    /// `timeout`; busy pages (ads, tickers) must not hang the caller.
    ///
    /// The quiet window starts no earlier than this call. An action's first
    /// event (a click's request) can arrive just after the action's CDP reply,
    /// so older quiet time must not count.
    pub(crate) async fn wait(&self, quiet: Duration, timeout: Duration) -> Result<Duration> {
        let started = Instant::now();
        let give_up = started + timeout;
        let mut changed = self.changed.clone();
        changed.mark_unchanged();
        loop {
            let now = Instant::now();
            let wake = {
                let state = self.state.lock().unwrap();
                let quiet_since = state.last_activity.max(started);
                let timers_until = started + TIMER_CAP;
                match state.oldest_blocking(now) {
                    // Only the load stopping, a pushed event, can settle it.
                    _ if state.loading => give_up,
                    // Nothing to wait for until that request turns "long".
                    Some(oldest) => oldest + LONG_REQUEST,
                    // A timer firing is a pushed event; the cap is the backstop.
                    None if state.timers > 0 && now < timers_until => timers_until,
                    None if now.duration_since(quiet_since) >= quiet => {
                        return Ok(started.elapsed());
                    }
                    None => quiet_since + quiet,
                }
            };
            if now >= give_up {
                return Err(Error::Timeout(timeout, "the page to settle"));
            }
            tokio::select! {
                alive = changed.changed() => {
                    // The watcher only stops when the browser connection closes.
                    if alive.is_err() {
                        return Err(Error::Cdp(okyra_cdp::Error::Closed));
                    }
                }
                _ = tokio::time::sleep_until(wake.min(give_up)) => {}
            }
        }
    }
}
