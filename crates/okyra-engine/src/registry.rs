//! The tabs a session opened, kept on disk so a restarted daemon takes them
//! back by target id instead of losing them. Only for an attached browser:
//! a browser okyra started dies with its daemon, and its tabs with it.

use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Who a page belongs to and what it is called: the agent (None for a
/// caller that names none) and the page label.
pub(crate) type Key = (Option<String>, String);

/// One remembered tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Tab {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub label: String,
    pub target_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// When its agent last made a call, in seconds since 1970, so a new
    /// daemon still closes the tabs of an agent that went quiet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<u64>,
}

impl Tab {
    pub fn key(&self) -> Key {
        (self.agent.clone(), self.label.clone())
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    /// The browser the tabs live in; tabs of another one are never reused.
    connect: Option<String>,
    tabs: Vec<Tab>,
}

pub(crate) struct Registry {
    path: PathBuf,
    connect: Option<String>,
}

impl Registry {
    pub fn new(path: PathBuf, connect: Option<String>) -> Self {
        Self { path, connect }
    }

    /// The tabs saved for this browser. A missing, unreadable or foreign
    /// file gives none: the pages then open new tabs, as before.
    pub fn load(&self) -> Vec<Tab> {
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        match serde_json::from_str::<Saved>(&text) {
            Ok(saved) if saved.connect == self.connect => saved.tabs,
            _ => Vec::new(),
        }
    }

    /// Replaces the file in one rename, so a crash never leaves half of it.
    pub fn save(&self, tabs: Vec<Tab>) -> std::io::Result<()> {
        let saved = Saved {
            connect: self.connect.clone(),
            tabs,
        };
        let partial = self.path.with_extension("partial");
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&partial)?;
        file.write_all(&serde_json::to_vec_pretty(&saved)?)?;
        std::fs::rename(partial, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(agent: Option<&str>, label: &str, target: &str) -> Tab {
        Tab {
            agent: agent.map(str::to_owned),
            label: label.to_owned(),
            target_id: target.to_owned(),
            group: None,
            used: Some(1),
        }
    }

    #[test]
    fn saved_tabs_come_back_only_for_the_same_browser() {
        let dir = std::env::temp_dir().join(format!("okyra-registry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("okyra.tabs.json");
        let relay = || Some("extension".to_owned());
        let tabs = vec![tab(Some("a"), "p1", "T1"), tab(None, "p1", "T2")];

        assert!(Registry::new(path.clone(), relay()).load().is_empty());
        Registry::new(path.clone(), relay())
            .save(tabs.clone())
            .unwrap();
        assert_eq!(Registry::new(path.clone(), relay()).load(), tabs);
        let other = Registry::new(path.clone(), Some("brave".to_owned()));
        assert!(
            other.load().is_empty(),
            "another browser's tabs are not ours"
        );

        std::fs::write(&path, "not json").unwrap();
        assert!(Registry::new(path, relay()).load().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
