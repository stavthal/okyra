//! `okyra setup <agent>` end to end, against a fake agent CLI on PATH that
//! records what it was asked. Every test runs under a temp HOME.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

const SKILL: &str = include_str!("../../../skills/okyra/SKILL.md");

struct Sandbox {
    home: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Self {
        let home =
            std::env::temp_dir().join(format!("okyra-test-setup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bin")).unwrap();
        Self { home }
    }

    /// A fake agent CLI that logs its arguments, one call per line. Its
    /// `config get` succeeds only when `exists` is true.
    fn fake_cli(&self, name: &str, exists: bool) {
        let path = self.home.join("bin").join(name);
        let get_exit = if exists { 0 } else { 1 };
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\necho \"$*\" >> \"$HOME/calls.log\"\n\
                 [ \"$2\" = get ] && exit {get_exit}\nexit 0\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_okyra"))
            .env("HOME", &self.home)
            .env("PATH", self.home.join("bin"))
            .env_remove("HERMES_HOME")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("OKYRA_CONNECT")
            .env_remove("OKYRA_PROFILE")
            .args(args)
            .output()
            .expect("okyra runs")
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.home.join("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    fn skill(&self, rel: &str) -> Option<String> {
        std::fs::read_to_string(self.home.join(rel).join("SKILL.md")).ok()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

#[test]
fn hermes_setup_writes_the_entry_and_the_skill() {
    let sb = Sandbox::new("hermes");
    sb.fake_cli("hermes", false);
    let out = sb.run(&[
        "setup",
        "hermes",
        "--connect",
        "extension",
        "--profile",
        "Work",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let calls = sb.calls();
    assert_eq!(calls[0], "config get mcp_servers.okyra");
    let set = calls[1]
        .strip_prefix("config set mcp_servers.okyra ")
        .unwrap();
    let entry: serde_json::Value = serde_json::from_str(set).unwrap();
    assert_eq!(entry["command"], env!("CARGO_BIN_EXE_okyra"));
    assert_eq!(entry["args"], serde_json::json!(["mcp"]));
    assert_eq!(entry["env"]["OKYRA_AGENT"], "hermes");
    assert_eq!(entry["env"]["OKYRA_CONNECT"], "extension");
    assert_eq!(entry["env"]["OKYRA_PROFILE"], "Work");
    assert_eq!(entry["timeout"], 7200);
    assert_eq!(sb.skill(".hermes/skills/okyra").as_deref(), Some(SKILL));
}

#[test]
fn hermes_setup_keeps_an_existing_entry_unless_forced() {
    let sb = Sandbox::new("hermes-kept");
    sb.fake_cli("hermes", true);
    let out = sb.run(&["setup", "hermes"]);
    assert!(out.status.success());
    assert_eq!(sb.calls(), vec!["config get mcp_servers.okyra"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("kept it"));
    assert_eq!(sb.skill(".hermes/skills/okyra").as_deref(), Some(SKILL));

    let out = sb.run(&["setup", "hermes", "--force"]);
    assert!(out.status.success());
    assert!(sb.calls()[1].starts_with("config set mcp_servers.okyra "));
}

#[test]
fn print_changes_nothing() {
    let sb = Sandbox::new("print");
    sb.fake_cli("claude", false);
    let out = sb.run(&["setup", "claude", "--print"]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with("claude mcp add --scope user okyra -- "));
    assert!(text.contains("okyra skill install --dir "));
    assert!(sb.calls().is_empty());
    assert_eq!(sb.skill(".claude/skills/okyra"), None);
}

#[test]
fn a_missing_agent_cli_fails_with_the_command_to_run() {
    let sb = Sandbox::new("missing");
    let out = sb.run(&["setup", "codex"]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("run it yourself: codex mcp add okyra --env OKYRA_AGENT=codex -- "),
        "{err}"
    );
    assert_eq!(sb.skill(".agents/skills/okyra"), None);
}

#[test]
fn json_prints_mcp_servers_for_any_agent() {
    let sb = Sandbox::new("json");
    let out = sb.run(&["setup", "json"]);
    assert!(out.status.success());
    let config: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        config["mcpServers"]["okyra"]["args"],
        serde_json::json!(["mcp"])
    );
    assert_eq!(config["mcpServers"]["okyra"]["env"], serde_json::json!({}));
}
