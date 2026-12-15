//! `okyra setup <agent>`: adds okyra's MCP server to an agent through the
//! agent's own CLI, and puts the skill in the folder that agent reads.
//! Cuts setup time: one command instead of hand edited config per agent.

use std::path::PathBuf;

use serde_json::{Map, Value, json};

/// The MCP server name every agent sees.
pub const NAME: &str = "okyra";

/// Seconds Hermes lets one okyra call run. `okyra_handoff` waits for the
/// person, and Hermes's own default would cut that wait short.
const HERMES_TIMEOUT_SECS: u64 = 7200;

#[derive(Clone, Copy, PartialEq, Eq, Debug, clap::ValueEnum)]
pub enum Agent {
    /// Hermes Agent: `hermes config set mcp_servers.okyra`, skill in $HERMES_HOME/skills.
    Hermes,
    /// Claude Code: `claude mcp add --scope user`, skill in ~/.claude/skills.
    Claude,
    /// Codex CLI: `codex mcp add`, skill in ~/.agents/skills.
    Codex,
    /// Print the `mcpServers` JSON that Cursor, Windsurf, Cline, Claude
    /// Desktop and most other agents take. Changes nothing.
    Json,
}

impl Agent {
    /// The agent's name in OKYRA_AGENT, so its pages stay apart from other
    /// agents' pages. Hermes filters its MCP servers' env, so its
    /// HERMES_SESSION_ID never reaches okyra, and Codex has no session
    /// variable okyra reads: without a name both would share pages.
    /// Claude Code gets none: OKYRA_AGENT would win over its
    /// CLAUDE_CODE_SESSION_ID. Json leaves the name to the person.
    pub fn label(self) -> Option<&'static str> {
        match self {
            Agent::Hermes => Some("hermes"),
            Agent::Codex => Some("codex"),
            Agent::Claude | Agent::Json => None,
        }
    }
}

/// How the agent starts `okyra mcp`.
#[derive(Debug, PartialEq, Eq)]
pub struct Server {
    pub command: String,
    pub env: Vec<(String, String)>,
}

impl Server {
    /// `connect` and `profile` fill OKYRA_CONNECT and OKYRA_PROFILE when set.
    pub fn new(
        command: String,
        agent: Agent,
        connect: Option<String>,
        profile: Option<String>,
    ) -> Self {
        let mut env: Vec<(String, String)> = agent
            .label()
            .map(|name| ("OKYRA_AGENT".to_string(), name.to_string()))
            .into_iter()
            .collect();
        let set = |key: &str, value: Option<String>| {
            value
                .filter(|v| !v.is_empty())
                .map(|v| (key.to_string(), v))
        };
        env.extend(set("OKYRA_CONNECT", connect));
        env.extend(set("OKYRA_PROFILE", profile));
        Server { command, env }
    }

    fn env_object(&self) -> Map<String, Value> {
        self.env
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect()
    }

    /// One server entry in the `mcpServers` shape.
    pub fn entry(&self) -> Value {
        json!({ "command": self.command, "args": ["mcp"], "env": self.env_object() })
    }

    /// `{"mcpServers": {"okyra": ...}}`, for agents configured by JSON file.
    pub fn mcp_servers_json(&self) -> Value {
        json!({ "mcpServers": { NAME: self.entry() } })
    }

    /// Hermes's entry: the same plus a long call timeout, and on.
    pub fn hermes_entry(&self) -> Value {
        let mut entry = self.entry();
        entry["timeout"] = json!(HERMES_TIMEOUT_SECS);
        entry["enabled"] = json!(true);
        entry
    }
}

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

/// The command that writes the server into the agent's config. None for Json.
pub fn add_command(agent: Agent, server: &Server) -> Option<Vec<String>> {
    let env_flags = |flag: &str| {
        server
            .env
            .iter()
            .flat_map(|(k, v)| [flag.to_string(), format!("{k}={v}")])
            .collect::<Vec<_>>()
    };
    let tail = [String::from("--"), server.command.clone(), "mcp".into()];
    match agent {
        Agent::Hermes => Some(vec![
            "hermes".into(),
            "config".into(),
            "set".into(),
            format!("mcp_servers.{NAME}"),
            server.hermes_entry().to_string(),
        ]),
        // The name goes before -e: Claude's -e takes many values and would
        // swallow it.
        Agent::Claude => {
            let mut cmd = strings(&["claude", "mcp", "add", "--scope", "user", NAME]);
            cmd.extend(env_flags("-e"));
            cmd.extend(tail);
            Some(cmd)
        }
        Agent::Codex => {
            let mut cmd = strings(&["codex", "mcp", "add", NAME]);
            cmd.extend(env_flags("--env"));
            cmd.extend(tail);
            Some(cmd)
        }
        Agent::Json => None,
    }
}

/// The command that removes an existing entry before `--force` adds it
/// again. Hermes needs none: `config set` replaces the entry.
pub fn remove_command(agent: Agent) -> Option<Vec<String>> {
    match agent {
        Agent::Claude => Some(strings(&[
            "claude", "mcp", "remove", "--scope", "user", NAME,
        ])),
        Agent::Codex => Some(strings(&["codex", "mcp", "remove", NAME])),
        Agent::Hermes | Agent::Json => None,
    }
}

/// The command whose success means Hermes already has an okyra entry.
/// Hermes's `config set` overwrites silently, so setup asks first.
pub fn hermes_exists_command() -> Vec<String> {
    vec![
        "hermes".into(),
        "config".into(),
        "get".into(),
        format!("mcp_servers.{NAME}"),
    ]
}

