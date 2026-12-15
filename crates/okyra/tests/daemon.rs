//! Drives the real `okyra` binary against its own daemon on a private socket.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use okyra_cdp::fake_browser::FakeBrowser;

struct Okyra {
    socket: PathBuf,
    /// The browser to attach to; None starts a throwaway one.
    connect: Option<String>,
}

impl Okyra {
    fn new(name: &str) -> Self {
        let socket =
            std::env::temp_dir().join(format!("okyra-test-{name}-{}.sock", std::process::id()));
        Self {
            socket,
            connect: None,
        }
    }

    /// The okyra binary on the private socket. The person's own settings
    /// are stripped, so `cargo test` in a shell with OKYRA_CONNECT exported
    /// never attaches to their browser.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_okyra"));
        command
            .args(args)
            .env("OKYRA_SOCKET", &self.socket)
            .env_remove("OKYRA_CONNECT")
            .env_remove("OKYRA_PROFILE")
            .env_remove("OKYRA_HEADFUL")
            .env_remove("OKYRA_CALL_TIMEOUT")
            .env_remove("OKYRA_IDLE_SECS")
            .env_remove("OKYRA_FILTER")
            .env_remove("OKYRA_READY")
            .env_remove("OKYRA_USER_DATA_DIR")
            .env_remove("OKYRA_AGENT")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("HERMES_SESSION_ID");
        if let Some(connect) = &self.connect {
            command.env("OKYRA_CONNECT", connect);
        }
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("okyra runs")
    }

    fn run_with_stdin(&self, args: &[&str], input: &str) -> Output {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("okyra runs");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    fn stdout(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Okyra {
    fn drop(&mut self) {
        let _ = self.run(&["stop", "--force"]);
    }
}

#[test]
fn starts_on_demand_and_reuses_one_daemon() {
    let okyra = Okyra::new("reuse");
    assert_eq!(okyra.stdout(&["ping"]).trim(), "pong");

    let first: serde_json::Value =
        serde_json::from_str(&okyra.stdout(&["--json", "status"])).unwrap();
    assert_eq!(
        first["browser_started"], false,
        "ping must not start the browser"
    );

    if okyra_engine::cdp::find_chromium().is_some() {
        let version: serde_json::Value =
            serde_json::from_str(&okyra.stdout(&["--json", "version"])).unwrap();
        assert!(version["product"].is_string());
    }

    let second: serde_json::Value =
        serde_json::from_str(&okyra.stdout(&["--json", "status"])).unwrap();
    assert_eq!(
        first["pid"], second["pid"],
        "every call reaches the same daemon"
    );
}

#[test]
fn an_auto_started_daemon_exits_after_its_idle_time() {
    let okyra = Okyra::new("idle");
    let out = okyra
        .command(&["ping"])
        .env("OKYRA_IDLE_SECS", "1")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "pong");
    assert!(okyra.socket.exists(), "the first call starts the daemon");
    // The daemon looks at its idle time every 5 s.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while okyra.socket.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    assert!(
        !okyra.socket.exists(),
        "an idle daemon exits and removes its socket"
    );
    assert_eq!(okyra.stdout(&["stop"]).trim(), "not running");
}

/// A handoff can wait far longer than the idle time, as when the person
/// takes 10 minutes over a sign in. The daemon must not exit under it.
#[test]
fn a_daemon_does_not_exit_while_a_long_call_runs() {
    if okyra_engine::cdp::find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let okyra = Okyra::new("busy");
    let home = serve_site();
    let started = okyra
        .command(&["goto", &home])
        .env("OKYRA_IDLE_SECS", "1")
        .output()
        .unwrap();
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    // The daemon looks at its idle time every 5 s, so 12 s spans two looks.
    let out = okyra.run(&[
        "handoff",
        "Sign in, then click Done",
        "--timeout-ms",
        "12000",
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("did not finish"),
        "the handoff ends on its own timeout, not a dead daemon: {stderr}"
    );
}

/// A handoff whose agent was stopped (its background command killed) ends
/// at once, so it leaves no waiting overlay and no busy tab behind.
#[test]
fn a_call_ends_when_its_client_goes_away() {
    if okyra_engine::cdp::find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let okyra = Okyra::new("gone");
    let home = serve_site();
    okyra.stdout(&["goto", &home]);
    let mut handoff = okyra
        .command(&[
            "handoff",
            "Sign in, then click Done",
            "--timeout-ms",
            "60000",
        ])
        .spawn()
        .unwrap();
    let running = || -> u64 {
        let status: serde_json::Value =
            serde_json::from_str(&okyra.stdout(&["--json", "status"])).unwrap();
        status["calls_running"].as_u64().unwrap()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while running() == 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(running(), 1, "the handoff runs");
    handoff.kill().unwrap();
    handoff.wait().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while running() > 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(running(), 0, "the handoff ended with its client");
    let overlay = okyra.stdout(&["eval", "!!document.querySelector('okyra-handoff')"]);
    assert_eq!(overlay.trim(), "false", "its overlay is gone");
}

#[test]
fn stop_without_daemon_does_not_start_one() {
    let okyra = Okyra::new("stop");
    assert_eq!(okyra.stdout(&["stop"]).trim(), "not running");
    assert!(!okyra.socket.exists());
}

#[test]
fn runs_a_plan_from_stdin_and_fails_with_its_status() {
    if okyra_engine::cdp::find_chromium().is_none() {
        return;
    }
    let okyra = Okyra::new("plan");
    let login = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../okyra-engine/tests/fixtures/login.html");
    let plan = serde_json::json!({ "steps": [
        { "action": "goto", "url": format!("file://{}", login.display()) },
        { "action": "type", "target": "#user", "text": "ana@example.com" },
        { "action": "click", "target": "#login" },
        { "action": "text", "target": "#hello", "name": "greeting" },
    ]});
    let out = okyra.run_with_stdin(&["run", "-"], &plan.to_string());
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["results"]["greeting"], "Welcome ana@example.com");

    let broken = r#"{ "steps": [{ "action": "press", "key": "NotAKey" }] }"#;
    let out = okyra.run_with_stdin(&["run", "-"], broken);
    assert!(!out.status.success(), "a failed plan exits non zero");
    let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["failed"]["error"], "unknown key \"NotAKey\"");
}

