//! The okyra extension's JavaScript: its unit tests (extension/test/), and
//! its relay code against the real daemon. Both run with Node and skip
//! without it.

use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn node_major() -> Option<u32> {
    let out = Command::new("node").arg("--version").output().ok()?;
    let version = String::from_utf8(out.stdout).ok()?;
    version
        .trim()
        .trim_start_matches('v')
        .split('.')
        .next()?
        .parse()
        .ok()
}

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// Node 20 has WebCrypto and `node --test`.
#[test]
fn extension_unit_tests_pass() {
    if !node_major().is_some_and(|major| major >= 20) {
        eprintln!("skipped: the extension tests need Node 20 or later");
        return;
    }
    let out = Command::new("node")
        .arg("--test")
        .arg(repo("extension/test/relay.test.mjs"))
        .arg(repo("extension/test/status.test.mjs"))
        .arg(repo("extension/test/control.test.mjs"))
        .output()
        .expect("node runs");
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// An okyra daemon in extension mode on a private socket, port and config.
struct Daemon {
    socket: PathBuf,
    config: PathBuf,
    port: u16,
}

impl Daemon {
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_okyra"))
            .args(args)
            .env("OKYRA_SOCKET", &self.socket)
            .env_remove("OKYRA_AGENT")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("HERMES_SESSION_ID")
            .env("OKYRA_CONNECT", format!("extension:{}", self.port))
            .env("XDG_CONFIG_HOME", &self.config)
            .env_remove("OKYRA_GROUP")
            .env_remove("OKYRA_PROFILE")
            .env_remove("OKYRA_HEADFUL")
            .env_remove("OKYRA_CALL_TIMEOUT")
            .output()
            .expect("okyra runs")
    }

    fn stdout(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.run(&["stop", "--force"]);
        let _ = std::fs::remove_dir_all(&self.config);
    }
}

/// background.js's handshake and relay core, from extension/relay.js, in
/// Node against the real daemon. Node 22 has a WebSocket client.
#[test]
fn the_extension_relay_code_drives_the_real_daemon() {
    if !node_major().is_some_and(|major| major >= 22) {
        eprintln!("skipped: the extension peer needs Node 22 or later");
        return;
    }
    let id = format!("okyra-test-peer-{}", std::process::id());
    let daemon = Daemon {
        socket: std::env::temp_dir().join(format!("{id}.sock")),
        config: std::env::temp_dir().join(&id),
        port: TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port(),
    };
    let token = daemon.stdout(&["extension-token"]);
    let peer = Command::new("node")
        .arg(repo("crates/okyra/tests/extension_peer.mjs"))
        .arg(repo("extension/relay.js"))
        .arg(daemon.port.to_string())
        .arg(&token)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("node runs");

    let version: serde_json::Value =
        serde_json::from_str(&daemon.stdout(&["--json", "version"])).unwrap();
    assert_eq!(version["product"], "NodePeer/1");
    assert_eq!(daemon.stdout(&["--group", "Peer", "eval", "6*7"]), "42");
    daemon.stdout(&["stop", "--force"]);

    let out = peer.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && said.contains("live"),
        "{said}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