/// Where the agent reads the okyra skill. `var` looks up an environment
/// variable, so tests need not change the process environment.
pub fn skill_dir(agent: Agent, var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let set = |key: &str| var(key).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = set("HOME");
    let base = match agent {
        Agent::Hermes => set("HERMES_HOME").or_else(|| home.map(|h| h.join(".hermes")))?,
        Agent::Claude => set("CLAUDE_CONFIG_DIR").or_else(|| home.map(|h| h.join(".claude")))?,
        Agent::Codex => home?.join(".agents"),
        Agent::Json => return None,
    };
    Some(base.join("skills").join(NAME))
}

/// A command as one line a person can paste into a shell.
pub fn shell_line(cmd: &[String]) -> String {
    cmd.iter()
        .map(|part| {
            let plain = !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./=:@".contains(c));
            if plain {
                part.clone()
            } else {
                format!("'{}'", part.replace('\'', r"'\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(agent: Agent) -> Server {
        Server::new(
            "/usr/local/bin/okyra".into(),
            agent,
            Some("extension".into()),
            Some("Work".into()),
        )
    }

    #[test]
    fn names_the_agent_and_keeps_only_given_browser_settings() {
        let s = Server::new("okyra".into(), Agent::Codex, None, Some(String::new()));
        assert_eq!(s.env, vec![("OKYRA_AGENT".into(), "codex".into())]);
        assert_eq!(
            server(Agent::Hermes).env,
            vec![
                ("OKYRA_AGENT".into(), "hermes".into()),
                ("OKYRA_CONNECT".into(), "extension".into()),
                ("OKYRA_PROFILE".into(), "Work".into()),
            ]
        );
    }

    #[test]
    fn claude_keeps_its_own_session_as_the_agent() {
        // OKYRA_AGENT would win over CLAUDE_CODE_SESSION_ID and put every
        // Claude session on the same pages.
        let s = Server::new("okyra".into(), Agent::Claude, None, None);
        assert_eq!(s.env, vec![]);
    }

    #[test]
    fn hermes_sets_the_whole_entry_with_a_long_timeout() {
        let cmd = add_command(Agent::Hermes, &server(Agent::Hermes)).unwrap();
        assert_eq!(
            cmd[..4],
            strings(&["hermes", "config", "set", "mcp_servers.okyra"])
        );
        let entry: Value = serde_json::from_str(&cmd[4]).unwrap();
        assert_eq!(
            entry,
            json!({
                "command": "/usr/local/bin/okyra",
                "args": ["mcp"],
                "env": { "OKYRA_AGENT": "hermes", "OKYRA_CONNECT": "extension", "OKYRA_PROFILE": "Work" },
                "timeout": 7200,
                "enabled": true,
            })
        );
    }

    #[test]
    fn claude_puts_the_name_before_its_many_valued_env_flag() {
        let cmd = add_command(Agent::Claude, &server(Agent::Claude)).unwrap();
        assert_eq!(
            shell_line(&cmd),
            "claude mcp add --scope user okyra \
             -e OKYRA_CONNECT=extension -e OKYRA_PROFILE=Work -- /usr/local/bin/okyra mcp"
        );
    }

    #[test]
    fn codex_adds_with_env_flags() {
        let cmd = add_command(Agent::Codex, &server(Agent::Codex)).unwrap();
        assert_eq!(
            shell_line(&cmd),
            "codex mcp add okyra --env OKYRA_AGENT=codex --env OKYRA_CONNECT=extension \
             --env OKYRA_PROFILE=Work -- /usr/local/bin/okyra mcp"
        );
    }

    #[test]
    fn json_runs_nothing_and_prints_mcp_servers() {
        let s = server(Agent::Json);
        assert_eq!(add_command(Agent::Json, &s), None);
        assert_eq!(
            s.mcp_servers_json()["mcpServers"]["okyra"]["args"],
            json!(["mcp"])
        );
        assert_eq!(
            s.mcp_servers_json()["mcpServers"]["okyra"]["env"],
            json!({ "OKYRA_CONNECT": "extension", "OKYRA_PROFILE": "Work" })
        );
    }

    #[test]
    fn force_removes_first_except_for_hermes() {
        assert_eq!(remove_command(Agent::Hermes), None);
        assert_eq!(
            shell_line(&remove_command(Agent::Claude).unwrap()),
            "claude mcp remove --scope user okyra"
        );
        assert_eq!(
            shell_line(&remove_command(Agent::Codex).unwrap()),
            "codex mcp remove okyra"
        );
    }

    #[test]
    fn skill_goes_where_each_agent_reads_skills() {
        let home = |key: &str| (key == "HOME").then(|| "/home/ana".to_string());
        let dir = |agent| skill_dir(agent, home).map(|p| p.display().to_string());
        assert_eq!(
            dir(Agent::Hermes).unwrap(),
            "/home/ana/.hermes/skills/okyra"
        );
        assert_eq!(
            dir(Agent::Claude).unwrap(),
            "/home/ana/.claude/skills/okyra"
        );
        assert_eq!(dir(Agent::Codex).unwrap(), "/home/ana/.agents/skills/okyra");
        assert_eq!(dir(Agent::Json), None);

        let custom = |key: &str| match key {
            "HERMES_HOME" => Some("/srv/hermes".to_string()),
            "HOME" => Some("/home/ana".to_string()),
            _ => None,
        };
        assert_eq!(
            skill_dir(Agent::Hermes, custom)
                .unwrap()
                .display()
                .to_string(),
            "/srv/hermes/skills/okyra"
        );
    }

    #[test]
    fn shell_line_quotes_json_and_spaces() {
        let cmd = strings(&["hermes", "set", r#"{"a": "it's"}"#]);
        assert_eq!(shell_line(&cmd), r#"hermes set '{"a": "it'\''s"}'"#);
    }
}
