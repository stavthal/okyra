//! Several agents on one daemon and one browser, through the okyra
//! extension relay (a fake one here): each agent keeps its own tabs, a
//! restarted daemon takes them back, and no agent stops the daemon under
//! another.

use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use okyra_cdp::relay::fake::FakeExtension;
use serde_json::{Value, json};

struct Daemon {
    socket: PathBuf,
    config: PathBuf,
    relay: SocketAddr,
    /// `OKYRA_TAB_IDLE_SECS` for the daemons this starts.
    tab_idle: &'static str,
}

impl Daemon {
    fn new(name: &str) -> Self {
        let id = format!("okyra-test-agents-{name}-{}", std::process::id());
        let free = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        Self {
            socket: std::env::temp_dir().join(format!("{id}.sock")),
            config: std::env::temp_dir().join(id),
            relay: free.local_addr().unwrap(),
            tab_idle: "0",
        }
    }

    /// `okyra <args>` as `agent`, or as a caller that names none.
    fn command(&self, agent: Option<&str>, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_okyra"));
        command
            .args(args)
            .env("OKYRA_SOCKET", &self.socket)
            .env("OKYRA_CONNECT", format!("extension:{}", self.relay.port()))
            .env("XDG_CONFIG_HOME", &self.config)
            .env("OKYRA_TAB_IDLE_SECS", self.tab_idle)
            .env_remove("OKYRA_GROUP")
            .env_remove("OKYRA_AGENT")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("HERMES_SESSION_ID");
        if let Some(agent) = agent {
            command.env("OKYRA_AGENT", agent);
        }
        command
    }

    fn output(&self, agent: Option<&str>, args: &[&str]) -> Output {
        self.command(agent, args).output().expect("okyra runs")
    }

