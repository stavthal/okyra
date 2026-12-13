//! MCP server over stdio (`okyra mcp`). Each tool call becomes one daemon
//! request, so agents share the daemon's browser and pages with the CLI.
//! Stdout carries only JSON-RPC; anything else goes to stderr.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::client::{Client, Route};
use crate::protocol::{Call, Request, Response, env_agent, env_group};

const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "okyra drives a real Chromium browser. Each call costs a model \
turn, so do a task in as few calls as you can. Put the steps in one okyra_plan and end it with \
the read you need (text, extract or snapshot), so the answer comes back in the same call. \
Targets are a snapshot ref (@e7), a role and name written like a snapshot line \
(button \"Next\", textbox \"Email\", radio \"Yearly\", text \"Order number\"), a point read off \
okyra_screenshot (420,260), or a CSS selector. \
Role and name targets work before you have seen the page and wait up to 5 s for the element to \
appear, so one plan can fill a form, click Next and fill the next step from what the task tells \
you. If a step fails, the plan stops and returns the error with a snapshot, so a wrong guess \
costs no extra call. Actions return once the page has settled, delayed updates included, so do \
not add waits or snapshots just to check that a click worked. To read a table or list, use \
extract. To open each result, product or row and read something on it, use each: target the \
list (#results) or its links (link \"Details\") and give named steps to run on every item, \
such as a text of the field you need; it follows each link in a page of its own so the list \
stays as it was, or clicks items that are not links (add back: button \"Close\" for a panel), \
and returns one record per item. When the task needs a detail the list may not show, put the \
each in the same plan as the search (target #results, link, or link \"a word in the names\"), \
with no snapshot first. For a value shown only on hover (a chart tooltip, a popover), use \
hover: it moves the real mouse over the target and returns the text that appeared; do not \
dispatch mouse events with evaluate. To read every bar or point, use each with open \"click\" \
and a named hover {target: \"@item\"} step; @item is the item each is on, and a named text \
of a panel the click opened goes in the same steps. Use repeat only for a \
pager or Load more on one list: repeat with a named extract and next: button \"Next\" reads \
every page, repeat with only next clicks \"Load more\" until it goes, repeat with a scroll step \
scrolls a feed to its end. Never use repeat to visit items, and do not guess a pager the page \
does not show. Pages are named (default p1) and stay open between calls. After a restart or \
when you lost track, okyra_pages takes back your tabs and lists each address and title. Close \
your pages with okyra_close all when the task is done; tabs of an agent quiet for 30 minutes \
close on their own. In the user's own \
browser, give group a short name for the task, the same in every call of it, so its tabs share \
one tab group. There each tab okyra drives shows that okyra is working. Never solve a CAPTCHA, \
a human check, a 2FA code or a sign in you have no password for: call okyra_handoff with a short \
message such as \"Sign in, then click Done\" and until_url or until for the page that follows \
(the account page, a Sign out button); it waits for the person in one call and returns, then \
carry on. For a step that needs no wait, call okyra_status with state waiting and a short \
message such as \"Click Create\", then tell them. It stays until your next action. The user \
may take a tab over at any time by clicking, typing or scrolling in it: okyra then pauses there \
(a snapshot starts with \"control human\", okyra_status returns control human) and your next \
action waits until they are idle for a few seconds or click Give back. If it fails with \
human_in_control, do not retry at once or work around it in another tab: wait, tell the user \
what you were about to do, then take a new snapshot before you act, as they may have changed \
the page. \
For a native Mac app (Mail, Notes, Finder, WhatsApp) use okyra_app instead of screenshots: \
it reads the app's own accessibility tree.";

/// Shared schema parts, so every tool describes `page` and `target` the same way.
fn page_prop() -> Value {
    json!({ "type": "string", "description": "Page label, default p1. Opens on first use." })
}

fn group_prop() -> Value {
    json!({ "type": "string", "description": "Tab group title for the tabs this call opens or uses, in the user's own browser. Use one name per task. Default OKYRA_GROUP, else one group per agent." })
}

fn target_prop() -> Value {
    json!({ "type": "string", "description": "Snapshot ref like @e7, role and name like button \"Next\", a screenshot point like 420,260, or a CSS selector." })
}

