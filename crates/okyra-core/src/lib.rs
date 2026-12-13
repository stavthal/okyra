//! okyra core: the port every surface implements. A surface is something
//! okyra drives for an agent: a browser page, a native Mac app.
//!
//! This crate is the inside of the hexagon. It knows no surface's commands and uses
//! no CDP, AX or runtime. Adapters (`okyra-engine`, `okyra-desktop`)
//! depend on it, never the other way. The plan is in
//! `docs/HEXAGONAL-PLAN.md`.

use std::fmt;

use serde_json::Value;

/// Which kind of thing a surface drives. Used in errors and logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceKind {
    Browser,
    Desktop,
}

impl fmt::Display for SurfaceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SurfaceKind::Browser => "browser",
            SurfaceKind::Desktop => "desktop",
        })
    }
}

/// Why a step failed, in words an agent can act on.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SurfaceError(String);

impl SurfaceError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// The port. Each adapter sets its own `Target` and `Step`, because a
/// browser `upload` or a desktop `menu` has no twin on the other side.
/// They are associated types, not enums here, because the step types live
/// in the adapter crates, which depend on this one.
pub trait Surface: Send + Sync {
    /// What a step acts on: a page label and group, an app name.
    type Target: Send + Sync;
    /// The surface's own command list: `Action`, `AppAction`.
    type Step: Send;

    fn kind(&self) -> SurfaceKind;

    /// Runs one step on the target, waits for it to settle, and answers.
    /// The future is `Send`, because the daemon runs calls on tokio's pool.
    fn run(
        &self,
        target: &Self::Target,
        step: Self::Step,
    ) -> impl Future<Output = Result<Value, SurfaceError>> + Send;

    /// A fresh view of the target, for recovery after a failed step.
    fn snapshot(
        &self,
        target: &Self::Target,
        max_lines: usize,
    ) -> impl Future<Output = Result<String, SurfaceError>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    /// A surface that answers from a script and records what it ran.
    #[derive(Default)]
    struct FakeSurface {
        ran: Mutex<Vec<(String, String)>>,
    }

    impl Surface for FakeSurface {
        type Target = String;
        type Step = String;

        fn kind(&self) -> SurfaceKind {
            SurfaceKind::Desktop
        }

        async fn run(&self, target: &String, step: String) -> Result<Value, SurfaceError> {
            self.ran
                .lock()
                .unwrap()
                .push((target.clone(), step.clone()));
            match step.as_str() {
                "fail" => Err(SurfaceError::new("no such control")),
                _ => Ok(json!(format!("{step} on {target}"))),
            }
        }

        async fn snapshot(
            &self,
            target: &String,
            max_lines: usize,
        ) -> Result<String, SurfaceError> {
            Ok(format!("{target}: {max_lines} lines"))
        }
    }

    /// Calls any surface through the port only, the way the use case will.
    async fn run_on<S: Surface>(
        surface: &S,
        target: &S::Target,
        step: S::Step,
    ) -> Result<Value, SurfaceError> {
        surface.run(target, step).await
    }

    fn assert_send<T: Send>(_: &T) {}

    #[tokio::test]
    async fn a_generic_caller_runs_a_step_through_the_port() {
        let fake = FakeSurface::default();
        let answer = run_on(&fake, &"TextEdit".to_string(), "click".to_string()).await;
        assert_eq!(answer, Ok(json!("click on TextEdit")));
        assert_eq!(
            *fake.ran.lock().unwrap(),
            vec![("TextEdit".to_string(), "click".to_string())]
        );
    }

    #[tokio::test]
    async fn a_failed_step_answers_the_surface_error() {
        let fake = FakeSurface::default();
        let error = run_on(&fake, &"TextEdit".to_string(), "fail".to_string())
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "no such control");
    }

    #[tokio::test]
    async fn snapshot_goes_through_the_port() {
        let fake = FakeSurface::default();
        assert_eq!(
            fake.snapshot(&"TextEdit".to_string(), 80).await.unwrap(),
            "TextEdit: 80 lines"
        );
    }

    /// Checked inside a generic body, where only the trait's bounds are
    /// known. With a concrete surface, Send would leak from the impl and
    /// the check would pass even if the port dropped `+ Send`.
    fn port_futures_are_send<S: Surface>(surface: &S, target: &S::Target, step: S::Step) {
        assert_send(&surface.run(target, step));
        assert_send(&surface.snapshot(target, 80));
    }

    #[test]
    fn the_port_future_is_send_so_the_daemon_can_spawn_it() {
        let fake = FakeSurface::default();
        port_futures_are_send(&fake, &"TextEdit".to_string(), "click".to_string());
    }

    #[test]
    fn surface_kinds_read_as_agents_write_them() {
        assert_eq!(SurfaceKind::Browser.to_string(), "browser");
        assert_eq!(SurfaceKind::Desktop.to_string(), "desktop");
    }
}
