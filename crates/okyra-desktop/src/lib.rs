//! okyra desktop: drives native Mac apps through the Accessibility API (AX),
//! the way okyra-engine drives web pages through CDP.
//!
//! The AX side exists only on macOS. Every other target builds a stub that
//! answers [`Error::Unsupported`], so the workspace and the linux CI stay
//! green. The plan is in `docs/DESKTOP-PLAN.md`.

mod line;
mod policy;
mod settle;
mod target;
mod tree;
mod worker;

use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use policy::{allow_from_env, off_switch, set_on};
pub use worker::Worker;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "macos")]
pub use macos::AxElement;
pub use platform::{ask_for_trust, is_trusted};

#[cfg(not(target_os = "macos"))]
mod stub;
#[cfg(not(target_os = "macos"))]
use stub as platform;

/// Why a desktop action could not run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("desktop control needs macOS")]
    Unsupported,
    #[error(
        "okyra has no Accessibility permission: turn on Okyra Helper in System Settings, Privacy and Security, Accessibility (okyra doctor --fix, or the okyra_doctor tool, opens it)"
    )]
    NotTrusted,
    #[error("the app did not answer: it is busy, hung or no longer running")]
    NotResponding,
    #[error("that element is gone from the app")]
    ElementGone,
    #[error("the desktop worker hit a bug and dropped the request")]
    WorkerCrashed,
    #[error("{0} is not running: open it first")]
    AppNotRunning(String),
    #[error("the app has no open window")]
    NoWindow,
    #[error("no app called {0}")]
    AppNotFound(String),
    #[error("the app has no menu bar")]
    NoMenuBar,
    #[error("no menu item {path}; there: {choices}")]
    NoMenuItem { path: String, choices: String },
    #[error("\"{0}\" is not a menu path: write it as File > Save")]
    BadMenuPath(String),
    #[error(
        "`{0}` is not a desktop target: use @a<n> from okyra app snapshot, role \"name\", or x,y"
    )]
    BadTarget(String),
    #[error("@a{0} is not in the last snapshot: take a new snapshot")]
    StaleRef(u32),
    #[error("nothing matches {0} in the focused window")]
    NotFound(String),
    #[error("that element cannot be clicked: it has no action and no box on screen")]
    NotClickable,
    #[error("okyra never types into a password field: hand it to the person")]
    SecureField,
    #[error("unknown key {0}: use Enter, Tab, Escape, arrows, a character, or cmd+s")]
    UnknownKey(String),
    #[error("macOS refused to make an input event")]
    InputFailed,
    #[error("okyra never drives {0}: it holds passwords, settings or a shell")]
    Denied(String),
    #[error("{app} is not in this agent's OKYRA_APPS ({allowed})")]
    NotAllowed { app: String, allowed: String },
    #[error("desktop control is off on this Mac: okyra desktop on turns it back on")]
    Off,
    #[error("accessibility call failed with code {0}")]
    Ax(i32),
}

impl Error {
    /// Turns an AX error code into the error an agent can act on. Codes that
    /// mean "no value" are not errors; the AX wrapper handles those itself.
    pub fn from_ax(code: i32) -> Self {
        match code {
            -25211 => Error::NotTrusted,
            -25204 => Error::NotResponding,
            -25202 => Error::ElementGone,
            other => Error::Ax(other),
        }
    }
}

/// One thing to do in a desktop app. Separate from the browser's `Action`:
/// `goto`, `evaluate` or `network` mean nothing in a native app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AppAction {
    /// The focused window as compact lines with `@a<n>` refs.
    Snapshot {
        /// Only controls, no text lines.
        #[serde(default)]
        interactive: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_lines: Option<usize>,
    },
    /// Press a button, row or menu item: `@a7`, `button "Send"` or `x,y`.
    Click { target: String },
    /// Replace the text in a field.
    Type { target: String, text: String },
    /// A key with modifiers, sent to the app: `Enter`, `cmd+s`.
    Press { key: String },
    /// A menu bar command by its titles: `File > Export as PDF…`.
    Menu { path: String },
    /// Start the app, or bring it forward, and wait for its window.
    Open,
    /// Wait until the app sends no change for `quiet_ms` (default 300),
    /// at most `timeout_ms` (default 5000).
    Wait {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quiet_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
}

impl AppAction {
    /// The action's name, as agents write it.
    pub fn name(&self) -> &'static str {
        match self {
            AppAction::Snapshot { .. } => "snapshot",
            AppAction::Click { .. } => "click",
            AppAction::Type { .. } => "type",
            AppAction::Press { .. } => "press",
            AppAction::Menu { .. } => "menu",
            AppAction::Open => "open",
            AppAction::Wait { .. } => "wait",
        }
    }
}

/// How long one action may take before the caller hears
/// [`Error::NotResponding`]. A snapshot reads up to a few thousand
/// elements, each an IPC call into the app.
const ACTION_DEADLINE: Duration = Duration::from_secs(20);

/// The longest a list of steps may take in one call.
const MAX_PLAN: Duration = Duration::from_secs(120);