fn tool(name: &str, description: &str, props: Value, required: &[&str]) -> Value {
    let mut properties = props.as_object().cloned().unwrap_or_default();
    properties.insert("page".into(), page_prop());
    // Listing and closing pages or showing a status open no tab, so a
    // group means nothing there.
    if !matches!(name, "okyra_pages" | "okyra_close" | "okyra_status") {
        properties.insert("group".into(), group_prop());
    }
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required },
    })
}

fn tools() -> Value {
    let step = json!({
        "type": "object",
        "description": "One okyra action with its fields: goto {url}, click {target, double, right}, drag {from, to} (HTML5 drag and drop or a mouse drag, as for kanban cards and sortable lists), paste {target, html, text} (a paste event with text/html and text/plain, as Cmd+V; html puts a table or list into a rich editor), type {target, text}, select {target, value}, upload {target, files, via} (absolute file paths or http(s) URLs; a file input, its label, a box holding it, or a drop zone; via \"drop\" or \"paste\" forces a drop or a paste, such as an image into a chat box), download {target, to, timeout_ms} (clicks it and returns the saved file path), hover {target} (moves the mouse over it, returns the text that appeared, such as a tooltip), press {key}, scroll {target} or {dy, dx}, text {target}, extract {target, limit} (every match as JSON: table rows as cell arrays, list items as text), evaluate {expression}, wait {ms} or {quiet_ms, timeout_ms}, snapshot {interactive, max_lines}, screenshot {full, target} (full: the whole page; target: one element), viewport {width, height, mobile, dark} (emulates a screen until a viewport step with no fields; mobile adds touch and a phone user agent, 390x844 when no size; dark sets prefers-color-scheme), dialog {answer, text} (answer accept or dismiss, text for a prompt: answers the dialog an action returned; given before the click, answers a dialog the next action opens), console {errors} (what the page logged since the last console step; the first one turns capture on), network {url, body} (requests since the last network step, or the response body of request #body), status {state, message} (working, waiting or idle in the user's own browser; waiting with a message such as \"Click Create\" tells the user to act and stays until the next action), handoff {message, until_url, until, timeout_ms} (shows the person the message with a Done button and waits until they click it, the address matches until_url (a part, or a pattern with *), or the target until is on the page; for sign ins, 2FA and CAPTCHAs; default timeout 5 minutes), each {target, steps, open, back, until, max} (visits every item: a target that is one list or table visits its links, one per row, else every match; follows links in a page of its own, open: \"click\" clicks items in place, back is clicked after each clicked item; named steps give one record per item with item, url and their results; in click mode the target @item is the current item; max default 20), repeat {steps, next, until, max} (for a pager or Load more only: each run does steps, then clicks next; stops when next is disabled or gone, the page stops changing, until holds, or after max runs, default 20; named steps inside collect every run's results). until is any of {disabled: target}, {gone: target}, {visible: target}, {text: \"...\"}. Any step may add name (keep its result), optional (skip it on failure) and page.",
        "properties": { "action": { "type": "string" } },
        "required": ["action"],
    });
    json!([
        tool(
            "okyra_goto",
            "Open a URL and wait until the page settles. Returns url, title, settled.",
            json!({
                "url": { "type": "string" },
                "profile": { "type": "string", "enum": ["full", "fast", "reader"], "description": "What the page blocks from now on: full nothing (default), fast ads, trackers, media and fonts, reader fast plus images and stylesheets." },
                "ready": { "type": "string", "enum": ["load", "dom"], "description": "load (default) waits for the load event and quiet; dom returns once the DOM stops changing, ignoring slow requests." }
            }),
            &["url"]
        ),
        tool(
            "okyra_snapshot",
            "Text outline of the page with refs for interactive elements.",
            json!({
                "interactive": { "type": "boolean", "description": "Only interactive elements." },
                "max_lines": { "type": "integer", "description": "Default 400." },
            }),
            &[]
        ),
        tool(
            "okyra_click",
            "Click an element, then wait for the page to settle. double for a double click, right for a right click (context menu).",
            json!({
                "target": target_prop(),
                "double": { "type": "boolean" },
                "right": { "type": "boolean" }
            }),
            &["target"]
        ),
        tool(
            "okyra_drag",
            "Drag from one element and drop on another, then wait for the page to settle: a kanban card into a column, a row in a sortable list, a file onto a folder. HTML5 drag and drop sources get dragstart, dragover and drop; anything else gets a real mouse press, moves and release. Both targets take the same forms as click.",
            json!({ "from": target_prop(), "to": target_prop() }),
            &["from", "to"]
        ),
        tool(
            "okyra_paste",
            "Paste into a field or editor as Cmd+V would: a paste event carrying html (text/html) and text (text/plain, made from the html when left out). A rich editor builds the table, list or formatting from the html. When the page ignores the paste, the html is inserted into a rich text field, or the text typed into a plain one. Returns via: paste, insert_html or insert_text.",
            json!({
                "target": target_prop(),
                "html": { "type": "string" },
                "text": { "type": "string" }
            }),
            &["target"]
        ),
        tool(
            "okyra_type",
            "Replace the text in a field: click it, clear it, type. Also fills date and time inputs.",
            json!({ "target": target_prop(), "text": { "type": "string" } }),
            &["target", "text"]
        ),
        tool(
            "okyra_select",
            "Pick a dropdown option by its value or visible text.",
            json!({ "target": target_prop(), "value": { "type": "string" } }),
            &["target", "value"]
        ),
        tool(
            "okyra_upload",
            "Attach files to a file input, the input a label points at, or the first file input inside the target. Works on hidden inputs. A target with no input, such as a drop zone, gets the files dropped on it. via \"paste\" pastes them, as into a chat box that takes images. Files are absolute paths or http(s) URLs, downloaded first.",
            json!({
                "target": target_prop(),
                "files": { "type": "array", "items": { "type": "string" } },
                "via": { "type": "string", "enum": ["auto", "drop", "paste"] }
            }),
            &["target", "files"]
        ),
        tool(
            "okyra_download",
            "Click an element that downloads a file and wait for it. Returns path, name, bytes and url. to is the folder to keep it in (absolute, default ~/Downloads).",
            json!({
                "target": target_prop(),
                "to": { "type": "string" },
                "timeout_ms": { "type": "integer" }
            }),
            &["target"]
        ),
        tool(
            "okyra_hover",
            "Move the mouse over an element, wait for the page to settle, and return the text that appeared or changed: a tooltip, a popover, the element's description. Null when nothing appeared.",
            json!({ "target": target_prop() }),
            &["target"]
        ),
        tool(
            "okyra_press",
            "Press a key: Enter, Tab, Escape, Backspace, arrows, or one character.",
            json!({ "key": { "type": "string" } }),
            &["key"]
        ),
        tool(
            "okyra_scroll",
            "Scroll an element into view, or the window by pixels.",
            json!({ "target": target_prop(), "dy": { "type": "number" }, "dx": { "type": "number" } }),
            &[]
        ),
        tool(
            "okyra_text",
            "Visible text of one element.",
            json!({ "target": target_prop() }),
            &["target"]
        ),
        tool(
            "okyra_read",
            "The page's main content as clean text, as Reader View shows it: title and paragraphs without menus, cookie banners, share buttons and footers. A page with no article gives its visible text. Cheaper than a snapshot for reading.",
            json!({ "max_chars": { "type": "integer", "description": "Default 20000." } }),
            &[]
        ),
        tool(
            "okyra_back",
            "Go back to the previous page, as the browser's Back button, and wait for it to settle. Returns url and title.",
            json!({}),
            &[]
        ),
        tool(
            "okyra_extract",
            "Every element the target matches, as JSON: table rows as arrays of cell texts, list items and other matches as text.",
            json!({ "target": target_prop(), "limit": { "type": "integer", "description": "Default 200." } }),
            &["target"]
        ),
        tool(
            "okyra_eval",
            "Run JavaScript in the page and return the JSON result.",
            json!({ "expression": { "type": "string" } }),
            &["expression"]
        ),
        tool(
            "okyra_console",
            "What the page logged since the last call, one line each: console calls, uncaught errors, failed loads. The first call turns console capture on for this page (off until asked, to keep okyra's footprint in the page small) and still lists what was logged before.",
            json!({ "errors": { "type": "boolean", "description": "Only errors." } }),
            &[]
        ),
        tool(
            "okyra_network",
            "Requests the page made since the last call, one line each: #id method status type size url, newest 50. body returns the response body of request #id instead.",
            json!({
                "url": { "type": "string", "description": "Only requests whose URL contains this." },
                "body": { "type": "integer", "description": "A request #id: return its response body." },
            }),
            &[]
        ),
        tool(
            "okyra_screenshot",
            "Screenshot of the viewport, returned as an image. One image pixel is one CSS pixel, so a point on it such as 420,260 works as a target. With annotate, every visible interactive element is boxed with its ref and a legend lists `@e7 button \"Next\" at 420,260`. Use it when a snapshot does not show what you need, such as canvas widgets or controls without names. full captures the whole page and target one element; both say their origin, the viewport point of the image's top left corner: the target for image point x,y is origin.x + x, origin.y + y.",
            json!({
                "annotate": { "type": "boolean", "description": "Draw refs on the image and list them. Viewport only." },
                "full": { "type": "boolean", "description": "The whole page, not only what is on screen." },
                "target": target_prop(),
            }),
            &[]
        ),
        tool(
            "okyra_viewport",
            "Emulate a screen for visual checks: width and height in CSS pixels, mobile for a phone (touch, phone user agent and layout; 390x844 when no size), dark for prefers-color-scheme: dark. It stays on the page across navigations; each call replaces the last, and a call with no fields resets it.",
            json!({
                "width": { "type": "integer" },
                "height": { "type": "integer" },
                "mobile": { "type": "boolean" },
                "dark": { "type": "boolean" },
            }),
            &[]
        ),
        tool(
            "okyra_dialog",
            "Answer the JavaScript dialog (alert, confirm, prompt, or leave page) an action returned as dialog {type, message}: accept is OK, dismiss is Cancel, text is typed into a prompt. Returns the next dialog if the answer opened one. With no dialog open, the answer waits for a dialog the next action opens, so it can go before the click in a plan; an unused answer is dropped.",
            json!({
                "answer": { "type": "string", "enum": ["accept", "dismiss"] },
                "text": { "type": "string", "description": "Text to type into a prompt." },
            }),
            &["answer"]
        ),
        tool(
            "okyra_plan",
            "Run many steps in one call, the cheapest way to do a task: fill, click, open each result with each, page through with repeat, and read the answer with text or extract in the same plan. Returns named results, plus the last result when that step has no name; on failure, the error and a snapshot.",
            json!({ "steps": { "type": "array", "items": step } }),
            &["steps"]
        ),
        tool(
            "okyra_status",
            "Show the user, in the page's tab of their own browser (extension mode), what okyra is doing: waiting with a message such as \"Click Create\" when they must act (a pulsing blue border, stays until your next action), working with a task name, or idle to clear it. Every other tool shows working on its own. Returns control: agent, or human while the user is using the tab (then wait before you act). Opens no page; elsewhere it does nothing.",
            json!({
                "state": { "type": "string", "enum": ["working", "waiting", "idle"] },
                "message": { "type": "string", "description": "What the user should do while waiting, or the task while working." },
            }),
            &["state"]
        ),
        tool(
            "okyra_handoff",
            "Hand the page to the user for what you must never do yourself: a sign in, a 2FA code, a CAPTCHA or human check. Shows the message in the tab with a Done button and waits until they click it, the address matches until_url, or until is on the page, then returns by (person, url or selector) and url. Give until_url or until for the page that follows, so it ends on its own. Fails after timeout_ms, default 300000.",
            json!({
                "message": { "type": "string", "description": "What the user should do, such as \"Sign in, then click Done\"." },
                "until_url": { "type": "string", "description": "Finished once the address holds this, or matches it with * as a wildcard, such as */account*." },
                "until": target_prop(),
                "timeout_ms": { "type": "integer" }
            }),
            &["message"]
        ),
        json!({
            "name": "okyra_app",
            "description": "Drive a native Mac app (Mail, Notes, Finder, TextEdit, WhatsApp) through Accessibility, faster and with far fewer tokens than screenshots. Give the app by name and every step of the task in one call: steps run in order and each answer comes back, so end with the read you need. Steps: open {} (start the app or bring it forward), snapshot {interactive, max_lines} (the focused window as lines like button \"Send\" @a7; interactive keeps only controls), click {target}, type {target, text} (replaces the text), press {key} (Enter, cmd+s, cmd+shift+z), menu {path} (\"File > Export as PDF…\"; the most reliable way to run a command), wait {quiet_ms, timeout_ms}. Targets: a ref from this app's last snapshot (@a7), a role and name (button \"Send\", textbox \"To\"), or a screen point x,y. Actions wait until the app stops changing. If a step fails, the call stops and returns the error with a fresh snapshot. okyra never types into password fields.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "app": { "type": "string", "description": "The app's name as the Dock shows it, or its bundle id." },
                    "steps": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "description": "One step: action plus its fields, such as {\"action\": \"menu\", \"path\": \"File > Save\"}.",
                            "properties": { "action": { "type": "string", "enum": ["open", "snapshot", "click", "type", "press", "menu", "wait"] } },
                            "required": ["action"]
                        }
                    }
                },
                "required": ["app", "steps"]
            }
        }),
        json!({
            "name": "okyra_doctor",
            "description": "Check what desktop control needs on this Mac: the Okyra Helper app and its Accessibility permission. Call it once when okyra_app says the permission is missing. fix: true shows the macOS prompt and opens the settings pane; then tell the person to turn on Okyra Helper there. Never try to flip the switch yourself.",
            "inputSchema": {
                "type": "object",
                "properties": { "fix": { "type": "boolean", "description": "Show the prompt and open System Settings at Accessibility." } },
                "required": []
            }
        }),
        tool(
            "okyra_pages",
            "List your pages with their url, title and tab group. After a restart it takes back the tabs you had.",
            json!({}),
            &[],
        ),
        tool(
            "okyra_close",
            "Close a page, or with all every page of yours, as when the task is done.",
            json!({ "all": { "type": "boolean", "description": "Close every page of yours." } }),
            &[],
        ),
    ])
}

