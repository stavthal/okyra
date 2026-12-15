//! Wire format between clients and the daemon: one JSON object per line,
//! each way. A connection can carry many requests in order.

use std::path::PathBuf;

use okyra_desktop::AppAction;
use okyra_engine::{Action, Plan};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DEFAULT_PAGE: &str = "p1";

fn default_page() -> String {
    DEFAULT_PAGE.to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Answers without touching the browser. Used to measure overhead.
    Ping,
    Status,
    /// Starts the browser if needed and returns `Browser.getVersion`.
    Version,
    /// Stops the daemon. Refused while other agents have pages or calls
    /// running, unless `force`.
    Shutdown {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force: bool,
    },
    /// The caller's pages with their address and title, taking back the
    /// tabs an earlier daemon left open.
    Pages,
    /// Closes a page, or with `all` every page of the caller.
    Close {
        #[serde(default = "default_page")]
        page: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        all: bool,
    },
    /// Runs many actions in one call. Steps without a page use the plan's
    /// page, then `p1`.
    Plan(Plan),
    /// Runs one action on a page, opening the page if needed.
    Act {
        #[serde(default = "default_page")]
        page: String,
        /// Tab group for the page; see `Session::in_group`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
        #[serde(flatten)]
        action: Action,
    },
    /// Runs steps in a native Mac app through Accessibility.
    App {
        app: String,
        steps: Vec<AppAction>,
        /// The caller's allowlist (`OKYRA_APPS`); others are refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        apps: Option<Vec<String>>,
    },
    /// What desktop control needs and whether this daemon has it. With
    /// `fix`, asks macOS to show the Accessibility prompt and opens the
    /// settings pane; the person flips the switch.
    Doctor {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fix: bool,
    },
}

impl Request {
    /// Gives an action or plan this tab group, unless it names its own.
    pub fn with_group(mut self, group: Option<String>) -> Self {
        let own = match &mut self {
            Self::Act { group, .. } => group,
            Self::Plan(plan) => &mut plan.group,
            _ => return self,
        };
        if own.is_none() {
            *own = group;
        }
        self
    }

    /// Sends the request for `agent`, whose pages are its own.
    pub fn by(self, agent: Option<String>) -> Call {
        Call {
            request: self,
            agent,
        }
    }
}

/// One request on the wire, with the agent that sends it. A request
/// without an agent works in the space shared by every such caller.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Call {
    #[serde(flatten)]
    pub request: Request,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// The agent a client works for: `OKYRA_AGENT`, else the Claude Code or
/// Hermes session it runs in, else none. Agents that share one keep shared pages.
pub fn env_agent() -> Option<String> {
    agent_from(|name| std::env::var(name).ok())
}

/// The first non empty agent variable that `var` gives.
fn agent_from(var: impl Fn(&str) -> Option<String>) -> Option<String> {
    ["OKYRA_AGENT", "CLAUDE_CODE_SESSION_ID", "HERMES_SESSION_ID"]
        .iter()
        .find_map(|name| var(name).filter(|a| !a.is_empty()))
}

/// `OKYRA_GROUP`, the tab group for calls that name none.
pub fn env_group() -> Option<String> {
    std::env::var("OKYRA_GROUP").ok().filter(|g| !g.is_empty())
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Response {
    pub fn from_result(result: Result<Value, String>) -> Self {
        match result {
            Ok(value) => Self {
                ok: true,
                result: Some(value),
                error: None,
            },
            Err(message) => Self {
                ok: false,
                result: None,
                error: Some(message),
            },
        }
    }
}

/// `OKYRA_SOCKET` wins; otherwise a per user default.
pub fn socket_path() -> PathBuf {
    std::env::var_os("OKYRA_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(default_socket_path)
}

/// macOS gives every user a private temp dir.
#[cfg(not(target_os = "linux"))]
fn default_socket_path() -> PathBuf {
    std::env::temp_dir().join("okyra.sock")
}

/// Linux shares /tmp between users, so prefer the private runtime dir and
/// fall back to a socket name that carries the user id.
#[cfg(target_os = "linux")]
fn default_socket_path() -> PathBuf {
    use std::os::unix::fs::MetadataExt;
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir).join("okyra.sock");
    }
    // /proc/self belongs to the user running this process.
    let name = match std::fs::metadata("/proc/self") {
        Ok(meta) => format!("okyra-{}.sock", meta.uid()),
        Err(_) => "okyra.sock".to_owned(),
    };
    std::env::temp_dir().join(name)
}

pub fn log_path() -> PathBuf {
    socket_path().with_extension("log")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(set: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let set: Vec<(String, String)> = set
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |name| set.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
    }

    #[test]
    fn the_agent_is_okyra_agent_then_the_claude_code_session() {
        let both = vars(&[("OKYRA_AGENT", "me"), ("CLAUDE_CODE_SESSION_ID", "cc")]);
        assert_eq!(agent_from(both).as_deref(), Some("me"));
        let empty = vars(&[("OKYRA_AGENT", ""), ("CLAUDE_CODE_SESSION_ID", "cc")]);
        assert_eq!(agent_from(empty).as_deref(), Some("cc"));
        assert_eq!(agent_from(vars(&[])), None);
    }

    #[test]
    fn a_hermes_session_is_an_agent_too() {
        let hermes = vars(&[("HERMES_SESSION_ID", "h1")]);
        assert_eq!(agent_from(hermes).as_deref(), Some("h1"));
        let named = vars(&[("OKYRA_AGENT", "me"), ("HERMES_SESSION_ID", "h1")]);
        assert_eq!(agent_from(named).as_deref(), Some("me"));
    }

    #[test]
    fn an_app_request_reads_its_steps() {
        let call: Call = serde_json::from_str(
            r#"{"op":"app","app":"Notes","steps":[{"action":"open"},{"action":"press","key":"cmd+n"}]}"#,
        )
        .unwrap();
        let Request::App { app, steps, .. } = call.request else {
            panic!("not an app request");
        };
        assert_eq!(app, "Notes");
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[1].name(), "press");
    }

    #[test]
    fn a_call_carries_its_agent_beside_the_request() {
        let call = Request::Pages.by(Some("a1".to_owned()));
        let wire = serde_json::to_value(&call).unwrap();
        assert_eq!(wire, serde_json::json!({ "op": "pages", "agent": "a1" }));

        let old: Call = serde_json::from_str(r#"{"op":"shutdown"}"#).unwrap();
        assert!(matches!(old.request, Request::Shutdown { force: false }));
        assert_eq!(old.agent, None, "an older client names no agent");

        let act: Call = serde_json::from_str(
            r#"{"op":"act","page":"p2","action":"evaluate","expression":"1","agent":"a2"}"#,
        )
        .unwrap();
        assert_eq!(act.agent.as_deref(), Some("a2"));
        assert!(matches!(act.request, Request::Act { page, .. } if page == "p2"));
    }
}
