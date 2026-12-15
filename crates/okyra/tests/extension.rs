//! Drives the real `okyra` binary in extension mode (`OKYRA_CONNECT=extension`)
//! against a fake okyra extension over a WebSocket: no browser, no remote
//! debugging port, no prompt.

use std::collections::HashSet;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use okyra_cdp::relay::fake::FakeExtension;
use serde_json::{Value, json};

struct Daemon {
    socket: PathBuf,
    config: PathBuf,
    relay: SocketAddr,
}

impl Daemon {
    fn new(name: &str) -> Self {
        let id = format!("okyra-test-ext-{name}-{}", std::process::id());
        let free = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        Self {
            socket: std::env::temp_dir().join(format!("{id}.sock")),
            config: std::env::temp_dir().join(id),
            relay: free.local_addr().unwrap(),
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_okyra"));
        command
            .args(args)
            .env("OKYRA_SOCKET", &self.socket)
            .env_remove("OKYRA_AGENT")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("HERMES_SESSION_ID")
            .env("OKYRA_CONNECT", format!("extension:{}", self.relay.port()))
            // Keeps the token and licence records out of the real home.
            .env("XDG_CONFIG_HOME", &self.config)
            .env_remove("OKYRA_GROUP")
            .env_remove("OKYRA_PROFILE")
            .env_remove("OKYRA_HEADFUL")
            .env_remove("OKYRA_CALL_TIMEOUT");
        command
    }

    fn stdout(&self, mut command: Command) -> String {
        let out: Output = command.output().expect("okyra runs");
        assert!(
            out.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn run(&self, args: &[&str]) -> String {
        self.stdout(self.command(args))
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.command(&["stop", "--force"]).output();
        let _ = std::fs::remove_dir_all(&self.config);
    }
}

/// Every command the fake extension got, across reconnects.
type Log = Arc<Mutex<Vec<Value>>>;

/// Connects as soon as the relay listens (the daemon starts it on first
/// use), then answers like a browser with one tab per Target.createTarget.
/// Like an extension after a browser restart, it knows only the tabs and
/// sessions it handed out itself. A navigation to a URL with `cancel-me`
/// acts as Cancel on the debugging bar: the session goes, the tab stays.
/// After a navigation to a URL with `taken-<n>` the person has the tab for
/// the next n Okyra.control asks; with `taken-always`, for good.
fn fake_extension(
    rt: &tokio::runtime::Runtime,
    relay: SocketAddr,
    token: &str,
    log: Log,
) -> tokio::task::JoinHandle<()> {
    fake_extension_version(rt, relay, token, log, true)
}

/// Like `fake_extension`; with `shows_status` false it answers
/// Okyra.status as an extension older than 0.4.0 does.
fn fake_extension_version(
    rt: &tokio::runtime::Runtime,
    relay: SocketAddr,
    token: &str,
    log: Log,
    shows_status: bool,
) -> tokio::task::JoinHandle<()> {
    let token = token.to_owned();
    rt.spawn(async move {
        let extension = loop {
            match FakeExtension::connect(relay, &token).await {
                Ok(extension) => break extension,
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        };
        let (mut known, mut targets) = (HashSet::new(), HashSet::new());
        // Set while a password manager's menu, another extension's frame,
        // is in the tab: Chrome refuses to attach to it then.
        let mut menu_open = false;
        extension
            .serve(move |command, events| {
                let mut log = log.lock().unwrap();
                log.push(command.clone());
                let tabs = log
                    .iter()
                    .filter(|c| c["method"] == "Target.createTarget")
                    .count();
                if let Some(session) = command["sessionId"].as_str()
                    && !known.contains(session)
                {
                    return Err(
                        json!({ "code": -32001, "message": "Session with given id not found" }),
                    );
                }
                Ok(match command["method"].as_str().unwrap_or_default() {
                    "Browser.getVersion" => json!({
                        "protocolVersion": "1.3",
                        "product": "FakeBrave/1.0",
                        "userAgent": "Mozilla/5.0 Chrome/1.0",
                    }),
                    "Target.createTarget" => {
                        targets.insert(format!("T{tabs}"));
                        json!({ "targetId": format!("T{tabs}") })
                    }
                    "Target.getTargets" => {
                        let infos: Vec<Value> = targets
                            .iter()
                            .map(|t| json!({ "targetId": t, "type": "page", "url": "about:blank" }))
                            .collect();
                        json!({ "targetInfos": infos })
                    }
                    "Target.attachToTarget" => {
                        let target = command["params"]["targetId"].as_str().unwrap();
                        if !targets.contains(target) {
                            return Err(json!({ "code": -32602, "message": "No target with given id found" }));
                        }
                        if std::mem::take(&mut menu_open) {
                            return Err(json!({ "code": -32000, "message": "Cannot access a chrome-extension:// URL of different extension" }));
                        }
                        let session = format!("S-{target}");
                        known.insert(session.clone());
                        json!({ "sessionId": session })
                    }
                    "Page.navigate"
                        if command["params"]["url"]
                            .as_str()
                            .is_some_and(|url| url.contains("cancel-me") || url.contains("pw-menu")) =>
                    {
                        menu_open = command["params"]["url"].as_str().unwrap().contains("pw-menu");
                        let session = command["sessionId"].as_str().unwrap().to_owned();
                        known.remove(&session);
                        let target = session.trim_start_matches("S-").to_owned();
                        events.push(json!({ "method": "Target.detachedFromTarget", "params": {
                            "sessionId": session, "targetId": target, "reason": "canceled_by_user",
                        }}));
                        // A loader id: okyra waits for a load that never comes.
                        json!({ "frameId": target, "loaderId": "L1" })
                    }
                    "Okyra.status" | "Okyra.handoffDone" if !shows_status => {
                        return Err(json!({ "code": -32601, "message": "not available through the okyra extension" }));
                    }
                    "Okyra.control" => {
                        let last_goto = log.iter().rposition(|c| c["method"] == "Page.navigate");
                        let url = last_goto.map_or("", |at| log[at]["params"]["url"].as_str().unwrap_or_default());
                        let asked = log[last_goto.unwrap_or(0)..]
                            .iter()
                            .filter(|c| c["method"] == "Okyra.control")
                            .count();
                        let polls = url.split("taken-").nth(1).map(|n| n.parse().unwrap_or(usize::MAX));
                        if polls.is_some_and(|polls| asked <= polls) {
                            json!({ "control": "human", "idle_ms": 1200, "back_in_ms": 6800 })
                        } else {
                            json!({ "control": "agent" })
                        }
                    }
                    // The person clicks Done once okyra has asked twice.
                    "Okyra.handoffDone" => {
                        let asked = log.iter().filter(|c| c["method"] == "Okyra.handoffDone").count();
                        json!({ "done": asked > 2 })
                    }
                    "Runtime.evaluate" if command["params"]["expression"] == "6*7" => {
                        json!({ "result": { "type": "number", "value": 42 } })
                    }
                    "Runtime.evaluate"
                        if command["params"]["expression"]
                            .as_str()
                            .is_some_and(|e| e.contains("function fillUnfocused")) =>
                    {
                        json!({ "result": { "type": "boolean", "value": true } })
                    }
                    "Runtime.evaluate" => json!({ "result": { "type": "undefined" } }),
                    "Page.createIsolatedWorld" => json!({ "executionContextId": 7 }),
                    _ => json!({}),
                })
            })
            .await;
    })
}

fn sent(log: &Log, method: &str) -> Vec<Value> {
    log.lock()
        .unwrap()
        .iter()
        .filter(|c| c["method"] == method)
        .map(|c| c["params"].clone())
        .collect()
}

#[test]
fn drives_the_browser_through_the_extension_with_tab_groups() {
    let daemon = Daemon::new("relay");
    let rt = tokio::runtime::Runtime::new().unwrap();

    let token = daemon.run(&["extension-token"]);
    assert_eq!(token.len(), 64);
    assert_eq!(
        daemon.run(&["extension-token"]),
        token,
        "made once, then reused"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = daemon.config.join("okyra/extension-token");
        let mode = std::fs::metadata(file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let log = Log::default();
    let first = fake_extension(&rt, daemon.relay, &token, log.clone());

    let version: Value = serde_json::from_str(&daemon.run(&["--json", "version"])).unwrap();
    assert_eq!(version["product"], "FakeBrave/1.0");
    let status: Value = serde_json::from_str(&daemon.run(&["--json", "status"])).unwrap();
    assert_eq!(
        status["connect"],
        format!("extension:{}", daemon.relay.port())
    );

    // A new tab opens in the named group, through Target.createTarget.
    assert_eq!(
        daemon.run(&["--group", "Akova accounts", "eval", "6*7"]),
        "42"
    );
    assert_eq!(
        sent(&log, "Target.createTarget"),
        [json!({ "url": "about:blank", "group": "Akova accounts" })]
    );
    let enabled: Vec<Value> = sent(&log, "Emulation.setFocusEmulationEnabled");
    assert_eq!(
        enabled,
        [json!({ "enabled": true })],
        "a background tab keeps drawing"
    );

    // A later call with another group moves the tab; one with none leaves it.
    let mut command = daemon.command(&["eval", "6*7"]);
    command.env("OKYRA_GROUP", "Invoices");
    assert_eq!(daemon.stdout(command), "42");
    assert_eq!(daemon.run(&["eval", "6*7"]), "42");
    assert_eq!(
        sent(&log, "Okyra.groupTarget"),
        [json!({ "targetId": "T1", "group": "Invoices" })]
    );

    // A plan names its own group.
    let plan = json!({ "group": "Plan group", "page": "p2", "steps": [
        { "action": "evaluate", "expression": "6*7", "name": "answer" },
    ]});
    let mut child = daemon
        .command(&["--group", "ignored", "run", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(plan.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["results"]["answer"], 42, "{result}");
    assert_eq!(sent(&log, "Target.createTarget")[1]["group"], "Plan group");

    // The browser restarts: the extension comes back without the old tabs.
    // The same daemon takes it again, and calls work without a restart.
    first.abort();
    let _ = rt.block_on(first);
    let _second = fake_extension(&rt, daemon.relay, &token, log.clone());
    assert_eq!(daemon.run(&["--page", "p3", "eval", "6*7"]), "42");
    assert_eq!(
        sent(&log, "Target.createTarget")[2]["group"],
        Value::Null,
        "no group, the extension's default"
    );
    let after: Value = serde_json::from_str(&daemon.run(&["--json", "status"])).unwrap();
    assert_eq!(after["pid"], status["pid"], "the same daemon");

    // p1's tab went with the restart: one call says so, the next opens a new tab.
    let out = daemon.command(&["eval", "6*7"]).output().unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("lost the tab of page p1"), "{error}");
    assert_eq!(daemon.run(&["eval", "6*7"]), "42");
    assert_eq!(sent(&log, "Target.createTarget").len(), 4);
}

#[test]
fn cancel_on_the_debugging_bar_ends_the_wait_and_keeps_one_tab() {
    let daemon = Daemon::new("cancel");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let token = daemon.run(&["extension-token"]);
    let log = Log::default();
    let _extension = fake_extension(&rt, daemon.relay, &token, log.clone());
    daemon.run(&["goto", "https://example.com/"]);

    // The load never comes, but the detach ends the wait at once, well
    // inside the 30 s navigation timeout.
    let started = std::time::Instant::now();
    let out = daemon
        .command(&["goto", "https://example.com/cancel-me"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("lost the tab of page p1"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );

    // The next call takes the same tab back instead of opening another.
    assert_eq!(daemon.run(&["eval", "6*7"]), "42");
    assert_eq!(sent(&log, "Target.createTarget").len(), 1, "no second tab");
    let attached = sent(&log, "Target.attachToTarget");
    assert_eq!(attached.len(), 2);
    assert!(
        attached.iter().all(|a| a["targetId"] == "T1"),
        "{attached:?}"
    );
}

#[test]
fn a_tab_blocked_by_another_extensions_frame_is_kept_not_replaced() {
    let daemon = Daemon::new("pwmenu");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let token = daemon.run(&["extension-token"]);
    let log = Log::default();
    let _extension = fake_extension(&rt, daemon.relay, &token, log.clone());
    daemon.run(&["goto", "https://example.com/"]);

    // A password manager opens its menu: Chrome lets go of the tab and
    // refuses to attach again while the menu is there.
    let out = daemon
        .command(&["goto", "https://example.com/pw-menu"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let out = daemon.command(&["eval", "6*7"]).output().unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("could not take back the tab of page p1"),
        "{error}"
    );
    assert!(error.contains("different extension"), "{error}");

    // The tab, and the form in it, is never closed or swapped for a blank one.
    assert!(sent(&log, "Target.closeTarget").is_empty());
    assert_eq!(
        daemon.run(&["eval", "6*7"]),
        "42",
        "taken back once the menu went"
    );
    assert_eq!(sent(&log, "Target.createTarget").len(), 1, "no second tab");
}

#[test]
fn typing_through_the_extension_never_focuses_a_text_field() {
    let daemon = Daemon::new("fill");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let token = daemon.run(&["extension-token"]);
    let log = Log::default();
    let _extension = fake_extension(&rt, daemon.relay, &token, log.clone());
    daemon.run(&["goto", "https://example.com/"]);

    daemon.run(&["type", "#first_name", "Stavros"]);
    assert!(
        sent(&log, "Input.dispatchMouseEvent").is_empty(),
        "a click would focus the field and open a password manager's menu"
    );
    assert!(sent(&log, "Input.insertText").is_empty());
}

#[test]
fn a_wrong_token_never_gets_in() {
    let daemon = Daemon::new("token");
    let rt = tokio::runtime::Runtime::new().unwrap();
    daemon.run(&["extension-token"]);
    // Start the daemon and its relay; the call waits for an extension.
    let waiting = daemon
        .command(&["version"])
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let refused = rt.block_on(async {
        loop {
            match FakeExtension::connect_lying(daemon.relay, "not-the-token").await {
                Err(okyra_cdp::relay::fake::Refused::Handshake) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => break other.err(),
            }
        }
    });
    assert_eq!(refused, Some(okyra_cdp::relay::fake::Refused::Closed(4001)));
    drop(daemon);
    let _ = waiting.wait_with_output();
}

#[test]
fn page_changes_show_working_and_reads_keep_waiting() {
    let daemon = Daemon::new("status");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let token = daemon.run(&["extension-token"]);
    let log = Log::default();
    let _extension = fake_extension(&rt, daemon.relay, &token, log.clone());

    // No page yet: nothing to show, and no tab opens for it.
    let said = daemon.run(&["status", "waiting", "Click Create"]);
    assert!(said.contains("no page p1 is open"), "{said}");
    assert!(sent(&log, "Target.createTarget").is_empty());

    // Reading shows nothing; an action that changes the page shows working
    // while it runs and says when it ended. A click sends its point in the
    // same message.
    daemon.run(&["--group", "Invoices", "eval", "6*7"]);
    assert!(sent(&log, "Okyra.status").is_empty());
    daemon.run(&["goto", "https://example.com/"]);
    daemon.run(&["click", "420,260"]);
    let base =
        json!({ "targetId": "T1", "state": "working", "group": "Invoices", "explicit": false });
    let with = |extra: Value| {
        let mut params = base.clone();
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        params
    };
    assert_eq!(
        sent(&log, "Okyra.status"),
        [
            with(json!({ "active": true })),
            with(json!({ "active": false })),
            with(json!({ "active": true, "point": { "x": 420.0, "y": 260.0 } })),
            with(json!({ "active": false })),
        ]
    );

    // The agent asks the person to act; a plan step can too.
    let control: Value =
        serde_json::from_str(&daemon.run(&["--json", "status", "waiting", "Click Create"]))
            .unwrap();
    assert_eq!(control, json!({ "control": "agent" }));
    assert_eq!(
        sent(&log, "Okyra.status").last().unwrap(),
        &json!({ "targetId": "T1", "state": "waiting", "message": "Click Create", "group": "Invoices", "explicit": true })
    );
    // Polling while the person acts leaves waiting up.
    let before = sent(&log, "Okyra.status").len();
    daemon.run(&["eval", "6*7"]);
    let _ = daemon.command(&["snapshot"]).output();
    let _ = daemon.command(&["text", "h1"]).output();
    assert_eq!(
        sent(&log, "Okyra.status").len(),
        before,
        "reads keep waiting"
    );

    let plan = json!({ "steps": [
        { "action": "press", "key": "Tab" },
        { "action": "status", "state": "idle" },
    ]});
    let mut child = daemon
        .command(&["run", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(plan.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["ok"], true, "{result}");
    let states: Vec<Value> = sent(&log, "Okyra.status")
        .iter()
        .rev()
        .take(3)
        .map(|s| s["state"].clone())
        .collect();
    assert_eq!(states, [json!("idle"), json!("working"), json!("working")]);
    assert_eq!(sent(&log, "Target.createTarget").len(), 1);
}

#[test]
fn an_older_extension_still_runs_actions_and_says_to_reload() {
    let daemon = Daemon::new("old-ext");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let token = daemon.run(&["extension-token"]);
    let _extension = fake_extension_version(&rt, daemon.relay, &token, Log::default(), false);

    assert_eq!(daemon.run(&["eval", "6*7"]), "42");
    let out = daemon
        .command(&["status", "waiting", "Click Create"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("reload it"), "{error}");

    let out = daemon.command(&["handoff", "Sign in"]).output().unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("no Done button") && error.contains("0.5.1"),
        "{error}"
    );
}

#[test]
fn a_handoff_shows_done_in_the_tab_and_waits_for_the_click() {
    let daemon = Daemon::new("handoff");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let token = daemon.run(&["extension-token"]);
    let log = Log::default();
    let _extension = fake_extension(&rt, daemon.relay, &token, log.clone());

    daemon.run(&["goto", "https://example.com/"]);
    let done: Value =
        serde_json::from_str(&daemon.run(&["--json", "handoff", "Sign in, then click Done"]))
            .unwrap();
    assert_eq!(done["by"], "person", "{done}");

    let shown = sent(&log, "Okyra.status");
    let [.., asked, cleared] = shown.as_slice() else {
        panic!("{shown:?}");
    };
    assert_eq!(asked["state"], "waiting");
    assert_eq!(asked["message"], "Sign in, then click Done");
    assert_eq!(asked["handoff"], true);
    assert_eq!(asked["explicit"], true);
    assert_eq!(
        cleared["state"], "idle",
        "the message goes once the person is done"
    );
    assert_eq!(sent(&log, "Okyra.handoffDone").len(), 3);
}

#[test]
fn an_action_waits_while_the_person_has_the_tab_and_never_fights_them() {
    let daemon = Daemon::new("takeover");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let token = daemon.run(&["extension-token"]);
    let log = Log::default();
    let _extension = fake_extension(&rt, daemon.relay, &token, log.clone());
    // The daemon starts with the first call and keeps its environment.
    let mut first = daemon.command(&["goto", "https://example.com/taken-3"]);
    first.env("OKYRA_HUMAN_WAIT_MS", "800");
    daemon.stdout(first);

    // The person has the tab for three asks (750 ms): the click waits,
    // then goes through once it is okyra's again.
    daemon.run(&["click", "420,260"]);
    let methods: Vec<String> = log
        .lock()
        .unwrap()
        .iter()
        .map(|c| c["method"].as_str().unwrap_or_default().to_owned())
        .collect();
    let goto = methods.iter().rposition(|m| m == "Page.navigate").unwrap();
    let click = methods
        .iter()
        .position(|m| m == "Input.dispatchMouseEvent")
        .unwrap();
    let asked: Vec<usize> = (goto..click)
        .filter(|&at| methods[at] == "Okyra.control")
        .collect();
    assert_eq!(
        asked.len(),
        4,
        "three human answers, then agent: {methods:?}"
    );
    assert!(
        !methods[asked[0]..asked[3]]
            .iter()
            .any(|m| m == "Okyra.status"),
        "no working status while the person has the tab: {methods:?}"
    );

    // The person keeps the tab: reads still work and say so, and the
    // next action gives up with human_in_control without touching the page.
    daemon.run(&["goto", "https://example.com/taken-always"]);
    let outline = daemon.run(&["snapshot"]);
    assert!(outline.starts_with("control human:"), "{outline}");
    assert!(outline.contains("back after 7 s idle"), "{outline}");
    let control: Value =
        serde_json::from_str(&daemon.run(&["--json", "status", "working", "Booking"])).unwrap();
    assert_eq!(control["control"], "human", "{control}");
    let clicks = sent(&log, "Input.dispatchMouseEvent").len();
    let out = daemon.command(&["click", "420,260"]).output().unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("human_in_control"), "{error}");
    assert!(error.contains("Do not retry at once"), "{error}");
    assert_eq!(sent(&log, "Input.dispatchMouseEvent").len(), clicks);
}