/// Builds the daemon request for a tool call. Tool arguments are the
/// action's own fields, so most tools only add the action name.
fn to_request(name: &str, args: Map<String, Value>) -> Result<Request, String> {
    let mut body = args;
    // The allowlist is the person's, set in this server's OKYRA_APPS; an
    // agent cannot widen it by sending its own.
    if name == "okyra_app" {
        body.remove("apps");
        if let Some(apps) = okyra_desktop::allow_from_env() {
            body.insert("apps".into(), json!(apps));
        }
    }
    let op = match name {
        "okyra_plan" => "plan",
        "okyra_pages" => "pages",
        "okyra_close" => "close",
        "okyra_app" => "app",
        "okyra_doctor" => "doctor",
        _ => {
            let action = match name.strip_prefix("okyra_") {
                Some("eval") => "evaluate",
                Some(action) if action != "plan" => action,
                _ => return Err(format!("unknown tool {name}")),
            };
            body.insert("action".into(), json!(action));
            "act"
        }
    };
    body.insert("op".into(), json!(op));
    serde_json::from_value(Value::Object(body))
        .map_err(|e| format!("bad arguments for {name}: {e}"))
}

/// MCP tool result content from a daemon response.
fn to_content(name: &str, response: Response) -> Value {
    if !response.ok {
        return tool_result(text_content(response.error.unwrap_or_default()), true);
    }
    let result = response.result.unwrap_or(Value::Null);
    if name == "okyra_screenshot"
        && let Some(path) = result["path"].as_str()
        && let Ok(bytes) = std::fs::read(Path::new(path))
    {
        let _ = std::fs::remove_file(path);
        let image = json!({
            "type": "image",
            "mimeType": "image/png",
            "data": base64::engine::general_purpose::STANDARD.encode(bytes),
        });
        let mut content = vec![image];
        if let Some(refs) = result["refs"].as_array() {
            let legend: Vec<&str> = refs.iter().filter_map(Value::as_str).collect();
            content.extend(text_content(legend.join("\n")));
        }
        if let Some(origin) = result.get("origin") {
            let mut place = format!("origin {},{}", origin["x"], origin["y"]);
            if let Some(cut) = result["cut"].as_str() {
                place.push_str(&format!("; {cut}"));
            }
            content.extend(text_content(place));
        }
        return tool_result(content, false);
    }
    let failed_plan = result["ok"] == false;
    let text = match result {
        Value::Null => "ok".to_owned(),
        Value::String(s) => s,
        other => other.to_string(),
    };
    tool_result(text_content(text), failed_plan)
}

