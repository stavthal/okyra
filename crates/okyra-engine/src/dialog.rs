//! JavaScript dialogs: `alert`, `confirm`, `prompt` and `beforeunload`.
//!
//! An open dialog stops the page's script, so a click that opens one would
//! wait forever for its input to finish. `Dialogs` watches each page's
//! dialogs: an action that opens one stops there and returns it, and a
//! `dialog` step answers it, or, sent before the action, queues the answer
//! so a dialog that action opens is answered the moment it opens.

use std::collections::VecDeque;
use std::future::Future;
use std::sync::{Arc, Mutex};

use okyra_cdp::Connection;
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use crate::{DialogAnswer, Error, Result};

/// The dialog open on a page, if any. `seq` counts the dialogs opened, so
/// an action can tell one that opened while it ran from an older one.
#[derive(Debug, Clone, Default)]
struct Open {
    seq: u64,
    dialog: Option<Value>,
}

/// One answer, from a `dialog` step.
#[derive(Debug, Clone)]
struct Answer {
    answer: DialogAnswer,
    text: Option<String>,
}

pub(crate) struct Dialogs {
    cdp: Connection,
    session_id: String,
    open: Arc<watch::Sender<Open>>,
    /// Answers queued by `dialog` steps sent with no dialog open.
    queued: Arc<Mutex<VecDeque<Answer>>>,
    /// Dialogs answered since the last action result, reported with it.
    answered: Arc<Mutex<Vec<Value>>>,
    watch: tokio::task::JoinHandle<()>,
}

impl Drop for Dialogs {
    fn drop(&mut self) {
        self.watch.abort();
    }
}

impl Dialogs {
    /// Starts watching `session_id`. Call before `Page.enable`, which also
    /// reports a dialog that was open already.
    pub(crate) fn watch(cdp: &Connection, session_id: &str) -> Self {
        let open = Arc::new(watch::channel(Open::default()).0);
        let queued = Arc::new(Mutex::new(VecDeque::new()));
        let answered = Arc::new(Mutex::new(Vec::new()));
        let watch = tokio::spawn(watch_dialogs(
            cdp.events(),
            cdp.clone(),
            session_id.to_owned(),
            open.clone(),
            queued.clone(),
            answered.clone(),
        ));
        Self {
            cdp: cdp.clone(),
            session_id: session_id.to_owned(),
            open,
            queued,
            answered,
            watch,
        }
    }

    /// Fails while a dialog waits for an answer: every other action would
    /// hang behind it.
    pub(crate) fn check_none_open(&self) -> Result<()> {
        match &self.open.borrow().dialog {
            Some(dialog) => Err(Error::DialogOpen(describe(dialog))),
            None => Ok(()),
        }
    }

    /// Runs `work` until it ends or a dialog opens, whichever comes first.
    /// The result carries `dialog`, the one now open, and `answered`, the
    /// ones answered while it ran.
    pub(crate) async fn unless_opens(
        &self,
        work: impl Future<Output = Result<Value>>,
    ) -> Result<Value> {
        let mut open = self.open.subscribe();
        let start = open.borrow().seq;
        let opened = |o: &Open| o.seq > start && o.dialog.is_some();
        let result = tokio::select! {
            result = work => result,
            _ = open.wait_for(opened) => Ok(Value::Null),
        };
        let now = self.open.borrow().clone();
        let dialog = now.dialog.filter(|_| now.seq > start);
        // A step that saw the new dialog before this did fails on it.
        let result = match result {
            Err(Error::DialogOpen(_)) if dialog.is_some() => Value::Null,
            result => result?,
        };
        let answered = std::mem::take(&mut *self.answered.lock().unwrap());
        Ok(with_dialogs(result, dialog, answered))
    }

    /// Drops the answers no dialog used.
    pub(crate) fn forget_queued(&self) {
        self.queued.lock().unwrap().clear();
    }

    /// The `dialog` step: answers the open dialog, or queues the answer for
    /// the next one when none is open.
    pub(crate) async fn answer(&self, answer: DialogAnswer, text: Option<String>) -> Result<Value> {
        let open = self.open.borrow().clone();
        let Some(dialog) = open.dialog else {
            let answer = Answer { answer, text };
            let queued = {
                let mut queue = self.queued.lock().unwrap();
                queue.push_back(answer.clone());
                queue.len()
            };
            return Ok(json!({ "queued": with_answer(json!({}), &answer), "waiting": queued }));
        };
        let answer = Answer { answer, text };
        handle(&self.cdp, &self.session_id, &answer).await?;
        // The closed event may come later; clear the dialog now unless a
        // newer one opened already.
        self.open.send_if_modified(|o| {
            let same = o.seq == open.seq && o.dialog.is_some();
            if same {
                o.dialog = None;
            }
            same
        });
        self.answered
            .lock()
            .unwrap()
            .push(with_answer(dialog, &answer));
        Ok(Value::Null)
    }
}

