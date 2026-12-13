//! Applies a `Filter` to one page through the CDP Fetch domain.
//!
//! Fetch pauses every request until okyra answers it, so it is only on while
//! the page's profile blocks something. On `full` it is off, and the page
//! makes its requests exactly as without okyra.
//!
//! Every paused request must get an answer or the page hangs on it. Each
//! answer is sent from its own task, so a slow reply never holds up the
//! next request. If the event stream lags and paused requests could have
//! been missed, Fetch is turned off and on again, which lets them go.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use okyra_cdp::Connection;
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;

use crate::Result;
use crate::filter::{Decision, Filter, Profile, RequestInfo};

/// Pause every request at the request stage, before it goes out.
fn patterns() -> serde_json::Value {
    json!({ "patterns": [{ "urlPattern": "*", "requestStage": "Request" }] })
}

#[derive(Default)]
struct Shared {
    filter: Mutex<Option<Filter>>,
    /// Address of the page's main document, for third party rules.
    page_url: Mutex<String>,
    blocked: AtomicU64,
}

/// One page's interception. Dropping it stops the answering task.
#[derive(Default)]
pub(crate) struct Intercept {
    shared: Arc<Shared>,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for Intercept {
    fn drop(&mut self) {
        if let Some(task) = self.task.lock().unwrap().take() {
            task.abort();
        }
    }
}

impl Intercept {
    pub(crate) fn profile(&self) -> Profile {
        self.shared
            .filter
            .lock()
            .unwrap()
            .as_ref()
            .map_or(Profile::Full, |f| f.profile)
    }

    pub(crate) fn has_lists(&self) -> bool {
        self.shared
            .filter
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(Filter::has_lists)
    }

    /// Requests blocked since the page opened.
    pub(crate) fn blocked(&self) -> u64 {
        self.shared.blocked.load(Ordering::Relaxed)
    }

    /// Switches the page to `filter`. A blocking profile turns Fetch on the
    /// first time; `full` turns it off again.
    pub(crate) async fn set(
        &self,
        cdp: &Connection,
        session_id: &str,
        main_frame: &str,
        filter: Filter,
    ) -> Result<()> {
        let blocks = filter.profile.blocks_anything();
        *self.shared.filter.lock().unwrap() = blocks.then_some(filter);
        let running = self.task.lock().unwrap().is_some();
        match (blocks, running) {
            (true, false) => {
                // Subscribed before enabling, so no paused request is missed.
                let task = answer(cdp, session_id, main_frame, self.shared.clone());
                *self.task.lock().unwrap() = Some(task);
                cdp.call_session(session_id, "Fetch.enable", patterns())
                    .await?;
            }
            (false, true) => {
                cdp.call_session(session_id, "Fetch.disable", json!({}))
                    .await?;
                if let Some(task) = self.task.lock().unwrap().take() {
                    task.abort();
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn answer(
    cdp: &Connection,
    session_id: &str,
    main_frame: &str,
    shared: Arc<Shared>,
) -> JoinHandle<()> {
    let mut events = cdp.events();
    let cdp = cdp.clone();
    let session_id = session_id.to_owned();
    let main_frame = main_frame.to_owned();
    tokio::spawn(async move {
        loop {
            let event = match events.recv().await {
                Ok(event) => event,
                Err(RecvError::Lagged(_)) => {
                    // Paused requests may have gone by unseen. Turning Fetch
                    // off lets them all continue; then it starts again.
                    let _ = cdp
                        .call_session(&session_id, "Fetch.disable", json!({}))
                        .await;
                    let _ = cdp
                        .call_session(&session_id, "Fetch.enable", patterns())
                        .await;
                    continue;
                }
                Err(RecvError::Closed) => return,
            };
            if event.session_id.as_deref() != Some(session_id.as_str()) {
                continue;
            }
            if event.method == "Page.frameNavigated"
                && event.params["frame"]["id"] == main_frame.as_str()
            {
                if let Some(url) = event.params["frame"]["url"].as_str() {
                    *shared.page_url.lock().unwrap() = url.to_owned();
                }
                continue;
            }
            if event.method != "Fetch.requestPaused" {
                continue;
            }
            let params = &event.params;
            let request_id = params["requestId"].as_str().unwrap_or_default().to_owned();
            let url = params["request"]["url"].as_str().unwrap_or_default();
            let resource_type = params["resourceType"].as_str().unwrap_or_default();
            let main_document =
                resource_type == "Document" && params["frameId"] == main_frame.as_str();
            let decision = {
                let filter = shared.filter.lock().unwrap();
                let page_url = shared.page_url.lock().unwrap();
                // A main document's own address is its page for the rules.
                let page_url = if main_document || page_url.is_empty() {
                    url
                } else {
                    page_url.as_str()
                };
                filter.as_ref().map_or(Decision::Allow, |f| {
                    f.decide(RequestInfo {
                        url,
                        page_url,
                        resource_type,
                        main_document,
                    })
                })
            };
            let (method, params) = match decision {
                Decision::Allow => ("Fetch.continueRequest", json!({ "requestId": request_id })),
                Decision::BlockType | Decision::BlockList => {
                    shared.blocked.fetch_add(1, Ordering::Relaxed);
                    (
                        "Fetch.failRequest",
                        json!({ "requestId": request_id, "errorReason": "BlockedByClient" }),
                    )
                }
            };
            let (cdp, session_id) = (cdp.clone(), session_id.clone());
            tokio::spawn(async move {
                let _ = cdp.call_session(&session_id, method, params).await;
            });
        }
    })
}