fn text_content(text: String) -> Vec<Value> {
    vec![json!({ "type": "text", "text": text })]
}

fn tool_result(content: Vec<Value>, is_error: bool) -> Value {
    json!({ "content": content, "isError": is_error })
}

pub async fn run(socket: &Path) -> std::io::Result<()> {
    let group = env_group();
    let agent = env_agent();
    // One connection per daemon: the main one, and the helper's for desktop steps.
    let mut clients: HashMap<PathBuf, Client> = HashMap::new();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();

    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            write(&mut stdout, &error(Value::Null, -32700, "parse error")).await?;
            continue;
        };
        // Notifications (no id) need no answer.
        let Some(id) = message.get("id").cloned() else {
            continue;
        };
        let method = message["method"].as_str().unwrap_or_default();
        let reply = match method {
            "initialize" => {
                let asked = message["params"]["protocolVersion"]
                    .as_str()
                    .unwrap_or_default();
                let version = PROTOCOL_VERSIONS
                    .iter()
                    .find(|v| **v == asked)
                    .unwrap_or(&PROTOCOL_VERSIONS[0]);
                success(
                    id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": { "tools": {} },
                        "serverInfo": { "name": "okyra", "version": env!("CARGO_PKG_VERSION") },
                        "instructions": INSTRUCTIONS,
                    }),
                )
            }
            "ping" => success(id, json!({})),
            "tools/list" => success(id, json!({ "tools": tools() })),
            "tools/call" => {
                let name = message["params"]["name"].as_str().unwrap_or_default();
                let args = message["params"]["arguments"]
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                match to_request(name, args).map(|r| r.with_group(group.clone()).by(agent.clone()))
                {
                    Ok(request) => match send(&mut clients, socket, &request).await {
                        Ok(response) => success(id, to_content(name, response)),
                        Err(err) => success(
                            id,
                            tool_result(text_content(format!("okyra daemon: {err}")), true),
                        ),
                    },
                    Err(message) => success(id, tool_result(text_content(message), true)),
                }
            }
            _ => error(id, -32601, &format!("method not found: {method}")),
        };
        write(&mut stdout, &reply).await?;
    }
    Ok(())
}

