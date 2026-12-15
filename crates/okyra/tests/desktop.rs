//! Desktop control through the real binary and daemon, with no app and no
//! Accessibility grant needed: the rules answer before any AX call.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("okyra-desk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn okyra(&self, args: &[&str], apps: Option<&str>) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_okyra"));
        cmd.args(args)
            .env("OKYRA_SOCKET", self.dir.join("d.sock"))
            .env("XDG_CONFIG_HOME", self.dir.join("config"))
            // No helper app: the test daemon serves desktop steps itself.
            .env("OKYRA_HELPER", "")
            .env_remove("OKYRA_CONNECT")
            .env_remove("OKYRA_PROFILE")
            .env_remove("OKYRA_AGENT")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("HERMES_SESSION_ID");
        match apps {
            Some(apps) => cmd.env("OKYRA_APPS", apps),
            None => cmd.env_remove("OKYRA_APPS"),
        };
        cmd.output().unwrap()
    }

    fn off_file(&self) -> PathBuf {
        self.dir.join("config/okyra/desktop-off")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = self.okyra(&["stop", "--force"], None);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn the_off_switch_stops_desktop_steps_until_it_is_on_again() {
    let s = Sandbox::new("off");
    assert!(s.okyra(&["desktop", "off"], None).status.success());
    assert!(Path::new(&s.off_file()).exists());

    let out = s.okyra(&["app", "TextEdit", "snapshot"], None);
    assert!(!out.status.success());
    let said = stderr(&out);
    #[cfg(target_os = "macos")]
    assert!(
        said.contains("desktop control is off on this Mac"),
        "{said}"
    );
    #[cfg(not(target_os = "macos"))]
    assert!(said.contains("desktop control needs macOS"), "{said}");

    assert!(s.okyra(&["desktop", "on"], None).status.success());
    assert!(!s.off_file().exists());
    let said = stderr(&s.okyra(&["app", "TextEdit", "snapshot"], None));
    assert!(!said.contains("desktop control is off"), "{said}");
}

#[cfg(target_os = "macos")]
#[test]
fn a_terminal_is_refused_even_when_the_allowlist_names_it() {
    let s = Sandbox::new("deny");
    let said = stderr(&s.okyra(&["app", "Terminal", "open"], Some("Terminal")));
    assert!(said.contains("okyra never drives Terminal"), "{said}");
    let said = stderr(&s.okyra(&["app", "Finder", "open"], Some("Mail,Notes")));
    assert!(
        said.contains("Finder is not in this agent's OKYRA_APPS (Mail, Notes)"),
        "{said}"
    );
}