#[test]
fn status_outside_extension_mode_says_so_and_starts_no_browser() {
    let okyra = Okyra::new("status-noop");
    let out = Command::new(env!("CARGO_BIN_EXE_okyra"))
        .args(["status", "waiting", "Click Create"])
        .env("OKYRA_SOCKET", &okyra.socket)
        .env_remove("OKYRA_CONNECT")
        .output()
        .expect("okyra runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("only in extension mode"), "{said}");

    let status: serde_json::Value =
        serde_json::from_str(&okyra.stdout(&["--json", "status"])).unwrap();
    assert_eq!(status["browser_started"], false);
}

#[test]
fn ping_and_status_see_a_dead_link_and_the_next_call_repairs_it() {
    // A fake browser on a private port, never the person's own.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let fake = runtime.block_on(FakeBrowser::start());
    let mut okyra = Okyra::new("repair");
    okyra.connect = Some(fake.url());

    assert_eq!(okyra.stdout(&["eval", "document.title"]).trim(), "ok");
    let status: serde_json::Value =
        serde_json::from_str(&okyra.stdout(&["--json", "status"])).unwrap();
    assert_eq!(status["link"], "ok", "{status}");
    assert_eq!(okyra.stdout(&["ping"]).trim(), "pong");

    fake.drop_sockets();
    let ping = okyra.run(&["ping"]);
    assert!(!ping.status.success(), "ping fails on a dead link");
    assert!(
        String::from_utf8_lossy(&ping.stderr).contains("link is dead"),
        "{}",
        String::from_utf8_lossy(&ping.stderr)
    );
    let status: serde_json::Value =
        serde_json::from_str(&okyra.stdout(&["--json", "status"])).unwrap();
    assert_eq!(status["link"], "dead", "{status}");

    // No restart and no stop: the daemon attaches again on its own.
    assert_eq!(okyra.stdout(&["eval", "document.title"]).trim(), "ok");
    let after: serde_json::Value =
        serde_json::from_str(&okyra.stdout(&["--json", "status"])).unwrap();
    assert_eq!(after["link"], "ok", "{after}");
    assert_eq!(after["repairs"], 1, "{after}");
    assert_eq!(after["pid"], status["pid"], "same daemon");
    assert_eq!(fake.sockets(), 2);
}

/// A home page that links to an article, served from a thread.
fn serve_site() -> String {
    use std::io::{Read, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).into_owned();
            let path = request.split_whitespace().nth(1).unwrap_or("/");
            let body = if path == "/article" {
                "<!doctype html><title>Story</title><nav><a href=/>Home</a> <a href=/world>World</a></nav>\
                 <article><h1>Rust ships faster builds</h1>\
                 <p>The Rust project released a new edition today. Compile times dropped by a third on large \
                 workspaces, according to the release notes published by the compiler team this morning.</p>\
                 <p>Developers who tried the beta reported smaller binaries and clearer error messages. The team \
                 said the work took two years and involved more than four hundred contributors worldwide.</p>\
                 <p>The next release is planned for the spring, with a focus on async closures and tooling.</p>\
                 </article><footer>Copyright Example News</footer>"
            } else {
                "<!doctype html><title>Home</title><a href=/article>Read the story</a>"
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    format!("http://{addr}/")
}

#[test]
fn the_cli_browses_with_numbered_refs_plain_text_and_json() {
    if okyra_engine::cdp::find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let okyra = Okyra::new("browse");
    let home = serve_site();

    let went = okyra.stdout(&["goto", &home]);
    assert!(
        went.contains("title: Home"),
        "plain text by default: {went}"
    );

    let snap = okyra.stdout(&["snapshot", "--compact"]);
    assert!(snap.contains("link \"Read the story\" @e1"), "{snap}");

    okyra.stdout(&["click", "1"]);
    let read = okyra.stdout(&["read"]);
    assert!(read.contains("Compile times dropped by a third"), "{read}");
    assert!(
        !read.contains("Copyright Example News"),
        "the footer is dropped: {read}"
    );
    assert!(!read.contains("World"), "the menu is dropped: {read}");

    let back = okyra.stdout(&["back"]);
    assert!(back.contains("title: Home"), "{back}");

    let tabs = okyra.stdout(&["tabs"]);
    assert!(tabs.contains("p1") && tabs.contains(&home), "{tabs}");

    let json: serde_json::Value =
        serde_json::from_str(&okyra.stdout(&["--json", "goto", &format!("{home}article")]))
            .unwrap();
    assert_eq!(json["title"], "Story");
}