/// Sends on the kept connection; on a broken one, reconnects (starting the
/// daemon if it exited) and tries once more.
async fn send(
    clients: &mut HashMap<PathBuf, Client>,
    socket: &Path,
    request: &Call,
) -> std::io::Result<Response> {
    let route = Route::for_request(socket, &request.request);
    if let Some(connected) = clients.get_mut(route.socket())
        && let Ok(response) = connected.send(request).await
    {
        return Ok(response);
    }
    let mut fresh = Client::connect_route(&route).await?;
    let response = fresh.send(request).await;
    clients.insert(route.socket().to_path_buf(), fresh);
    response
}

fn success(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

async fn write(stdout: &mut tokio::io::Stdout, message: &Value) -> std::io::Result<()> {
    let mut out = serde_json::to_vec(message)?;
    out.push(b'\n');
    stdout.write_all(&out).await?;
    stdout.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn tools_that_open_tabs_take_a_group() {
        let tools = tools();
        let properties = |name: &str| {
            let tool = tools.as_array().unwrap().iter().find(|t| t["name"] == name);
            tool.unwrap()["inputSchema"]["properties"].clone()
        };
        for name in ["okyra_goto", "okyra_click", "okyra_eval", "okyra_plan"] {
            assert_eq!(properties(name)["group"]["type"], "string", "{name}");
        }
        for name in ["okyra_pages", "okyra_close", "okyra_status"] {
            assert!(properties(name).get("group").is_none(), "{name}");
        }
    }

    #[test]
    fn okyra_app_becomes_app_steps() {
        use okyra_desktop::AppAction;
        let args = arguments(json!({
            "app": "TextEdit",
            "steps": [
                { "action": "menu", "path": "File > New" },
                { "action": "type", "target": "textbox \"\"", "text": "hi" },
                { "action": "snapshot", "interactive": true }
            ]
        }));
        let Request::App { app, steps, .. } = to_request("okyra_app", args).unwrap() else {
            panic!("not an app request");
        };
        assert_eq!(app, "TextEdit");
        assert_eq!(
            steps,
            vec![
                AppAction::Menu {
                    path: "File > New".into()
                },
                AppAction::Type {
                    target: "textbox \"\"".into(),
                    text: "hi".into()
                },
                AppAction::Snapshot {
                    interactive: true,
                    max_lines: None
                },
            ]
        );
        let tools = tools();
        let tool = tools
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "okyra_app")
            .unwrap();
        assert!(tool["inputSchema"]["properties"].get("group").is_none());
        let widen = arguments(json!({ "app": "Mail", "steps": [], "apps": ["Terminal"] }));
        let Request::App { apps, .. } = to_request("okyra_app", widen).unwrap() else {
            panic!("not an app request");
        };
        assert_eq!(apps, okyra_desktop::allow_from_env());
        let bad = arguments(json!({ "app": "Mail", "steps": [{ "action": "goto", "url": "x" }] }));
        assert!(to_request("okyra_app", bad).is_err());
    }

    #[test]
    fn okyra_doctor_becomes_a_doctor_request() {
        let fix = to_request("okyra_doctor", arguments(json!({ "fix": true }))).unwrap();
        assert!(matches!(fix, Request::Doctor { fix: true }));
        let check = to_request("okyra_doctor", arguments(json!({}))).unwrap();
        assert!(matches!(check, Request::Doctor { fix: false }));
    }

    #[test]
    fn okyra_status_becomes_a_status_action() {
        use okyra_engine::{Action, StatusState};
        let args =
            arguments(json!({ "state": "waiting", "message": "Click Create", "page": "p2" }));
        let request = to_request("okyra_status", args).unwrap();
        assert!(matches!(
            &request,
            Request::Act {
                page,
                action: Action::Status { state: StatusState::Waiting, message: Some(m) },
                ..
            } if page == "p2" && m == "Click Create"
        ));
        let bad = to_request("okyra_status", arguments(json!({ "state": "busy" })));
        assert!(bad.is_err());
    }

    #[test]
    fn okyra_handoff_becomes_a_handoff_action() {
        use okyra_engine::Action;
        let args = arguments(json!({ "message": "Sign in", "until_url": "*/account*" }));
        let request = to_request("okyra_handoff", args).unwrap();
        assert!(matches!(
            &request,
            Request::Act {
                action: Action::Handoff { message, until_url: Some(url), until: None, timeout_ms: None },
                ..
            } if message == "Sign in" && url == "*/account*"
        ));
    }

    #[test]
    fn viewport_and_element_shots_become_actions() {
        use okyra_engine::Action;
        let phone = arguments(json!({ "width": 390, "height": 844, "mobile": true, "dark": true }));
        assert!(matches!(
            to_request("okyra_viewport", phone).unwrap(),
            Request::Act {
                action: Action::Viewport {
                    width: Some(390),
                    height: Some(844),
                    mobile: true,
                    dark: true
                },
                ..
            }
        ));
        let shot = arguments(json!({ "target": "#chart" }));
        assert!(matches!(
            to_request("okyra_screenshot", shot).unwrap(),
            Request::Act { action: Action::Screenshot { target: Some(t), full: false, .. }, .. } if t == "#chart"
        ));
    }

    #[test]
    fn okyra_dialog_becomes_a_dialog_action() {
        use okyra_engine::{Action, DialogAnswer};
        let args = arguments(json!({ "answer": "accept", "text": "Ana Silva" }));
        let request = to_request("okyra_dialog", args).unwrap();
        assert!(matches!(
            &request,
            Request::Act {
                action: Action::Dialog { answer: DialogAnswer::Accept, text: Some(t) },
                ..
            } if t == "Ana Silva"
        ));
        assert!(to_request("okyra_dialog", arguments(json!({ "answer": "ok" }))).is_err());
    }

    #[test]
    fn a_call_keeps_its_group_and_okyra_group_fills_in() {
        let env = Some("From env".to_owned());
        let named = arguments(json!({ "url": "https://example.com", "group": "Akova accounts" }));
        let named = to_request("okyra_goto", named)
            .unwrap()
            .with_group(env.clone());
        assert!(matches!(&named, Request::Act { group: Some(g), .. } if g == "Akova accounts"));

        let unnamed = arguments(json!({ "url": "https://example.com" }));
        let unnamed = to_request("okyra_goto", unnamed)
            .unwrap()
            .with_group(env.clone());
        assert!(matches!(&unnamed, Request::Act { group: Some(g), .. } if g == "From env"));

        let plan = arguments(json!({ "group": "Plan group", "steps": [] }));
        let plan = to_request("okyra_plan", plan).unwrap().with_group(env);
        assert!(matches!(&plan, Request::Plan(p) if p.group.as_deref() == Some("Plan group")));
    }
}
