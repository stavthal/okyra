//! `okyra skill`: prints and installs the agent skill without a daemon or
//! browser. Every test writes under a temp folder, never the real ~/.claude.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SKILL: &str = include_str!("../../../skills/okyra/SKILL.md");

/// A temp folder used as HOME, with a socket nobody listens on, so a
/// command that wrongly reached for the daemon would fail or start one here.
struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("okyra-test-skill-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_okyra"))
            .env("HOME", &self.dir)
            .env_remove("CLAUDE_CONFIG_DIR")
            .env("OKYRA_SOCKET", self.dir.join("okyra.sock"))
            .env_remove("OKYRA_CONNECT")
            .env_remove("OKYRA_PROFILE")
            .env_remove("OKYRA_HEADFUL")
            .args(args)
            .output()
            .expect("okyra runs")
    }

    fn install(&self, extra: &[&str]) -> Output {
        let dir = self.skill_dir();
        let mut args = vec!["skill", "install", "--dir", dir.to_str().unwrap()];
        args.extend_from_slice(extra);
        self.run(&args)
    }

    fn skill_dir(&self) -> PathBuf {
        self.dir.join("agent/skills/okyra")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn stdout(out: &Output) -> String {
    String::from_utf8(out.stdout.clone()).unwrap()
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn print_is_the_skill_file() {
    let sandbox = Sandbox::new("print");
    let out = sandbox.run(&["skill", "print"]);
    assert!(out.status.success());
    assert_eq!(stdout(&out), SKILL);
    assert!(out.stderr.is_empty());
    assert!(
        !sandbox.dir.join("okyra.sock").exists(),
        "no daemon started"
    );
}

#[test]
fn skill_has_frontmatter_an_agent_can_load() {
    let front = SKILL
        .strip_prefix("---\n")
        .expect("starts with frontmatter");
    let (front, _) = front.split_once("\n---\n").expect("frontmatter ends");
    assert!(front.lines().any(|l| l == "name: okyra"));
    assert!(front.lines().any(|l| l.starts_with("description: ")));
}

#[test]
fn install_writes_then_is_a_no_op() {
    let sandbox = Sandbox::new("install");
    let file = sandbox.skill_dir().join("SKILL.md");

    let first = sandbox.install(&[]);
    assert!(first.status.success(), "{first:?}");
    assert!(stdout(&first).starts_with("installed to "));
    assert_eq!(read(&file), SKILL);
    let written = std::fs::metadata(&file).unwrap().modified().unwrap();

    let second = sandbox.install(&[]);
    assert!(second.status.success());
    assert!(stdout(&second).starts_with("up to date: "));
    assert_eq!(
        std::fs::metadata(&file).unwrap().modified().unwrap(),
        written
    );
}

#[test]
fn changed_file_is_kept_without_force() {
    let sandbox = Sandbox::new("force");
    let file = sandbox.skill_dir().join("SKILL.md");
    std::fs::create_dir_all(sandbox.skill_dir()).unwrap();
    std::fs::write(&file, "my own notes\n").unwrap();

    let refused = sandbox.install(&[]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("--force"));
    assert_eq!(read(&file), "my own notes\n");

    let forced = sandbox.install(&["--force"]);
    assert!(forced.status.success());
    assert_eq!(read(&file), SKILL);
}

#[test]
fn install_defaults_to_the_claude_skills_folder() {
    let sandbox = Sandbox::new("default");
    let out = sandbox.run(&["skill", "install"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        read(&sandbox.dir.join(".claude/skills/okyra/SKILL.md")),
        SKILL
    );
}

/// The Claude Code plugin ships its own copy of the skill; it must match.
#[test]
fn the_plugin_carries_the_same_skill() {
    let plugin = include_str!("../../../plugin/skills/okyra/SKILL.md");
    assert!(
        plugin == SKILL,
        "plugin/skills/okyra/SKILL.md differs: cp skills/okyra/SKILL.md plugin/skills/okyra/"
    );
}