fn run_plan(
    state: &mut platform::State,
    app: &str,
    steps: Vec<AppAction>,
    allow: Option<&[String]>,
) -> Result<String, String> {
    let mut answers = Vec::new();
    let count = steps.len();
    for (i, step) in steps.into_iter().enumerate() {
        let name = step.name();
        match state.run(app, step, allow) {
            Ok(answer) => answers.push(if count > 1 {
                format!("{}. {name}: {answer}", i + 1)
            } else {
                answer
            }),
            Err(err) => {
                let mut out = answers;
                out.push(format!("step {} ({name}) failed: {err}", i + 1));
                // Not worth a snapshot when the app cannot be read at all.
                if !matches!(
                    err,
                    Error::NotTrusted
                        | Error::Unsupported
                        | Error::AppNotRunning(_)
                        | Error::Denied(_)
                        | Error::NotAllowed { .. }
                        | Error::Off
                ) {
                    let look = AppAction::Snapshot {
                        interactive: true,
                        max_lines: Some(80),
                    };
                    if let Ok(snapshot) = state.run(app, look, allow) {
                        out.push(format!("now:\n{snapshot}"));
                    }
                }
                return Err(out.join("\n"));
            }
        }
    }
    Ok(answers.join("\n"))
}

/// Drives desktop apps. Owns the AX worker thread; clone free, so keep one
/// per process.
pub struct Desktop {
    worker: Worker<platform::State>,
}

impl Desktop {
    pub fn start() -> Self {
        Self {
            worker: Worker::start("okyra-desktop", platform::State::default),
        }
    }

    /// Runs one action in the app named `app` (its name or bundle id) and
    /// returns what an agent reads.
    pub async fn run(&self, app: &str, action: AppAction) -> Result<String, Error> {
        ensure_supported()?;
        let app = app.to_string();
        self.worker
            .call(ACTION_DEADLINE, move |state| state.run(&app, action, None))
            .await
    }

    /// Runs steps in order in one call, so a whole task costs one model
    /// turn. Stops at the first failure; the error then carries what the
    /// earlier steps answered and a fresh snapshot to recover from.
    /// `allow` is the caller's allowlist (`OKYRA_APPS`), if it has one.
    pub async fn run_steps(
        &self,
        app: &str,
        steps: Vec<AppAction>,
        allow: Option<Vec<String>>,
    ) -> Result<String, String> {
        // Off macOS each step answers Unsupported, so the error reads like
        // any other failed step.
        let deadline = (ACTION_DEADLINE * steps.len().max(1) as u32).min(MAX_PLAN);
        let app = app.to_string();
        self.worker
            .call(deadline, move |state| {
                Ok(run_plan(state, &app, steps, allow.as_deref()))
            })
            .await
            .map_err(|e| e.to_string())?
    }
}

/// Succeeds when this build can drive desktop apps at all.
pub fn ensure_supported() -> Result<(), Error> {
    platform::ensure_supported()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn supported_on_macos() {
        assert_eq!(ensure_supported(), Ok(()));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn refuses_off_macos() {
        assert_eq!(ensure_supported(), Err(Error::Unsupported));
    }

    #[test]
    fn ax_codes_map_to_errors_an_agent_can_act_on() {
        assert_eq!(Error::from_ax(-25211), Error::NotTrusted);
        assert_eq!(Error::from_ax(-25204), Error::NotResponding);
        assert_eq!(Error::from_ax(-25202), Error::ElementGone);
        assert_eq!(Error::from_ax(-25200), Error::Ax(-25200));
        assert!(Error::NotTrusted.to_string().contains("Accessibility"));
    }

    #[test]
    fn app_actions_read_the_wire_shape_agents_write() {
        let action: AppAction =
            serde_json::from_str(r#"{"action":"snapshot","interactive":true}"#).unwrap();
        assert_eq!(
            action,
            AppAction::Snapshot {
                interactive: true,
                max_lines: None
            }
        );
    }

    #[tokio::test]
    async fn an_app_that_is_not_running_is_named_in_the_error() {
        let desktop = Desktop::start();
        let action = AppAction::Snapshot {
            interactive: false,
            max_lines: None,
        };
        let err = desktop.run("NoSuchApp", action.clone()).await.unwrap_err();
        let plan = desktop
            .run_steps("NoSuchApp", vec![action], None)
            .await
            .unwrap_err();
        assert!(plan.starts_with("step 1 (snapshot) failed: "), "{plan}");
        // Without the Accessibility grant the trust check answers first.
        #[cfg(target_os = "macos")]
        assert!(
            matches!(&err, Error::NotTrusted)
                || err.to_string() == "NoSuchApp is not running: open it first",
            "{err}"
        );
        #[cfg(not(target_os = "macos"))]
        assert_eq!(err, Error::Unsupported);
    }

    #[test]
    fn unsupported_message_names_macos() {
        assert_eq!(
            Error::Unsupported.to_string(),
            "desktop control needs macOS"
        );
    }
}