    fn run(&self, agent: Option<&str>, args: &[&str]) -> String {
        let out = self.output(agent, args);
        assert!(
            out.status.success(),
            "{agent:?} {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn status(&self, agent: Option<&str>) -> Value {
        serde_json::from_str(&self.run(agent, &["--json", "status"])).unwrap()
    }

    /// Ends the daemon the way a restart, a crash or a new install does.
    fn kill(&self) {
        let pid = self.status(None)["pid"].to_string();
        assert!(Command::new("kill").arg(&pid).status().unwrap().success());
        let deadline = Instant::now() + Duration::from_secs(5);
        while running(&pid) {
            assert!(Instant::now() < deadline, "daemon {pid} did not exit");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// True while `pid` runs. A zombie counts as ended: in a CI container the
/// first process may never reap the daemon its CLI left behind.
fn running(pid: &str) -> bool {
    if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        // The state letter comes right after the command name in parentheses.
        return stat
            .rsplit_once(')')
            .is_some_and(|(_, rest)| !rest.trim_start().starts_with('Z'));
    }
    Command::new("kill")
        .args(["-0", pid])
        .output()
        .unwrap()
        .status
        .success()
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.output(None, &["stop", "--force"]);
        let _ = std::fs::remove_dir_all(&self.config);
        for end in ["tabs.json", "lock", "sock", "log"] {
            let _ = std::fs::remove_file(self.socket.with_extension(end));
        }
    }
}

/// What the fake browser knows: the tabs okyra opened, which outlive every
/// daemon as they do in Brave, and every command it got.
#[derive(Default)]
struct Browser {
    tabs: HashSet<String>,
    commands: Vec<Value>,
}

impl Browser {
    fn sent(&self, method: &str) -> Vec<Value> {
        self.commands
            .iter()
            .filter(|c| c["method"] == method)
            .map(|c| c["params"].clone())
            .collect()
    }
}

/// Connects to whichever daemon listens, again after each one goes, like
/// the real extension: its tabs stay open and okyra's, and a new daemon
/// gets new debugger sessions (the old ones are let go on the handshake).
fn fake_extension(
    rt: &tokio::runtime::Runtime,
    relay: SocketAddr,
    token: &str,
    browser: Arc<Mutex<Browser>>,
) -> tokio::task::JoinHandle<()> {
    let token = token.to_owned();
    rt.spawn(async move {
        let mut links = 0;
        loop {
            let extension = match FakeExtension::connect(relay, &token).await {
                Ok(extension) => extension,
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    continue;
                }
            };
            links += 1;
            let link = links;
            let browser = browser.clone();
            let mut sessions: HashMap<String, String> = HashMap::new();
            extension
                .serve(move |command, _events| {
                    let mut browser = browser.lock().unwrap();
                    browser.commands.push(command.clone());
                    if let Some(session) = command["sessionId"].as_str()
                        && !sessions.contains_key(session)
                    {
                        return Err(json!({ "code": -32001, "message": "Session with given id not found" }));
                    }
                    Ok(match command["method"].as_str().unwrap_or_default() {
                        "Browser.getVersion" => json!({
                            "product": "FakeBrave/1.0",
                            "userAgent": "Mozilla/5.0 Chrome/1.0",
                        }),
                        "Target.createTarget" => {
                            let target = format!("T{}", browser.sent("Target.createTarget").len());
                            browser.tabs.insert(target.clone());
                            json!({ "targetId": target })
                        }
                        "Target.closeTarget" => {
                            let target = command["params"]["targetId"].as_str().unwrap();
                            browser.tabs.remove(target);
                            json!({ "success": true })
                        }
                        "Target.attachToTarget" => {
                            let target = command["params"]["targetId"].as_str().unwrap();
                            if !browser.tabs.contains(target) {
                                return Err(json!({ "code": -32602, "message": "No target with given id found" }));
                            }
                            let session = format!("S-{target}-{link}");
                            sessions.insert(session.clone(), target.to_owned());
                            json!({ "sessionId": session })
                        }
                        // Each tab answers with its own target id.
                        "Runtime.evaluate" if command["params"]["expression"] == "tab" => {
                            let target = &sessions[command["sessionId"].as_str().unwrap()];
                            json!({ "result": { "type": "string", "value": target } })
                        }
                        "Runtime.evaluate" => json!({ "result": { "type": "undefined" } }),
                        _ => json!({}),
                    })
                })
                .await;
        }
    })
}

fn setup(name: &str) -> (Daemon, tokio::runtime::Runtime, Arc<Mutex<Browser>>) {
    setup_idle(name, "0")
}

/// As `setup`, with agents' tabs closing after `tab_idle` quiet seconds.
fn setup_idle(
    name: &str,
    tab_idle: &'static str,
) -> (Daemon, tokio::runtime::Runtime, Arc<Mutex<Browser>>) {
    let mut daemon = Daemon::new(name);
    daemon.tab_idle = tab_idle;
    let rt = tokio::runtime::Runtime::new().unwrap();
    let token = daemon.run(None, &["extension-token"]);
    let browser = Arc::<Mutex<Browser>>::default();
    let _extension = fake_extension(&rt, daemon.relay, &token, browser.clone());
    (daemon, rt, browser)
}

#[test]
fn a_daemon_restart_keeps_every_agents_tabs() {
    let (daemon, _rt, browser) = setup("restart");
    let (a, b) = (Some("agent-a"), Some("agent-b"));

    // Two agents each open a page; one is half way through a form.
    assert_eq!(daemon.run(a, &["-p", "form", "eval", "tab"]), "T1");
    assert_eq!(daemon.run(b, &["-p", "search", "eval", "tab"]), "T2");
    let before = daemon.status(None)["pid"].clone();

    // The daemon goes and the next call starts a new one.
    daemon.kill();
    assert_ne!(daemon.status(None)["pid"], before, "a new daemon");

    // Both agents still see their own page, in their own tab group, and
    // drive the same tab.
    let pages = |agent| -> Value {
        serde_json::from_str(&daemon.run(agent, &["--json", "pages"])).unwrap()
    };
    let a_pages = pages(a);
    assert_eq!(a_pages.as_array().unwrap().len(), 1);
    assert_eq!(a_pages[0]["page"], "form");
    assert_eq!(a_pages[0]["group"], "agent-a");
    assert_eq!(pages(b)[0]["page"], "search");
    assert_eq!(daemon.run(a, &["-p", "form", "eval", "tab"]), "T1");
    assert_eq!(daemon.run(b, &["-p", "search", "eval", "tab"]), "T2");
    let browser = browser.lock().unwrap();
    assert_eq!(browser.sent("Target.createTarget").len(), 2, "no new tabs");
    assert!(browser.sent("Target.closeTarget").is_empty());
}

#[test]
fn a_restarted_daemon_still_closes_the_tabs_it_took_back() {
    let (daemon, _rt, browser) = setup("close-after");
    let a = Some("agent-a");
    daemon.run(a, &["-p", "form", "eval", "tab"]);
    daemon.kill();

    // Closed without being used first in the new daemon.
    daemon.run(a, &["-p", "form", "close"]);
    assert_eq!(daemon.run(a, &["--json", "pages"]), "[]");
    let browser = browser.lock().unwrap();
    assert_eq!(
        browser.sent("Target.closeTarget"),
        [json!({ "targetId": "T1" })]
    );
    assert!(browser.tabs.is_empty(), "no tab left behind");
}

#[test]
fn agents_keep_their_own_pages_and_cannot_stop_each_other() {
    let (daemon, _rt, browser) = setup("owners");
    let (a, b) = (Some("agent-a"), Some("agent-b"));

    // The same label is two tabs, one per agent.
    assert_eq!(daemon.run(a, &["eval", "tab"]), "T1");
    assert_eq!(daemon.run(b, &["eval", "tab"]), "T2");
    assert_eq!(daemon.run(a, &["eval", "tab"]), "T1");

    let status = daemon.status(b);
    assert_eq!(status["you"], "agent-b");
    assert_eq!(
        status["agents"],
        json!([
            { "agent": "agent-a", "pages": ["p1"] },
            { "agent": "agent-b", "pages": ["p1"] },
        ])
    );
    assert_eq!(status["calls_running"], 0);

    // b may not stop the daemon under a, and neither may a caller with no agent.
    for caller in [b, None] {
        let out = daemon.output(caller, &["stop"]);
        assert!(!out.status.success());
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(error.contains("agent agent-a: p1"), "{error}");
    }
    assert_eq!(daemon.status(None)["pid"], status["pid"], "still running");

    // b closes only its own tab; then it is alone with its pages and may stop.
    daemon.run(b, &["close"]);
    assert_eq!(daemon.run(a, &["eval", "tab"]), "T1");
    daemon.run(a, &["close"]);
    assert_eq!(
        browser.lock().unwrap().sent("Target.closeTarget"),
        [json!({ "targetId": "T2" }), json!({ "targetId": "T1" })]
    );
    daemon.run(b, &["eval", "tab"]);
    assert_eq!(daemon.run(b, &["stop"]), "stopping");
}

#[test]
fn daemons_started_at_once_leave_exactly_one() {
    // Agents that all find no daemon start one each, at the same moment.
    let daemon = Daemon::new("race");
    let mut started: Vec<_> = (0..6)
        .map(|_| daemon.command(None, &["daemon"]).spawn().unwrap())
        .collect();
    // Wait for the outcome, not a fixed time: under load, or on the first
    // launch of a fresh build that macOS scans, a process can take seconds
    // just to start. A loser gives up at most LOCK_WAIT (3 s) after that.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let running = |started: &mut Vec<std::process::Child>| {
        started
            .iter_mut()
            .map(|c| c.try_wait().unwrap())
            .filter(Option::is_none)
            .count()
    };
    while running(&mut started) > 1 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    // A second daemon would show up here as more than one still running.
    std::thread::sleep(Duration::from_millis(500));
    let count = running(&mut started);
    for child in &mut started {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert_eq!(count, 1, "one daemon, not one per agent");
}

#[test]
fn each_agent_gets_its_own_tab_group_unless_it_names_one() {
    let (daemon, _rt, browser) = setup("groups");
    daemon.run(Some("agent-a"), &["eval", "tab"]);
    daemon.run(Some("agent-b"), &["--group", "Invoices", "eval", "tab"]);
    daemon.run(None, &["eval", "tab"]);
    let groups: Vec<Value> = browser
        .lock()
        .unwrap()
        .sent("Target.createTarget")
        .iter()
        .map(|params| params["group"].clone())
        .collect();
    assert_eq!(groups, [json!("agent-a"), json!("Invoices"), Value::Null]);
}

#[test]
fn close_all_closes_only_the_callers_pages() {
    let (daemon, _rt, browser) = setup("close-all");
    let (a, b) = (Some("agent-a"), Some("agent-b"));
    daemon.run(a, &["-p", "one", "eval", "tab"]);
    daemon.run(a, &["-p", "two", "eval", "tab"]);
    daemon.run(b, &["eval", "tab"]);

    let closed: Value =
        serde_json::from_str(&daemon.run(a, &["--json", "close", "--all"])).unwrap();
    assert_eq!(closed, json!({ "closed": ["one", "two"] }));
    assert_eq!(daemon.run(a, &["--json", "pages"]), "[]");
    assert_eq!(
        browser.lock().unwrap().tabs,
        HashSet::from(["T3".to_owned()])
    );
}

/// Waits up to `secs` for the fake browser to hold exactly `tabs`.
fn wait_for_tabs(browser: &Mutex<Browser>, tabs: &[&str], secs: u64) {
    let want: HashSet<String> = tabs.iter().map(|t| (*t).to_owned()).collect();
    let deadline = Instant::now() + Duration::from_secs(secs);
    while browser.lock().unwrap().tabs != want {
        assert!(
            Instant::now() < deadline,
            "tabs {:?}, want {want:?}",
            browser.lock().unwrap().tabs
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_quiet_agents_tabs_close_on_their_own() {
    let (daemon, _rt, browser) = setup_idle("idle", "2");
    let (a, b) = (Some("agent-a"), Some("agent-b"));
    daemon.run(a, &["eval", "tab"]);
    daemon.run(None, &["eval", "tab"]);
    daemon.run(b, &["eval", "tab"]);

    // b keeps calling, a goes quiet; the caller with no agent is a person.
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        daemon.run(b, &["eval", "tab"]);
        std::thread::sleep(Duration::from_millis(300));
    }
    wait_for_tabs(&browser, &["T2", "T3"], 2);

    // A new call from a opens a fresh tab, in its group again.
    assert_eq!(daemon.run(a, &["eval", "tab"]), "T4");
}

#[test]
fn a_new_daemon_still_closes_tabs_an_agent_left_quiet() {
    let (daemon, _rt, browser) = setup_idle("idle-restart", "2");
    daemon.run(Some("agent-a"), &["eval", "tab"]);
    daemon.kill();
    std::thread::sleep(Duration::from_secs(3));

    // A status starts the next daemon but not the browser, so nothing
    // closes yet; once another agent's call attaches it, the tab goes.
    daemon.status(None);
    std::thread::sleep(Duration::from_secs(2));
    assert!(
        browser.lock().unwrap().tabs.contains("T1"),
        "not attached yet"
    );
    daemon.run(Some("agent-b"), &["eval", "tab"]);
    wait_for_tabs(&browser, &["T2"], 4);
}
