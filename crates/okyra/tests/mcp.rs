//! Speaks MCP to `okyra mcp` over pipes, the way an agent host does.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    socket: PathBuf,
    next_id: u64,
}

impl Mcp {
    fn start() -> Self {
        // One socket per server: tests run at once, and each one's cleanup
        // stops its own daemon only.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let socket =
            std::env::temp_dir().join(format!("okyra-test-mcp-{}-{n}.sock", std::process::id()));
        let mut child = Command::new(env!("CARGO_BIN_EXE_okyra"))
            .arg("mcp")
            .env("OKYRA_SOCKET", &socket)
            .env_remove("OKYRA_AGENT")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("HERMES_SESSION_ID")
            // The daemon the MCP server starts inherits these; never let
            // the person's own settings attach it to their browser.
            .env_remove("OKYRA_CONNECT")
            .env_remove("OKYRA_PROFILE")
            .env_remove("OKYRA_HEADFUL")
            .env_remove("OKYRA_CALL_TIMEOUT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("okyra mcp runs");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
            socket,
            next_id: 1,
        }
    }

    fn notify(&mut self, method: &str) {
        let message = json!({ "jsonrpc": "2.0", "method": method });
        writeln!(self.stdin, "{message}").unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        writeln!(self.stdin, "{message}").unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        self.request(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        )["result"]
            .clone()
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = Command::new(env!("CARGO_BIN_EXE_okyra"))
            .args(["stop", "--force"])
            .env("OKYRA_SOCKET", &self.socket)
            .env_remove("OKYRA_AGENT")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("HERMES_SESSION_ID")
            .output();
    }
}

fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap_or_default()
}

#[test]
fn agent_session_over_mcp() {
    let mut mcp = Mcp::start();

    let init = mcp.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "0" },
        }),
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "okyra");
    mcp.notify("notifications/initialized");

    let tools = mcp.request("tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"okyra_plan")
            && names.contains(&"okyra_snapshot")
            && names.contains(&"okyra_extract")
            && names.contains(&"okyra_hover"),
        "{names:?}"
    );

    // Agents learn from the descriptions that each visits items and
    // repeat is for pagers.
    let instructions = init["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("use each"), "{instructions}");
    assert!(
        instructions.contains("Never use repeat to visit items"),
        "{instructions}"
    );
    // And that a hover value is read with hover, not with mouse events in
    // evaluate.
    assert!(instructions.contains("use hover"), "{instructions}");
    assert!(
        instructions.contains("hover {target: \"@item\"}"),
        "{instructions}"
    );
    let plan = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "okyra_plan")
        .unwrap();
    let step = plan["inputSchema"]["properties"]["steps"]["items"]["description"]
        .as_str()
        .unwrap();
    assert!(step.contains("each {target, steps"), "{step}");
    assert!(step.contains("for a pager or Load more only"), "{step}");
    assert!(step.contains("hover {target}"), "{step}");

    let unknown = mcp.call("okyra_fly", json!({}));
    assert_eq!(unknown["isError"], true);

    if okyra_engine::cdp::find_chromium().is_none() {
        return;
    }
    let login = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../okyra-engine/tests/fixtures/login.html");
    let url = format!("file://{}", login.display());

    let loaded = mcp.call("okyra_goto", json!({ "url": url }));
    assert_eq!(loaded["isError"], false, "{loaded}");
    assert!(
        text(&loaded).contains("\"title\":\"Bank login\""),
        "{loaded}"
    );

    // Snapshot, then act on a ref from it, as an agent would.
    let snapshot = mcp.call("okyra_snapshot", json!({ "interactive": true }));
    let snap = text(&snapshot).to_owned();
    let email_ref = snap
        .lines()
        .find(|l| l.contains("textbox \"Email\""))
        .and_then(|l| l.split_whitespace().last())
        .expect("email field in snapshot")
        .to_owned();
    let typed = mcp.call(
        "okyra_type",
        json!({ "target": email_ref, "text": "ana@example.com" }),
    );
    assert_eq!(typed["isError"], false, "{typed}");

    let plan = mcp.call(
        "okyra_plan",
        json!({ "steps": [
            { "action": "click", "target": "#login" },
            { "action": "text", "target": ".balance", "name": "balance" },
        ]}),
    );
    assert_eq!(plan["isError"], false, "{plan}");
    let result: Value = serde_json::from_str(text(&plan)).unwrap();
    assert_eq!(result["results"]["balance"], "€1,240");

    let shot = mcp.call("okyra_screenshot", json!({}));
    assert_eq!(shot["content"][0]["type"], "image");
    assert_eq!(shot["content"][0]["mimeType"], "image/png");

    let failed = mcp.call(
        "okyra_plan",
        json!({ "steps": [{ "action": "press", "key": "Nope" }] }),
    );
    assert_eq!(failed["isError"], true, "a failed plan is a tool error");
}

/// The desktop tool goes MCP, daemon, AX worker and back. Without the
/// Accessibility grant (CI, this test runner) the answer is the typed
/// error that tells the person what to switch on; off macOS it says so.
#[test]
fn okyra_app_reaches_the_desktop_worker_through_the_daemon() {
    let mut mcp = Mcp::start();
    mcp.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "0" },
        }),
    );
    mcp.notify("notifications/initialized");
    let result = mcp.call(
        "okyra_app",
        json!({ "app": "NoSuchApp", "steps": [{ "action": "snapshot" }] }),
    );
    assert_eq!(result["isError"], true, "{result}");
    let said = text(&result);
    assert!(said.starts_with("step 1 (snapshot) failed: "), "{said}");
    assert!(
        said.contains("Accessibility")
            || said.contains("NoSuchApp is not running")
            || said.contains("desktop control needs macOS"),
        "{said}"
    );
}
