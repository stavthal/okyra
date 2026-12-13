//! The browser as an okyra-core [`Surface`]. A thin adapter: each call goes
//! to [`Session::run`] unchanged, so the port answers exactly what a direct
//! call answers.

use okyra_core::{Surface, SurfaceError, SurfaceKind};
use serde_json::Value;

use crate::{Action, Session};

/// A page the browser surface acts on: its label and its tab group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserTarget {
    pub page: String,
    /// Tab group for the page; see [`Session::in_group`].
    pub group: Option<String>,
}

impl Surface for Session {
    type Target = BrowserTarget;
    type Step = Action;

    fn kind(&self) -> SurfaceKind {
        SurfaceKind::Browser
    }

    async fn run(&self, target: &BrowserTarget, step: Action) -> Result<Value, SurfaceError> {
        self.in_group(
            target.group.clone(),
            Session::run(self, &target.page, &step),
        )
        .await
        .map_err(|e| SurfaceError::new(e.to_string()))
    }

    async fn snapshot(
        &self,
        target: &BrowserTarget,
        max_lines: usize,
    ) -> Result<String, SurfaceError> {
        let view = Action::Snapshot {
            interactive: true,
            max_lines: Some(max_lines),
        };
        let answer = Surface::run(self, target, view).await?;
        answer
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| SurfaceError::new("snapshot answered no text"))
    }
}