async fn watch_dialogs(
    mut events: broadcast::Receiver<okyra_cdp::Event>,
    cdp: Connection,
    session_id: String,
    open: Arc<watch::Sender<Open>>,
    queued: Arc<Mutex<VecDeque<Answer>>>,
    answered: Arc<Mutex<Vec<Value>>>,
) {
    loop {
        let event = match events.recv().await {
            Ok(e) if e.session_id.as_deref() == Some(session_id.as_str()) => e,
            Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => return,
        };
        match event.method.as_str() {
            "Page.javascriptDialogOpening" => {
                let dialog = info(&event.params);
                let next = queued.lock().unwrap().pop_front();
                match next {
                    Some(answer) if handle(&cdp, &session_id, &answer).await.is_ok() => {
                        answered.lock().unwrap().push(with_answer(dialog, &answer));
                    }
                    _ => open.send_modify(|o| {
                        o.seq += 1;
                        o.dialog = Some(dialog);
                    }),
                }
            }
            "Page.javascriptDialogClosed" => {
                open.send_if_modified(|o| o.dialog.take().is_some());
            }
            _ => {}
        }
    }
}

async fn handle(cdp: &Connection, session_id: &str, answer: &Answer) -> Result<()> {
    let mut params = json!({ "accept": answer.answer == DialogAnswer::Accept });
    if let Some(text) = &answer.text {
        params["promptText"] = json!(text);
    }
    cdp.call_session(session_id, "Page.handleJavaScriptDialog", params)
        .await?;
    Ok(())
}

/// `{type, message}` of a `Page.javascriptDialogOpening`, plus `default`
/// for a prompt that has a default text.
fn info(params: &Value) -> Value {
    let mut dialog = json!({ "type": params["type"], "message": params["message"] });
    if let Some(default) = params["defaultPrompt"].as_str().filter(|d| !d.is_empty()) {
        dialog["default"] = json!(default);
    }
    dialog
}

/// Adds `answer` and, for a prompt, `text` to a dialog's `{type, message}`.
fn with_answer(mut dialog: Value, answer: &Answer) -> Value {
    dialog["answer"] = json!(answer.answer.as_str());
    if let Some(text) = &answer.text {
        dialog["text"] = json!(text);
    }
    dialog
}

/// `confirm "Delete it?"`, for the error an action gives while a dialog waits.
fn describe(dialog: &Value) -> String {
    format!(
        "{} {}",
        dialog["type"].as_str().unwrap_or("JavaScript"),
        dialog["message"]
    )
}

/// Adds `dialog` and `answered` to an action's result. A result that is
/// not an object goes under `value`.
fn with_dialogs(result: Value, dialog: Option<Value>, answered: Vec<Value>) -> Value {
    if dialog.is_none() && answered.is_empty() {
        return result;
    }
    let mut out = match result {
        Value::Object(map) => map,
        Value::Null => serde_json::Map::new(),
        value => serde_json::Map::from_iter([("value".to_owned(), value)]),
    };
    if let Some(dialog) = dialog {
        out.insert("dialog".into(), dialog);
    }
    if !answered.is_empty() {
        out.insert("answered".into(), json!(answered));
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_gain_the_dialogs_and_keep_their_value() {
        let confirm = json!({ "type": "confirm", "message": "Delete it?" });
        assert_eq!(with_dialogs(json!("x"), None, vec![]), json!("x"));
        assert_eq!(
            with_dialogs(Value::Null, Some(confirm.clone()), vec![]),
            json!({ "dialog": confirm })
        );
        assert_eq!(
            with_dialogs(json!("x"), None, vec![json!({ "type": "alert" })]),
            json!({ "value": "x", "answered": [{ "type": "alert" }] })
        );
        assert_eq!(
            with_dialogs(json!({ "url": "u" }), Some(confirm.clone()), vec![]),
            json!({ "url": "u", "dialog": confirm })
        );
    }

    #[test]
    fn a_prompt_keeps_its_default_text() {
        let params =
            json!({ "type": "prompt", "message": "Name?", "defaultPrompt": "Ana", "url": "x" });
        assert_eq!(
            info(&params),
            json!({ "type": "prompt", "message": "Name?", "default": "Ana" })
        );
        let alert = json!({ "type": "alert", "message": "Saved", "defaultPrompt": "" });
        assert_eq!(info(&alert), json!({ "type": "alert", "message": "Saved" }));
        assert_eq!(describe(&info(&alert)), "alert \"Saved\"");
    }
}
