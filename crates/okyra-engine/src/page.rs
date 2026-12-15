use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use okyra_cdp::Connection;
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use crate::action::with_scheme;
use crate::dialog::Dialogs;
use crate::filter::{Filter, Profile};
use crate::intercept::Intercept;
use crate::logs::Logs;
use crate::settle::{OBSERVER_JS, Settle};
use crate::{Action, Error, Ready, Result, StatusState, Until, UploadVia, download, read, upload};

mod control;
mod handoff;
mod input;

const NAVIGATION_TIMEOUT: Duration = Duration::from_secs(30);
/// After a load, wait this long with nothing happening before returning.
const LOAD_QUIET: Duration = Duration::from_millis(500);
/// After an input action, so its effect is on the page when it returns.
const ACTION_QUIET: Duration = Duration::from_millis(200);
const SETTLE_TIMEOUT: Duration = Duration::from_secs(10);
/// `goto` with `ready: dom`: how long the DOM must stay unchanged, and the
/// hard cap on the whole wait.
const DOM_QUIET: Duration = Duration::from_millis(300);
const DOM_CAP: Duration = Duration::from_secs(8);
const ELEMENT_TIMEOUT: Duration = Duration::from_secs(5);
const ELEMENT_POLL: Duration = Duration::from_millis(25);
/// How long `download` waits for the file, start to finish, by default.
const DOWNLOAD_TIMEOUT_MS: u64 = 60_000;
/// How long a click may take to start a download before it counts as none.
const DOWNLOAD_START: Duration = Duration::from_secs(15);
/// CDP's code for a session the browser no longer knows.
const SESSION_NOT_FOUND: i64 = -32001;
/// CDP's code for a method the other end does not have.
const METHOD_NOT_FOUND: i64 = -32601;
/// Longest an action waits for the extension to take the `working` status
/// it shows on its own; past it, the action goes on without.
const STATUS_TIMEOUT: Duration = Duration::from_secs(2);
/// What `okyra status` says outside extension mode.
pub(crate) const NO_OVERLAY: &str =
    "the status overlay shows only in extension mode (OKYRA_CONNECT=extension); nothing to show";

/// The isolated world okyra's own scripts run in; see `Page::world`.
const WORLD: &str = "okyra";

const SNAPSHOT_JS: &str = include_str!("snapshot.js");
const SNAPSHOT_MAX_LINES: usize = 400;
const EXTRACT_LIMIT: usize = 200;
/// Most separate texts a hover returns.
const HOVER_LIMIT: usize = 8;
/// Tallest or widest full page shot, in CSS pixels; Chromium draws no
/// bigger image.
const FULL_SHOT_MAX: f64 = 16_384.0;
/// The phone `viewport --mobile` emulates when given no size: an iPhone 15.
const PHONE_SIZE: (u32, u32) = (390, 844);

/// Role, name and visibility rules, shared by snapshots and targets.
const ELEMENTS_JS: &str = include_str!("elements.js");

/// Finds an element by snapshot ref (`@e7`), role and name (`button "Next"`)
/// or CSS selector.
static FIND_JS: LazyLock<String> =
    LazyLock::new(|| format!("(target) => ({ELEMENTS_JS}).find(target)"));

/// Called as (find, selector). Centres the element in the viewport and
/// returns its middle. Elements with no size cannot be clicked, so they count
/// as missing. A snapshot ref that is gone never comes back, so it answers
/// `stale` instead of making the caller wait.
const LOCATE_JS: &str = r#"(find, selector) => {
  const el = find(selector);
  if (!el || !el.isConnected) return /^\s*(@e|e)?\d+\s*$/.test(selector) ? "stale" : null;
  el.scrollIntoView({ block: "center", inline: "center" });
  const r = el.getBoundingClientRect();
  if (r.width === 0 || r.height === 0) return null;
  return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
}"#;

/// Called as (find, selector). Like LOCATE_JS, but scrolls the element only
/// as far as needed and returns its box in viewport points.
const BOX_JS: &str = r#"(find, selector) => {
  const el = find(selector);
  if (!el || !el.isConnected) return /^\s*(@e|e)?\d+\s*$/.test(selector) ? "stale" : null;
  el.scrollIntoView({ block: "nearest", inline: "nearest" });
  const r = el.getBoundingClientRect();
  if (r.width === 0 || r.height === 0) return null;
  return { x: r.x, y: r.y, width: r.width, height: r.height };
}"#;

/// Called as (lib). Draws a box and ref label over every element the last
/// snapshot gave a ref that is on top at its centre (not behind a modal or
/// a cover), in a top layer popover so modal dialogs do
/// not cover it, and returns one legend line per element:
/// `@e7 button "Next" at 420,260`. ANNOTATE_CLEAR_JS removes the drawing.
const ANNOTATE_JS: &str = r#"(lib) => {
  document.getElementById("__okyra_marks")?.remove();
  const host = document.createElement("div");
  host.id = "__okyra_marks";
  host.setAttribute("popover", "manual");
  host.style.cssText = "position:fixed;inset:0;width:100vw;height:100vh;max-width:none;max-height:none;" +
    "margin:0;padding:0;border:0;background:transparent;overflow:visible;pointer-events:none;z-index:2147483647";
  const root = host.attachShadow({ mode: "closed" });
  const legend = [];
  for (const [ref, el] of window.__okyra?.refs ?? []) {
    if (!el.isConnected || !lib.visible(el)) continue;
    const r = el.getBoundingClientRect();
    if (!r.width || !r.height || r.bottom <= 0 || r.right <= 0 || r.top >= innerHeight || r.left >= innerWidth) continue;
    const x = Math.round(r.left + r.width / 2), y = Math.round(r.top + r.height / 2);
    const hit = lib.atPoint(x, y);
    const onTop = hit && (el.contains(hit) || [...(el.labels ?? [])].some((l) => l.contains(hit)));
    if (!onTop) continue;
    const box = document.createElement("div");
    box.style.cssText = `position:fixed;left:${r.left}px;top:${r.top}px;width:${r.width}px;height:${r.height}px;` +
      "outline:2px solid #e11d48;box-sizing:border-box";
    const tag = document.createElement("span");
    tag.textContent = ref;
    tag.style.cssText = `position:absolute;left:-2px;top:${r.top >= 14 ? -14 : 0}px;` +
      "font:bold 11px/13px monospace;color:#fff;background:#e11d48;padding:0 2px;white-space:nowrap";
    box.append(tag);
    root.append(box);
    legend.push(`@${ref} ${lib.role(el)} "${lib.name(el)}" at ${x},${y}`);
  }
  document.documentElement.append(host);
  host.showPopover?.();
  return legend;
}"#;

const ANNOTATE_CLEAR_JS: &str = r#"document.getElementById("__okyra_marks")?.remove()"#;

/// Called as (find, selector, text) on a focused field, so typed text
/// replaces what is there. Inputs drawn as pickers ignore typed keys, so
/// their value is set directly, with the events a user edit fires, and this
/// returns true. Otherwise it selects the old text and returns false, and
/// real typing follows.
const PREPARE_TYPE_JS: &str = r#"(find, selector, text) => {
  const el = find(selector);
  const pickers = ["date", "time", "datetime-local", "month", "week", "color", "range"];
  if (el?.tagName === "INPUT" && pickers.includes(el.type)) {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(el, text);
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
    return true;
  }
  if (el?.select) el.select();
  else if (el?.isContentEditable) getSelection().selectAllChildren(el);
  return false;
}"#;

/// Called as (find, selector, text). Sets a plain text field's value with no
/// click and no focus, and fires the events typing fires. Returns false for
/// anything else (contenteditable, a disabled field, a missing target).
/// Used through the okyra extension's relay: focusing a field can make a
/// password manager (Bitwarden) open its menu, a frame of another extension,
/// and while it is there Chrome takes the tab from okyra.
const FILL_UNFOCUSED_JS: &str = r#"function fillUnfocused(find, selector, text) {
  const el = find(selector);
  const textTypes = ["text", "email", "tel", "url", "search", "number", "password"];
  const proto =
    el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype
    : el instanceof HTMLInputElement && textTypes.includes(el.type) ? HTMLInputElement.prototype
    : null;
  if (!proto || el.disabled || el.readOnly) return false;
  Object.getOwnPropertyDescriptor(proto, "value").set.call(el, text);
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.dispatchEvent(new Event("change", { bubbles: true }));
  return true;
}"#;

/// Called as (find, selector, value). Picks the option whose value or
/// visible text is `value` and fires the events a user pick fires. Returns
/// { picked } with the option's text, or { options } listing every option
/// when nothing matches.
const SELECT_JS: &str = r#"(find, selector, value) => {
  const el = find(selector);
  const option = [...(el?.options || [])].find((o) => o.value === value || o.text.trim() === value);
  if (!option) return { options: [...(el?.options || [])].map((o) => o.text.trim()) };
  // The prototype setter, as for pickers, so frameworks that track the
  // value (React) see the change.
  Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set.call(el, option.value);
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.dispatchEvent(new Event("change", { bubbles: true }));
  return { picked: option.text.trim() };
}"#;

/// Called as (find, target). The file input the target is, the one its
/// label points at, or the first one inside it. File inputs are often hidden
/// behind a styled button, so unlike LOCATE_JS this needs no size. With no
/// input, "button" for something clickable, as on LinkedIn, whose upload
/// button makes a detached input on click, and "zone" for anything else,
/// such as a drop zone; null when the target is missing.
const FILE_INPUT_JS: &str = r#"(find, target) => {
  const el = find(target);
  const isFile = (e) => e instanceof HTMLInputElement && e.type === "file";
  if (!el) return null;
  if (isFile(el)) return el;
  if (isFile(el.control)) return el.control;
  const input = el.querySelector('input[type="file"]');
  if (input) return input;
  const clickable = 'button, a[href], label, summary, [role="button"], input[type="button"], input[type="submit"]';
  return el.closest(clickable) ? "button" : "zone";
}"#;

/// Called as (lib, target, limit). Every visible match of a CSS selector or
/// bare role, or the one element of a ref or role and name, as items: table
/// rows as arrays of cell texts, list items and other elements as their text
/// with lines joined by " | ". Returns null when nothing matches yet.
const EXTRACT_JS: &str = r#"(lib, target, limit) => {
  const text = (el) => el.innerText.split("\n").map((line) => lib.clean(line, 200)).filter(Boolean).join(" | ");
  const row = (tr) => [...tr.cells].map((cell) => lib.clean(cell.innerText, 200));
  const items = (el) => {
    if (el.tagName === "TABLE") return [...el.rows].filter(lib.visible).map(row);
    if (el.tagName === "TR") return [row(el)];
    if (el.tagName === "UL" || el.tagName === "OL") return [...el.children].filter(lib.visible).map(text);
    return [text(el)];
  };
  const single = target.startsWith("@") || /^[a-z]+\s+"/.test(target.trim());
  const found = single ? [lib.find(target)].filter(Boolean) : lib.findAll(target);
  if (!found.length) return null;
  const all = found.flatMap(items);
  return all.length > limit ? [...all.slice(0, limit), `… ${all.length - limit} more, raise limit to see them`] : all;
}"#;

/// Called as (lib, until). Names the first condition of a repeat's `until`
/// that holds, or null.
const UNTIL_JS: &str = r#"(lib, until) => {
  const shown = (target) => { const el = target && lib.find(target); return !!el && el.isConnected && lib.visible(el); };
  if (until.gone && !shown(until.gone)) return "gone";
  if (until.disabled) {
    const el = lib.find(until.disabled);
    if (!shown(until.disabled) || el.disabled || el.getAttribute("aria-disabled") === "true") return "disabled";
  }
  if (until.visible && shown(until.visible)) return "visible";
  if (until.text && document.body.innerText.toLowerCase().includes(until.text.toLowerCase())) return "text";
  return null;
}"#;

/// Called as (lib, target). The items an `each` step visits, marked with
/// `data-okyra-each` so each one can be clicked by its number. One match
/// that is a list, table or other container (not a control itself) gives
/// one item per row or list entry: its first link, else its first control,
/// else the row. A container of another kind gives its links. Otherwise
/// every match is an item. Returns null while nothing matches.
const EACH_ITEMS_JS: &str = r##"(lib, target) => {
  const found = lib.findAll(target).filter((el) => el.isConnected && lib.visible(el));
  if (!found.length) return null;
  const control = (el) => lib.interactive(el) || el.closest("a[href]");
  let items = found;
  if (found.length === 1 && !control(found[0])) {
    const box = found[0];
    const tag = box.tagName;
    const rows = ["TABLE", "TBODY"].includes(tag) ? [...box.querySelectorAll("tr")].filter((tr) => tr.querySelector("td"))
      : ["UL", "OL"].includes(tag) ? [...box.children]
      : null;
    const first = (row) => row.querySelector("a[href]") || [...row.querySelectorAll(lib.INTERACTIVE_SELECTOR)].find(lib.interactive) || row;
    items = rows ? rows.filter(lib.visible).map(first) : [...box.querySelectorAll("a[href]")].filter(lib.visible);
  }
  document.querySelectorAll("[data-okyra-each]").forEach((el) => el.removeAttribute("data-okyra-each"));
  return items.map((el, i) => {
    el.setAttribute("data-okyra-each", String(i));
    const link = el.closest("a[href]") || el.querySelector("a[href]");
    const follow = link && ["http:", "https:", "file:"].includes(link.protocol) && !link.getAttribute("href").startsWith("#");
    const own = lib.interactive(el) ? lib.name(el) : lib.clean(el.innerText, 80);
    // A button in a row says "Open"; the row says whose it is.
    const row = el.closest("tr, li");
    const label = !link && row && row !== el ? lib.clean(row.innerText, 80) : own || lib.clean(link?.innerText, 80);
    return { label, href: follow ? link.href : null };
  });
}"##;

/// Called as (find, target, x, y). True when the mouse at x, y already rests
/// on the target and the top left corner is off it, so a hover must leave
/// first to show anything new.
const HOVER_LEAVE_JS: &str = r#"(find, target, x, y) => {
  const el = find(target);
  const on = (px, py) => { const at = document.elementFromPoint(px, py); return !!el && !!at && el.contains(at); };
  return on(x, y) && !on(0, 0);
}"#;

/// Called as (lib). Before a hover: remembers every visible element and
/// starts watching text changes, so `HOVER_SHOWN_JS` can tell what the hover
/// showed.
const HOVER_WATCH_JS: &str = r#"(lib) => {
  window.__okyraHover?.observer.disconnect();
  const shown = new Set([...document.querySelectorAll("body *")].filter(lib.visible));
  const changed = new Set();
  const observer = new MutationObserver((records) => {
    for (const r of records) {
      const el = r.type === "characterData" ? r.target.parentElement : r.target;
      if (el) changed.add(el);
    }
  });
  observer.observe(document.body, { subtree: true, childList: true, characterData: true });
  window.__okyraHover = { shown, changed, observer };
}"#;

/// Called as (lib, target, limit). After a hover: the text of what appeared
/// or changed (a tooltip, a popover, a panel), outermost elements only, then
/// the target's description (aria-describedby, an SVG title, a title
/// attribute) when not already in it. An element whose change holds the
/// target is a re-render around it, not something the hover showed.
const HOVER_SHOWN_JS: &str = r#"(lib, target, limit) => {
  const state = window.__okyraHover;
  if (!state) return [];
  state.observer.disconnect();
  delete window.__okyraHover;
  const el = lib.find(target);
  const text = (e) => lib.clean(e.innerText ?? e.textContent, 300);
  const fresh = [...document.querySelectorAll("body *")].filter((e) => !state.shown.has(e) && lib.visible(e));
  const changed = [...state.changed].filter((e) => e.isConnected && lib.visible(e) && !(el && e.contains(el)));
  let hits = [...new Set([...fresh, ...changed])].filter((e) => text(e));
  hits = hits.filter((e) => !hits.some((other) => other !== e && other.contains(e)));
  const texts = [...new Set(hits.map(text))];
  const described = (el?.getAttribute("aria-describedby") || "").split(/\s+/).filter(Boolean)
    .map((id) => lib.clean(document.getElementById(id)?.textContent, 300));
  const title = el?.querySelector(":scope > title")?.textContent || el?.closest("[title]")?.getAttribute("title");
  for (const extra of [...described, lib.clean(title, 300)]) {
    if (extra && !texts.some((t) => t.includes(extra))) texts.push(extra);
  }
  return texts.length > limit ? [...texts.slice(0, limit), `… ${texts.length - limit} more`] : texts;
}"#;

/// Called as (n). Makes item n of an `each` the one `@item` finds.
const MARK_ITEM_JS: &str = r#"(n) => {
  document.querySelectorAll("[data-okyra-item]").forEach((el) => el.removeAttribute("data-okyra-item"));
  document.querySelector(`[data-okyra-each="${n}"]`)?.setAttribute("data-okyra-item", "");
}"#;

/// Address and visible text of the page, hashed, so a repeat can tell when a
/// run changed nothing (the last page, the end of a list).
const FINGERPRINT_JS: &str = r#"(() => {
  const t = location.href + "\n" + document.body.innerText;
  let h = 0;
  for (let i = 0; i < t.length; i++) h = (Math.imul(h, 31) + t.charCodeAt(i)) | 0;
  return h + ":" + t.length;
})()"#;

/// One item an `each` step visits: its text and, for a link, where it goes.
#[derive(Debug, Clone, serde::Deserialize)]
pub(crate) struct EachItem {
    pub label: String,
    pub href: Option<String>,
}

/// Start of the first URL of every tab okyra opens in an attached browser.
/// CDP cannot make tab groups, so the okyra extension watches for it.
pub const OKYRA_TAB_MARK: &str = "about:blank#okyra";

/// The okyra extension's id. The `key` in `extension/manifest.json` pins it,
/// so okyra finds its own worker by URL and never runs code in another
/// extension.
const EXTENSION_ID: &str = "imekdappiefkdejdikiodppgaekcdmne";
/// The extension's alarm wakes a stopped worker every 30 s; wait a little longer.
const EXTENSION_WAKE: Duration = Duration::from_secs(35);
/// How long a tab the extension opened takes to show up as a target.
const EXTENSION_TAB_TIMEOUT: Duration = Duration::from_secs(5);

/// CDP opens a new tab in the browser profile used last, which can be the
/// person's work profile. The okyra extension lives in the profile okyra
/// should use, so it opens the tab there, behind the current one. Each tab
/// gets its own mark, so it can be told apart from tabs opened at once.
///
/// Costs a few CDP calls per new tab; it buys tabs in the right profile.
async fn open_through_extension(cdp: &Connection, profile: Option<&str>) -> Result<String> {
    let worker = extension_worker(cdp, profile).await?;
    let opened = find_extension_tab(cdp, &worker, &next_mark()).await;
    // A failed detach must not hide what happened to the tab.
    let _ = cdp
        .call("Target.detachFromTarget", json!({ "sessionId": worker }))
        .await;
    opened
}

/// A URL unique to one tab the extension opens, so it can be found among tabs
/// opened at the same time.
fn next_mark() -> String {
    static NEXT_TAB: AtomicU64 = AtomicU64::new(1);
    format!(
        "{OKYRA_TAB_MARK}-{}-{}",
        std::process::id(),
        NEXT_TAB.fetch_add(1, Ordering::Relaxed)
    )
}

async fn find_extension_tab(cdp: &Connection, worker: &str, mark: &str) -> Result<String> {
    let create = format!(
        "chrome.tabs.create({{ url: {}, active: false }}).then(t => t.id)",
        json!(mark)
    );
    let tab_id = evaluate_in(cdp, worker, &create).await?;
    let deadline = Instant::now() + EXTENSION_TAB_TIMEOUT;
    loop {
        let targets = cdp.call("Target.getTargets", json!({})).await?;
        let tab = targets["targetInfos"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|t| t["type"] == "page" && t["url"] == mark);
        if let Some(tab) = tab {
            return str_field(tab, "targetId");
        }
        if Instant::now() > deadline {
            // Leave no tab nobody owns in the person's browser.
            let _ = evaluate_in(cdp, worker, &format!("chrome.tabs.remove({tab_id})")).await;
            return Err(Error::Timeout(
                EXTENSION_TAB_TIMEOUT,
                "the extension's new tab",
            ));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Attaches to the okyra extension's service worker and returns the session.
/// With a `profile`, it uses the worker running in that browser profile and
/// fails rather than open tabs in another one. Without, the extension must
/// run in exactly one profile, so okyra knows which one to use.
async fn extension_worker(cdp: &Connection, profile: Option<&str>) -> Result<String> {
    let url = format!("chrome-extension://{EXTENSION_ID}/background.js");
    let deadline = Instant::now() + EXTENSION_WAKE;
    loop {
        let targets = cdp.call("Target.getTargets", json!({})).await?;
        let workers: Vec<&Value> = targets["targetInfos"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|t| t["type"] == "service_worker" && t["url"] == url.as_str())
            .collect();
        if let (Some(wanted), false) = (profile, workers.is_empty()) {
            for worker in workers {
                let target_id = str_field(worker, "targetId")?;
                let session = attach(cdp, &target_id).await?;
                if profile_matches(&worker_profile(cdp, &session, &target_id).await?, wanted) {
                    return Ok(session);
                }
                let _ = cdp
                    .call("Target.detachFromTarget", json!({ "sessionId": session }))
                    .await;
            }
            return Err(Error::Extension(format!(
                "the okyra extension does not run in the browser profile {wanted:?}. Load extension/ in that profile (see README)"
            )));
        }
        match workers.as_slice() {
            [worker] => return attach(cdp, &str_field(worker, "targetId")?).await,
            [] if Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            [] => {
                return Err(Error::Extension(format!(
                    "the okyra extension did not answer within {EXTENSION_WAKE:?}. Load extension/ in the browser profile okyra should use, or reload it (see README)"
                )));
            }
            many => {
                return Err(Error::Extension(format!(
                    "the okyra extension runs in {} browser profiles. Set OKYRA_PROFILE to the one okyra should use, or keep the extension only there",
                    many.len()
                )));
            }
        }
    }
}

async fn attach(cdp: &Connection, target_id: &str) -> Result<String> {
    let session = cdp
        .call(
            "Target.attachToTarget",
            json!({ "targetId": target_id, "flatten": true }),
        )
        .await?;
    str_field(&session, "sessionId")
}

/// The profile folder an extension worker runs in. No extension API names
/// the profile, so the worker opens a tab, okyra reads `chrome://version` in
/// it and closes it. That costs one short tab, so it is learnt once per worker.
async fn worker_profile(cdp: &Connection, worker: &str, worker_target: &str) -> Result<PathBuf> {
    static KNOWN: LazyLock<Mutex<HashMap<String, PathBuf>>> = LazyLock::new(Mutex::default);
    if let Some(path) = KNOWN.lock().unwrap().get(worker_target) {
        return Ok(path.clone());
    }
    let tab = find_extension_tab(cdp, worker, &next_mark()).await?;
    let read = read_profile_path(cdp, &tab).await;
    let _ = cdp
        .call("Target.closeTarget", json!({ "targetId": tab }))
        .await;
    let path = read?;
    KNOWN
        .lock()
        .unwrap()
        .insert(worker_target.to_owned(), path.clone());
    Ok(path)
}

async fn read_profile_path(cdp: &Connection, tab: &str) -> Result<PathBuf> {
    let session = attach(cdp, tab).await?;
    cdp.call_session(
        &session,
        "Page.navigate",
        json!({ "url": "chrome://version" }),
    )
    .await?;
    let deadline = Instant::now() + EXTENSION_TAB_TIMEOUT;
    loop {
        let path = evaluate_in(
            cdp,
            &session,
            "document.querySelector('#profile_path')?.innerText ?? null",
        )
        .await
        .unwrap_or(Value::Null);
        if let Some(path) = path.as_str().filter(|p| !p.is_empty()) {
            return Ok(PathBuf::from(path));
        }
        if Instant::now() > deadline {
            return Err(Error::Timeout(EXTENSION_TAB_TIMEOUT, "chrome://version"));
        }
        tokio::time::sleep(ELEMENT_POLL).await;
    }
}

/// `wanted` is a profile's folder (`Profile 3`) or the name the person gave
/// it (`STH Labs`), which the browser keeps in `Local State` next to the folders.
fn profile_matches(path: &Path, wanted: &str) -> bool {
    let Some(folder) = path.file_name().and_then(|f| f.to_str()) else {
        return false;
    };
    if folder.eq_ignore_ascii_case(wanted.trim()) {
        return true;
    }
    let state = path
        .parent()
        .and_then(|dir| std::fs::read(dir.join("Local State")).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    state.is_some_and(|state| {
        state["profile"]["info_cache"][folder]["name"]
            .as_str()
            .is_some_and(|name| name.trim().eq_ignore_ascii_case(wanted.trim()))
    })
}

/// Runs a script in an attached target that is not a page, such as a
/// service worker, and returns its value.
async fn evaluate_in(cdp: &Connection, session: &str, expression: &str) -> Result<Value> {
    let reply = cdp
        .call_session(
            session,
            "Runtime.evaluate",
            json!({ "expression": expression, "awaitPromise": true, "returnByValue": true }),
        )
        .await?;
    if let Some(details) = reply.get("exceptionDetails") {
        return Err(Error::Script(details.to_string()));
    }
    Ok(reply["result"]["value"].clone())
}

/// Closes a tab okyra opened, by target id. A tab that is gone already,
/// closed by the person or the browser, counts as closed.
pub(crate) async fn close_target(cdp: &Connection, target_id: &str) -> Result<()> {
    match cdp
        .call("Target.closeTarget", json!({ "targetId": target_id }))
        .await
    {
        Err(okyra_cdp::Error::Protocol { message, .. })
            if message.starts_with("No target with given id") =>
        {
            Ok(())
        }
        closed => closed.map(drop).map_err(Into::into),
    }
}

/// One tab, attached through a flat CDP session.
pub struct Page {
    pub label: String,
    pub target_id: String,
    session_id: String,
    cdp: Connection,
    /// Next snapshot ref number. Kept here, not in the page, so refs never
    /// repeat across navigations and an old ref cannot hit a new element.
    next_ref: AtomicU64,
    settle: Settle,
    dialogs: Dialogs,
    /// okyra's isolated world in the current document: the document count
    /// from `settle` it was made in, and its execution context id.
    world: Mutex<Option<(u64, Value)>>,
    /// Requests, and console messages once asked, for `network` and `console`.
    logs: Logs,
    /// Where the last click or hover left the mouse.
    mouse: Mutex<Option<(f64, f64)>>,
    /// True in someone's own browser, whose download settings stay theirs.
    attached: bool,
    /// The user agent okyra set when the tab opened, if any; `viewport`
    /// puts it back when it leaves phone mode.
    agent: Option<String>,
    /// The screen size `viewport` emulates, as sent to the browser.
    metrics: Mutex<Option<Value>>,
    /// The tab group the tab is in; None for the extension's default.
    group: Mutex<Option<String>>,
    /// True once the browser let go of the tab's session: the tab closed,
    /// Cancel was pressed on the debugging bar, or the browser restarted.
    gone: Arc<watch::Sender<bool>>,
    /// Sets `gone` when the browser says so; stops with the page.
    detach_watch: tokio::task::JoinHandle<()>,
    /// Request filtering for the page's profile; off on `full`.
    intercept: Intercept,
}

impl Drop for Page {
    fn drop(&mut self) {
        self.detach_watch.abort();
    }
}

/// Sets `gone` on the `Target.detachedFromTarget` for `session_id`.
fn watch_detach(
    mut events: broadcast::Receiver<okyra_cdp::Event>,
    session_id: &str,
    gone: Arc<watch::Sender<bool>>,
) -> tokio::task::JoinHandle<()> {
    let session_id = session_id.to_owned();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(e)
                    if e.method == "Target.detachedFromTarget"
                        && e.params["sessionId"] == session_id.as_str() =>
                {
                    gone.send_replace(true);
                    return;
                }
                // A missed detach still shows as SESSION_NOT_FOUND on the next call.
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    })
}

impl Page {
    /// In someone's own browser (`attached`) the okyra extension opens the
    /// tab, behind their current one, and files it in a tab group: `group`
    /// through the extension's relay, else "Okyra". Without the relay,
    /// `profile` picks the browser profile when the extension runs in several.
    pub(crate) async fn open(
        cdp: &Connection,
        label: &str,
        attached: bool,
        group: Option<&str>,
        profile: Option<&str>,
    ) -> Result<Self> {
        let target_id = if attached && !cdp.is_relay() {
            open_through_extension(cdp, profile).await?
        } else {
            let mut params = json!({ "url": "about:blank" });
            if cdp.is_relay() {
                // The extension opens it in its own profile and files it.
                params["group"] = json!(group);
            }
            let target = cdp.call("Target.createTarget", params).await?;
            str_field(&target, "targetId")?
        };
        let opened = Self::attach(cdp, label, target_id.clone(), attached, group).await;
        if opened.is_err() {
            // Nothing tracks the tab yet, so close it here: else a blank tab
            // stays in the person's browser, and its group with it.
            let closing = cdp.call("Target.closeTarget", json!({ "targetId": target_id }));
            let _ = tokio::time::timeout(STATUS_TIMEOUT, closing).await;
        }
        opened
    }

    /// Attaches to a tab okyra opened and readies it: a new one, or one
    /// whose session the browser let go of while the tab stayed open.
    pub(crate) async fn attach(
        cdp: &Connection,
        label: &str,
        target_id: String,
        attached: bool,
        group: Option<&str>,
    ) -> Result<Self> {
        // Subscribed first, so a detach right after the attach is seen.
        let events = cdp.events();
        let session = cdp
            .call(
                "Target.attachToTarget",
                json!({ "targetId": target_id, "flatten": true }),
            )
            .await?;
        let session_id = str_field(&session, "sessionId")?;
        let (gone, _) = watch::channel(false);
        let gone = Arc::new(gone);
        let mut page = Self {
            detach_watch: watch_detach(events, &session_id, gone.clone()),
            gone,
            label: label.to_owned(),
            // Watch before enabling so no early event is missed.
            settle: Settle::watch(cdp, &session_id, &target_id),
            dialogs: Dialogs::watch(cdp, &session_id),
            logs: Logs::watch(cdp, &session_id),
            world: Mutex::new(None),
            session_id,
            target_id,
            cdp: cdp.clone(),
            next_ref: AtomicU64::new(1),
            mouse: Mutex::new(None),
            attached,
            agent: None,
            metrics: Mutex::new(None),
            group: Mutex::new(group.map(str::to_owned)),
            intercept: Intercept::default(),
        };
        // No Runtime.enable: okyra keeps its footprint in the page small.
        // Its scripts run in their own world instead, and `console` turns
        // the Runtime domain on when asked.
        page.call("Page.enable", json!({})).await?;
        // A background tab is "hidden": the browser stops drawing it, so
        // animation frames, intersection observers and lazy content stall.
        // Focus emulation makes the page visible and focused to itself.
        if attached {
            page.call(
                "Emulation.setFocusEmulationEnabled",
                json!({ "enabled": true }),
            )
            .await?;
        }
        // Sites treat a "HeadlessChrome" user agent as a bot. Send the same
        // string a headful browser of this version sends.
        let version = cdp.call("Browser.getVersion", json!({})).await?;
        if let Some(agent) = version["userAgent"]
            .as_str()
            .filter(|a| a.contains("HeadlessChrome"))
        {
            let agent = agent.replace("HeadlessChrome", "Chrome");
            page.call(
                "Emulation.setUserAgentOverride",
                json!({ "userAgent": agent }),
            )
            .await?;
            page.agent = Some(agent);
        }
        Settle::enable(cdp, &page.session_id).await?;
        page.evaluate_in_page(OBSERVER_JS).await?;
        Ok(page)
    }

    pub(crate) async fn close(&self) -> Result<()> {
        close_target(&self.cdp, &self.target_id).await
    }

    /// Makes the page block what `filter` blocks, from its next request on.
    pub(crate) async fn set_filter(&self, filter: Filter) -> Result<()> {
        if filter.profile == self.intercept.profile()
            && filter.has_lists() == self.intercept.has_lists()
        {
            return Ok(());
        }
        self.unless_gone(
            self.intercept
                .set(&self.cdp, &self.session_id, &self.target_id, filter),
        )
        .await
    }

    pub fn profile(&self) -> Profile {
        self.intercept.profile()
    }

    /// The flat CDP session of the tab, for callers that watch its events.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// True once the browser let go of the tab's session; the session then
    /// takes the tab back, or opens a new one for this label.
    pub(crate) fn is_gone(&self) -> bool {
        *self.gone.borrow()
    }

    /// False once the link this page was attached through is dead; the
    /// session then takes the tab back over a new link.
    pub(crate) fn link_alive(&self) -> bool {
        self.cdp.is_relay() || self.cdp.is_alive()
    }

    pub(crate) fn group(&self) -> Option<String> {
        self.group.lock().unwrap().clone()
    }

    /// Runs `work` unless the tab's session goes first; then it fails at
    /// once with TabGone instead of waiting out its own timeout.
    async fn unless_gone<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        let mut gone = self.gone.subscribe();
        tokio::select! {
            result = work => result,
            _ = gone.wait_for(|gone| *gone) => Err(Error::TabGone(self.label.clone())),
        }
    }

    /// Moves the tab into the tab group titled `group` if it is in another.
    /// Only the okyra extension's relay groups tabs; elsewhere this does
    /// nothing.
    pub(crate) async fn join_group(&self, group: &str) -> Result<()> {
        if !self.cdp.is_relay() || self.group.lock().unwrap().as_deref() == Some(group) {
            return Ok(());
        }
        self.cdp
            .call(
                "Okyra.groupTarget",
                json!({ "targetId": self.target_id, "group": group }),
            )
            .await?;
        *self.group.lock().unwrap() = Some(group.to_owned());
        Ok(())
    }

    pub async fn run(&self, action: &Action) -> Result<Value> {
        // Only an action that changes the page shows working, so reads (a
        // snapshot an agent polls with) leave a waiting status up.
        let changes = matches!(
            action,
            Action::Goto { .. }
                | Action::Back
                | Action::Click { .. }
                | Action::Type { .. }
                | Action::Select { .. }
                | Action::Upload { .. }
                | Action::Press { .. }
                | Action::Scroll { .. }
                | Action::Hover { .. }
                | Action::Download { .. }
                | Action::Viewport { .. }
                | Action::Drag { .. }
                | Action::Paste { .. }
                | Action::Dialog { .. }
        );
        // A click, a type or a hover says so once it knows its point, so
        // the dot moves in the same message.
        let at_point = matches!(
            action,
            Action::Click { .. }
                | Action::Type { .. }
                | Action::Hover { .. }
                | Action::Download { .. }
                | Action::Drag { .. }
                | Action::Paste { .. }
        );
        if !matches!(action, Action::Dialog { .. }) {
            self.dialogs.check_none_open()?;
        }
        // The person took the tab over: okyra waits, never fights them.
        if changes {
            self.wait_for_control().await?;
        }
        if changes && !at_point {
            self.show_action(true, None).await;
        }
        // An action that opens a dialog stops there and returns it.
        let work = self.dialogs.unless_opens(self.run_action(action));
        let result = self.unless_gone(work).await;
        // Answers given first are for the dialogs of the next action that
        // changes the page, so a leftover one never answers a later dialog.
        if changes && !matches!(action, Action::Dialog { .. }) {
            self.dialogs.forget_queued();
        }
        if changes {
            self.show_action(false, None).await;
        }
        result.map_err(control::from_refusal)
    }

    /// Okyra.status for this tab, the extension's status overlay.
    fn status_params(
        &self,
        state: StatusState,
        message: Option<&str>,
        point: Option<(f64, f64)>,
        active: Option<bool>,
    ) -> Value {
        // No `active` means the agent asked for it, not an action.
        let mut params = json!({
            "targetId": self.target_id,
            "state": state.as_str(),
            "group": self.group(),
            "explicit": active.is_none(),
        });
        if let Some(active) = active {
            params["active"] = json!(active);
        }
        if let Some(message) = message {
            params["message"] = json!(message);
        }
        if let Some((x, y)) = point {
            params["point"] = json!({ "x": x, "y": y });
        }
        params
    }

    /// Shows `working` while an action runs (`active`), with the dot at
    /// `point` when it acts on one; the idle wait starts once it ended.
    /// Best effort: an older extension, or one slow to answer, never fails
    /// or holds up the action.
    async fn show_action(&self, active: bool, point: Option<(f64, f64)>) {
        if !self.cdp.is_relay() {
            return;
        }
        let params = self.status_params(StatusState::Working, None, point, Some(active));
        let shown = self.cdp.call("Okyra.status", params);
        let _ = tokio::time::timeout(STATUS_TIMEOUT, shown).await;
    }

    /// `okyra status`: shows `state` in this tab; `waiting` stays until the
    /// next action. Only the okyra extension's relay draws it.
    async fn show_status(&self, state: StatusState, message: Option<&str>) -> Result<Value> {
        if !self.cdp.is_relay() {
            return Ok(json!(NO_OVERLAY));
        }
        let params = self.status_params(state, message, None, None);
        match self.cdp.call("Okyra.status", params).await {
            // Says who has the tab, so an agent knows whether to act.
            Ok(_) => self.control().await,
            Err(okyra_cdp::Error::Protocol {
                code: METHOD_NOT_FOUND,
                ..
            }) => Err(Error::Extension(
                "this okyra extension shows no status; reload it on brave://extensions to get 0.4.0"
                    .to_owned(),
            )),
            Err(err) => Err(err.into()),
        }
    }

    async fn run_action(&self, action: &Action) -> Result<Value> {
        let result = self.dispatch(action).await?;
        if matches!(
            action,
            Action::Click { .. }
                | Action::Type { .. }
                | Action::Upload { .. }
                | Action::Select { .. }
                | Action::Press { .. }
                | Action::Scroll { .. }
                | Action::Viewport { .. }
                | Action::Drag { .. }
                | Action::Paste { .. }
                | Action::Dialog { .. }
        ) {
            self.settle_quietly(ACTION_QUIET).await?;
        }
        Ok(result)
    }

    async fn dispatch(&self, action: &Action) -> Result<Value> {
        match action {
            Action::Goto {
                url,
                ready,
                quiet_ms,
                timeout_ms,
                ..
            } => {
                let ready = ready.unwrap_or_default();
                let quiet = quiet_ms.map_or(DOM_QUIET, Duration::from_millis);
                let cap = timeout_ms.map_or(DOM_CAP, Duration::from_millis);
                self.goto(&with_scheme(url), ready, quiet, cap).await
            }
            Action::Click {
                target,
                double,
                right,
            } => {
                let button = if *right { "right" } else { "left" };
                let count = if *double { 2 } else { 1 };
                self.click_as(target, button, count).await?;
                Ok(Value::Null)
            }
            Action::Drag { from, to } => self.drag(from, to).await,
            Action::Paste { target, text, html } => {
                self.paste(target, text.as_deref(), html.as_deref()).await
            }
            Action::Type { target, text } => {
                if self.cdp.is_relay() {
                    let fill = format!(
                        "({FILL_UNFOCUSED_JS})({}, {}, {})",
                        *FIND_JS,
                        json!(target),
                        json!(text)
                    );
                    if self.evaluate(&fill).await? == true {
                        return Ok(Value::Null);
                    }
                }
                self.click(target).await?;
                let expression = format!(
                    "({PREPARE_TYPE_JS})({}, {}, {})",
                    *FIND_JS,
                    json!(target),
                    json!(text)
                );
                if self.evaluate(&expression).await? != true {
                    self.call("Input.insertText", json!({ "text": text }))
                        .await?;
                }
                Ok(Value::Null)
            }
            Action::Select { target, value } => self.select(target, value).await,
            Action::Upload { target, files, via } => self.upload(target, files, *via).await,
            Action::Hover { target } => self.hover(target).await,
            Action::Download {
                target,
                to,
                timeout_ms,
            } => {
                let timeout = Duration::from_millis(timeout_ms.unwrap_or(DOWNLOAD_TIMEOUT_MS));
                self.download(target, to.as_deref(), timeout).await
            }
            Action::Press { key } => self.press(key).await.map(|()| Value::Null),
            Action::Scroll { target, dx, dy } => self.scroll(target.as_deref(), *dx, *dy).await,
            Action::Evaluate { expression } => self.evaluate_in_page(expression).await,
            Action::Text { target } => self.text(target).await,
            Action::Read { max_chars } => self.read(max_chars.unwrap_or(read::READ_LIMIT)).await,
            Action::Back => self.back().await,
            Action::Extract { target, limit } => {
                self.extract(target, limit.unwrap_or(EXTRACT_LIMIT)).await
            }
            Action::Repeat { .. } => Err(Error::PlanOnly("repeat")),
            Action::Each { .. } => Err(Error::PlanOnly("each")),
            Action::Screenshot {
                path,
                annotate,
                full,
                target,
            } => {
                self.screenshot(path.clone(), *annotate, *full, target.as_deref())
                    .await
            }
            Action::Viewport {
                width,
                height,
                mobile,
                dark,
            } => self.viewport(*width, *height, *mobile, *dark).await,
            Action::Wait { ms: Some(ms), .. } => {
                tokio::time::sleep(Duration::from_millis(*ms)).await;
                Ok(json!({ "waited_ms": ms }))
            }
            Action::Wait {
                ms: None,
                quiet_ms,
                timeout_ms,
            } => {
                let quiet = quiet_ms.map_or(LOAD_QUIET, Duration::from_millis);
                let timeout = timeout_ms.map_or(SETTLE_TIMEOUT, Duration::from_millis);
                let waited = self.settle.wait(quiet, timeout).await?;
                Ok(json!({ "waited_ms": waited.as_millis() as u64 }))
            }
            Action::Snapshot {
                interactive,
                max_lines,
            } => {
                let outline = self
                    .snapshot(*interactive, max_lines.unwrap_or(SNAPSHOT_MAX_LINES))
                    .await?;
                let control = self.control().await?;
                if control::is_human(&control) {
                    return Ok(Value::String(control::snapshot_note(&control) + &outline));
                }
                Ok(Value::String(outline))
            }
            Action::Status { state, message } => self.show_status(*state, message.as_deref()).await,
            Action::Handoff {
                message,
                until_url,
                until,
                timeout_ms,
            } => {
                let timeout = Duration::from_millis(timeout_ms.unwrap_or(handoff::TIMEOUT_MS));
                self.handoff(message, until_url.as_deref(), until.as_deref(), timeout)
                    .await
            }
            Action::Dialog { answer, text } => self.dialogs.answer(*answer, text.clone()).await,
            Action::Console { errors } => self
                .logs
                .console(&self.cdp, &self.session_id, *errors)
                .await
                .map(Value::String),
            Action::Network { body: Some(id), .. } => self
                .logs
                .body(&self.cdp, &self.session_id, *id)
                .await
                .map(Value::String),
            Action::Network { url, body: None } => Ok(json!(self.logs.network(url.as_deref()))),
        }
    }

    async fn goto(&self, url: &str, ready: Ready, quiet: Duration, cap: Duration) -> Result<Value> {
        let started = Instant::now();
        let blocked_before = self.intercept.blocked();
        // Subscribe first so a fast load cannot fire before we listen.
        let mut events = self.cdp.events();
        let nav = self.call("Page.navigate", json!({ "url": url })).await?;
        if let Some(error) = nav["errorText"].as_str().filter(|e| !e.is_empty()) {
            return Err(Error::Navigation(format!("{url}: {error}")));
        }
        // DOM mode waits for DOMContentLoaded, not the load event, and
        // gives up on both at its cap.
        let (fired, wait_limit) = match ready {
            Ready::Load => ("Page.loadEventFired", NAVIGATION_TIMEOUT),
            Ready::Dom => ("Page.domContentEventFired", cap),
        };
        // No loaderId means a same document jump (a #hash), which fires no load.
        if nav["loaderId"].is_string() {
            let loaded = tokio::time::timeout(wait_limit, async {
                loop {
                    match events.recv().await {
                        Ok(e)
                            if (e.method == fired || e.method == "Page.loadEventFired")
                                && self.owns(&e) =>
                        {
                            return Ok(());
                        }
                        Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                        Err(_) => return Err(Error::Cdp(okyra_cdp::Error::Closed)),
                    }
                }
            })
            .await;
            match (loaded, ready) {
                (Ok(result), _) => result?,
                (Err(_), Ready::Load) => {
                    return Err(Error::Timeout(NAVIGATION_TIMEOUT, "page load"));
                }
                // At the cap a DOM mode goto returns what the page has.
                (Err(_), Ready::Dom) => {}
            }
        }
        let settled = match ready {
            Ready::Load => self.settle_quietly(LOAD_QUIET).await?,
            Ready::Dom => {
                let left = cap.saturating_sub(started.elapsed());
                match self.settle.wait_dom(quiet, left).await {
                    Ok(_) => true,
                    Err(Error::Timeout(..)) => false,
                    Err(err) => return Err(err),
                }
            }
        };
        let mut info = self.location().await?;
        info["settled"] = json!(settled);
        if ready == Ready::Dom {
            info["ms"] = json!(started.elapsed().as_millis() as u64);
        }
        let profile = self.intercept.profile();
        if profile.blocks_anything() {
            info["profile"] = json!(profile);
            info["blocked"] = json!(self.intercept.blocked() - blocked_before);
        }
        Ok(info)
    }

    /// Waits for the page to settle. A page that never settles (ads, live
    /// tickers) is reported as `false`, not as an error.
    async fn settle_quietly(&self, quiet: Duration) -> Result<bool> {
        match self.settle.wait(quiet, SETTLE_TIMEOUT).await {
            Ok(_) => Ok(true),
            Err(Error::Timeout(..)) => Ok(false),
            Err(err) => Err(err),
        }
    }

    async fn click(&self, selector: &str) -> Result<()> {
        self.click_as(selector, "left", 1).await
    }

    /// Moves the real mouse over the target, waits for the page to settle,
    /// and returns the text the hover showed, joined by " | ", or null when
    /// nothing appeared. One step instead of a mouse event script and a
    /// snapshot to find the tooltip.
    async fn hover(&self, target: &str) -> Result<Value> {
        let (x, y) = point(&self.locate(target).await?);
        self.show_action(true, Some((x, y))).await;
        // A mouse already on the target (the click that opened an `each`
        // item) fires no new enter events, so it leaves first.
        let last = *self.mouse.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((lx, ly)) = last {
            let leave = format!(
                "({HOVER_LEAVE_JS})({}, {}, {lx}, {ly})",
                *FIND_JS,
                json!(target)
            );
            if self.evaluate(&leave).await? == true {
                self.move_mouse(0.0, 0.0).await?;
                self.settle_quietly(ACTION_QUIET).await?;
            }
        }
        self.evaluate(&format!("({HOVER_WATCH_JS})({ELEMENTS_JS})"))
            .await?;
        self.move_mouse(x, y).await?;
        self.settle_quietly(ACTION_QUIET).await?;
        let expression = format!(
            "({HOVER_SHOWN_JS})({ELEMENTS_JS}, {}, {HOVER_LIMIT})",
            json!(target)
        );
        let texts = self.evaluate(&expression).await?;
        let texts: Vec<&str> = texts
            .as_array()
            .map(|t| t.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        Ok(if texts.is_empty() {
            Value::Null
        } else {
            json!(texts.join(" | "))
        })
    }

    async fn move_mouse(&self, x: f64, y: f64) -> Result<()> {
        self.call(
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseMoved", "x": x, "y": y, "button": "none" }),
        )
        .await?;
        self.set_mouse(x, y);
        Ok(())
    }

    fn set_mouse(&self, x: f64, y: f64) {
        *self.mouse.lock().unwrap_or_else(|e| e.into_inner()) = Some((x, y));
    }

    /// Waits for the element to exist and have a size, up to ELEMENT_TIMEOUT.
    async fn locate(&self, selector: &str) -> Result<Value> {
        // A point is already where to act; the page may draw nothing
        // findable there (a canvas), so it needs no element.
        if let Some((x, y)) = parse_point(selector) {
            return Ok(json!({ "x": x, "y": y }));
        }
        self.poll_element(LOCATE_JS, selector).await
    }

    /// Runs `js`, called as (find, selector), until it returns something,
    /// up to ELEMENT_TIMEOUT. It answers null while the element is missing
    /// and "stale" for a ref that is gone.
    async fn poll_element(&self, js: &str, selector: &str) -> Result<Value> {
        let expression = format!("({js})({}, {})", *FIND_JS, json!(selector));
        let deadline = Instant::now() + ELEMENT_TIMEOUT;
        loop {
            let point = self.evaluate(&expression).await?;
            if point == "stale" {
                return Err(Error::StaleRef(selector.to_owned()));
            }
            if !point.is_null() {
                return Ok(point);
            }
            if Instant::now() >= deadline {
                return Err(Error::NotFound(selector.to_owned()));
            }
            tokio::time::sleep(ELEMENT_POLL).await;
        }
    }

    /// Text outline of the page: title, URL, scroll position, then one line
    /// per useful element. Interactive elements carry refs for click and type.
    async fn snapshot(&self, interactive_only: bool, max_lines: usize) -> Result<String> {
        let next = self.next_ref.load(Ordering::Relaxed);
        let expression = format!("({SNAPSHOT_JS})({ELEMENTS_JS}, {next}, {interactive_only})");
        let snap = self.evaluate(&expression).await?;
        if let Some(next) = snap["next"].as_u64() {
            self.next_ref.store(next, Ordering::Relaxed);
        }
        let info = self
            .evaluate(
                "({ title: document.title, url: location.href, \
                   y: Math.round(scrollY), height: document.documentElement.scrollHeight })",
            )
            .await?;

        let lines: Vec<&str> = snap["lines"]
            .as_array()
            .map(|lines| lines.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut out = format!(
            "page \"{}\" {}\nscroll {} of {}\n",
            info["title"].as_str().unwrap_or_default(),
            info["url"].as_str().unwrap_or_default(),
            info["y"],
            info["height"],
        );
        for line in lines.iter().take(max_lines) {
            out.push_str(line);
            out.push('\n');
        }
        if lines.len() > max_lines {
            out.push_str(&format!(
                "... {} more lines, raise max_lines to see them\n",
                lines.len() - max_lines
            ));
        }
        Ok(out)
    }

    async fn select(&self, target: &str, value: &str) -> Result<Value> {
        self.locate(target).await?;
        let expression = format!(
            "({SELECT_JS})({}, {}, {})",
            *FIND_JS,
            json!(target),
            json!(value)
        );
        let result = self.evaluate(&expression).await?;
        match result.get("picked") {
            Some(picked) => Ok(picked.clone()),
            None => Err(Error::NoOption {
                target: target.to_owned(),
                value: value.to_owned(),
                options: result["options"]
                    .as_array()
                    .map(|o| {
                        o.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default(),
            }),
        }
    }

    /// Hands the files to the input through CDP, which fires its input and
    /// change events like a person picking them would. With no input it
    /// opens the picker of a button, or drops the files on anything else,
    /// each trying the other when the page ignores it.
    async fn upload(&self, target: &str, files: &[PathBuf], via: UploadVia) -> Result<Value> {
        let wanted = files.to_vec();
        let files = tokio::task::spawn_blocking(move || upload::resolve(&wanted))
            .await
            .map_err(|e| Error::Upload(e.to_string()))??;
        if via != UploadVia::Auto {
            return self.deliver(target, &files, via).await;
        }
        let expression = format!("({FILE_INPUT_JS})({}, {})", *FIND_JS, json!(target));
        let deadline = Instant::now() + ELEMENT_TIMEOUT;
        let object_id = loop {
            let context = self.world().await?;
            let reply = self
                .call(
                    "Runtime.evaluate",
                    json!({ "expression": expression, "contextId": context }),
                )
                .await?;
            if let Some(id) = reply["result"]["objectId"].as_str() {
                break id.to_owned();
            }
            if let Some(kind @ ("button" | "zone")) = reply["result"]["value"].as_str() {
                return self
                    .upload_without_input(target, &files, kind == "zone")
                    .await;
            }
            if Instant::now() >= deadline {
                return Err(Error::NotFound(format!("a file input at {target}")));
            }
            tokio::time::sleep(ELEMENT_POLL).await;
        };
        let set = self
            .call(
                "DOM.setFileInputFiles",
                json!({ "files": files, "objectId": object_id }),
            )
            .await;
        // Released on failure too, so the page does not keep the handle.
        let _ = self
            .call("Runtime.releaseObject", json!({ "objectId": object_id }))
            .await;
        set?;
        Ok(json!({ "files": files, "via": "input" }))
    }

    /// For a target with no file input: a button's picker first, then a
    /// drop; a drop zone the other way round, so the likely way costs nothing.
    async fn upload_without_input(
        &self,
        target: &str,
        files: &[PathBuf],
        zone: bool,
    ) -> Result<Value> {
        if zone {
            let dropped = self.deliver(target, files, UploadVia::Drop).await?;
            if dropped["handled"] == true {
                return Ok(dropped);
            }
        }
        match self.upload_through_chooser(target, files).await {
            Ok(picked) => Ok(picked),
            Err(_) if zone => Err(Error::Upload(format!(
                "nothing at {target} took the files: no file input, no file picker, and no \
                 drop handler. Try via paste, or target the drop zone itself"
            ))),
            Err(Error::NotFound(picker)) => {
                let dropped = self.deliver(target, files, UploadVia::Drop).await?;
                if dropped["handled"] == true {
                    Ok(dropped)
                } else {
                    Err(Error::NotFound(picker))
                }
            }
            Err(err) => Err(err),
        }
    }

    /// Drops or pastes the files on the target. The page gets real File
    /// objects, so this needs no file input and, in the user's own browser,
    /// no file URL access. `handled` says whether a page handler took them.
    async fn deliver(&self, target: &str, files: &[PathBuf], via: UploadVia) -> Result<Value> {
        self.locate(target).await?;
        let owned = files.to_vec();
        let data = tokio::task::spawn_blocking(move || upload::inline(&owned))
            .await
            .map_err(|e| Error::Upload(e.to_string()))??;
        let kind = if via == UploadVia::Paste {
            "paste"
        } else {
            "drop"
        };
        let expression = format!(
            "({})({}, {}, {data}, {})",
            upload::DELIVER_JS,
            *FIND_JS,
            json!(target),
            json!(kind)
        );
        let reply = self.evaluate(&expression).await?;
        if reply.is_null() {
            return Err(Error::NotFound(target.to_owned()));
        }
        Ok(json!({ "files": files, "via": kind, "handled": reply["handled"] }))
    }

    /// For buttons whose input exists only while the picker is open: clicks
    /// with the picker intercepted, so Chromium hands over the input instead
    /// of showing a dialog, then sets the files on it.
    async fn upload_through_chooser(&self, target: &str, files: &[PathBuf]) -> Result<Value> {
        // Subscribe first so a fast picker cannot open before we listen.
        let mut events = self.cdp.events();
        self.call(
            "Page.setInterceptFileChooserDialog",
            json!({ "enabled": true }),
        )
        .await?;
        let opened = async {
            self.click(target).await?;
            tokio::time::timeout(ELEMENT_TIMEOUT, async {
                loop {
                    match events.recv().await {
                        Ok(e) if e.method == "Page.fileChooserOpened" && self.owns(&e) => {
                            return Ok(e.params);
                        }
                        Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                        Err(_) => return Err(Error::Cdp(okyra_cdp::Error::Closed)),
                    }
                }
            })
            .await
            .map_err(|_| Error::NotFound(format!("a file picker opened by {target}")))?
        }
        .await;
        let _ = self
            .call(
                "Page.setInterceptFileChooserDialog",
                json!({ "enabled": false }),
            )
            .await;
        let opened = opened?;
        self.call(
            "DOM.setFileInputFiles",
            json!({ "files": files, "backendNodeId": opened["backendNodeId"] }),
        )
        .await?;
        Ok(json!({ "files": files, "via": "picker" }))
    }

    /// Clicks `target` and keeps the file it downloads. In okyra's own
    /// browser the file lands in a private folder first, then moves to `to`
    /// under the name the site gave it. In someone's own browser their
    /// download settings stay as they are; okyra only listens. Only
    /// downloads started by this tab's frames count, so another agent's tab
    /// downloading at the same time is ignored.
    async fn download(&self, target: &str, to: Option<&Path>, timeout: Duration) -> Result<Value> {
        let dest = match to {
            Some(dir) => dir.to_path_buf(),
            None => download::default_folder()?,
        };
        let staging = (!self.attached)
            .then(download::staging_folder)
            .transpose()?;
        // Subscribed first, so a fast download cannot start unseen.
        let mut events = self.cdp.events();
        let behavior = match &staging {
            Some(dir) => {
                json!({ "behavior": "allowAndName", "downloadPath": dir, "eventsEnabled": true })
            }
            None => json!({ "behavior": "default", "eventsEnabled": true }),
        };
        self.cdp
            .call("Browser.setDownloadBehavior", behavior)
            .await
            .map_err(|e| {
                Error::Download(format!(
                    "this browser connection cannot watch downloads: {e}"
                ))
            })?;
        let tree = self.call("Page.getFrameTree", json!({})).await?;
        let frames = download::frame_ids(&tree["frameTree"]);
        self.click(target).await?;

        let start = DOWNLOAD_START.min(timeout);
        let begun = tokio::time::timeout(start, async {
            loop {
                let event = next_event(&mut events).await?;
                if event.method == "Browser.downloadWillBegin"
                    && download::ours(&event.params, &frames)
                {
                    return Ok::<_, Error>(event.params);
                }
            }
        })
        .await
        .map_err(|_| Error::Download(format!("clicking {target} started no download")))??;
        let done = tokio::time::timeout(timeout.saturating_sub(start), async {
            loop {
                let event = next_event(&mut events).await?;
                if event.method != "Browser.downloadProgress"
                    || event.params["guid"] != begun["guid"]
                {
                    continue;
                }
                match event.params["state"].as_str() {
                    Some("completed") => return Ok(event.params),
                    Some("canceled") => {
                        return Err(Error::Download("the download was canceled".into()));
                    }
                    _ => {}
                }
            }
        })
        .await
        .map_err(|_| Error::Timeout(timeout, "the download to finish"))??;
        let suggested =
            download::safe_name(begun["suggestedFilename"].as_str().unwrap_or_default());
        let (saved, name) = match &staging {
            Some(dir) => (dir.join(str_field(&begun, "guid")?), suggested),
            // The browser already named it; keep that name.
            None => {
                let saved = download::finished_path(&done, &suggested)?;
                let name = saved
                    .file_name()
                    .map_or(suggested, |n| n.to_string_lossy().into_owned());
                (saved, name)
            }
        };
        let path = download::keep(&saved, &dest, &name)?;
        let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Ok(
            json!({ "path": path, "name": path.file_name().map(|n| n.to_string_lossy()), "bytes": bytes, "url": begun["url"] }),
        )
    }

    async fn text(&self, target: &str) -> Result<Value> {
        self.locate(target).await?;
        let expression = format!("({})({}).innerText.trim()", *FIND_JS, json!(target));
        self.evaluate(&expression).await
    }

    /// The main content as clean text; see `Action::Read`.
    async fn read(&self, limit: usize) -> Result<Value> {
        let page = self
            .evaluate("({ html: document.documentElement.outerHTML, url: location.href })")
            .await?;
        let html = page["html"].as_str().unwrap_or_default().to_owned();
        let url = page["url"].as_str().unwrap_or_default().to_owned();
        // Parsing a big page takes milliseconds of CPU; keep it off the
        // threads that answer the browser.
        let article = tokio::task::spawn_blocking(move || read::main_text(&html, &url))
            .await
            .ok()
            .flatten();
        let (title, text) = match article {
            Some(found) => found,
            None => {
                let page = self
                    .evaluate("({ title: document.title, text: document.body?.innerText ?? '' })")
                    .await?;
                (
                    page["title"].as_str().unwrap_or_default().trim().to_owned(),
                    read::tidy(page["text"].as_str().unwrap_or_default()),
                )
            }
        };
        Ok(json!(read::render(&title, &text, limit)))
    }

    /// The browser's Back, to the entry before the current one.
    async fn back(&self) -> Result<Value> {
        let history = self.call("Page.getNavigationHistory", json!({})).await?;
        let index = history["currentIndex"].as_u64().unwrap_or(0) as usize;
        let earlier = index
            .checked_sub(1)
            .and_then(|i| history["entries"].get(i))
            .and_then(|entry| entry["url"].as_str())
            .ok_or_else(|| Error::Navigation("no earlier page to go back to".to_owned()))?
            .to_owned();
        self.back_to(&earlier).await?;
        self.location().await
    }

    /// Waits like `text` for the target to appear, then reads every match.
    async fn extract(&self, target: &str, limit: usize) -> Result<Value> {
        self.locate(target).await?;
        let expression = format!("({EXTRACT_JS})({ELEMENTS_JS}, {}, {limit})", json!(target));
        match self.evaluate(&expression).await? {
            Value::Null => Err(Error::NotFound(target.to_owned())),
            items => Ok(items),
        }
    }

    /// Which condition of `until` holds now, if any.
    pub(crate) async fn until_holds(&self, until: &Until) -> Result<Option<String>> {
        let expression = format!("({UNTIL_JS})({ELEMENTS_JS}, {})", json!(until));
        Ok(self
            .evaluate(&expression)
            .await?
            .as_str()
            .map(str::to_owned))
    }

    /// The items an `each` step visits, waiting like other targets for the
    /// first match. Each is marked so `[data-okyra-each="N"]` clicks it.
    pub(crate) async fn each_items(&self, target: &str) -> Result<Vec<EachItem>> {
        let expression = format!("({EACH_ITEMS_JS})({ELEMENTS_JS}, {})", json!(target));
        let deadline = Instant::now() + ELEMENT_TIMEOUT;
        loop {
            let items = self.evaluate(&expression).await?;
            if !items.is_null() {
                return serde_json::from_value(items)
                    .map_err(|e| Error::Script(format!("each items: {e}")));
            }
            if Instant::now() >= deadline {
                return Err(Error::NotFound(target.to_owned()));
            }
            tokio::time::sleep(ELEMENT_POLL).await;
        }
    }

    /// Marks item `n` of the last `each_items` as `@item`, the item an
    /// `each` in click mode is on.
    pub(crate) async fn mark_item(&self, n: usize) -> Result<()> {
        self.evaluate(&format!("({MARK_ITEM_JS})({n})")).await?;
        Ok(())
    }

    /// The page's address and title, as `{ url, title }`.
    pub(crate) async fn location(&self) -> Result<Value> {
        self.evaluate("({ url: location.href, title: document.title })")
            .await
    }

    pub(crate) async fn url(&self) -> Result<String> {
        Ok(self
            .evaluate("location.href")
            .await?
            .as_str()
            .unwrap_or_default()
            .to_owned())
    }

    /// The browser's Back, then waits for `url` to be showing and settled.
    pub(crate) async fn back_to(&self, url: &str) -> Result<()> {
        self.evaluate("history.back()").await?;
        let deadline = Instant::now() + NAVIGATION_TIMEOUT;
        // Evaluating can fail while the old document goes away; that is not
        // an answer yet.
        while self.url().await.ok().as_deref() != Some(url) {
            if Instant::now() >= deadline {
                return Err(Error::Timeout(NAVIGATION_TIMEOUT, "going back"));
            }
            tokio::time::sleep(ELEMENT_POLL).await;
        }
        self.settle_quietly(LOAD_QUIET).await?;
        Ok(())
    }

    pub(crate) async fn fingerprint(&self) -> Result<Value> {
        self.evaluate(FINGERPRINT_JS).await
    }

    async fn press(&self, key: &str) -> Result<()> {
        let (key, code, key_code, text) = key_info(key)?;
        let mut down = json!({
            "type": "keyDown",
            "key": key,
            "code": code,
            "windowsVirtualKeyCode": key_code,
        });
        if let Some(text) = &text {
            down["text"] = json!(text);
        }
        self.call("Input.dispatchKeyEvent", down).await?;
        self.call(
            "Input.dispatchKeyEvent",
            json!({ "type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": key_code }),
        )
        .await?;
        Ok(())
    }

    async fn scroll(&self, target: Option<&str>, dx: f64, dy: f64) -> Result<Value> {
        if let Some(selector) = target {
            self.locate(selector).await?;
        } else {
            self.evaluate(&format!("window.scrollBy({dx}, {dy})"))
                .await?;
        }
        self.evaluate("({ x: scrollX, y: scrollY })").await
    }

    /// Runs the person's script in the page's own world, where its globals are.
    pub async fn evaluate_in_page(&self, expression: &str) -> Result<Value> {
        self.dialogs.check_none_open()?;
        self.evaluate_with(json!({ "expression": expression }))
            .await
    }

    /// Runs okyra's own script in its isolated world. A document that
    /// changed between finding the world and running gets one more try.
    async fn evaluate(&self, expression: &str) -> Result<Value> {
        // Script waits behind an open dialog, so fail instead of hanging.
        self.dialogs.check_none_open()?;
        let mut tried = false;
        loop {
            let context = self.world().await?;
            let params = json!({ "expression": expression, "contextId": context });
            match self.evaluate_with(params).await {
                Err(Error::Cdp(okyra_cdp::Error::Protocol { message, .. }))
                    if !tried && message.contains("context") =>
                {
                    tried = true;
                    *self.world.lock().unwrap() = None;
                }
                result => return result,
            }
        }
    }

    /// okyra's isolated world in the main frame's current document, made on
    /// first use in each document and kept for it, so snapshot refs live
    /// on between calls. It shares the page's DOM, not its JavaScript:
    /// okyra's globals stay out of the page, and built ins the page replaced
    /// are not the ones okyra calls.
    async fn world(&self) -> Result<Value> {
        let documents = self.settle.documents();
        if let Some((made_in, id)) = &*self.world.lock().unwrap()
            && *made_in == documents
        {
            return Ok(id.clone());
        }
        let world = self
            .call(
                "Page.createIsolatedWorld",
                json!({ "frameId": self.target_id, "worldName": WORLD }),
            )
            .await?;
        let id = match &world["executionContextId"] {
            Value::Number(id) => json!(id),
            _ => {
                return Err(Error::Script(
                    "the browser made no isolated world".to_owned(),
                ));
            }
        };
        *self.world.lock().unwrap() = Some((documents, id.clone()));
        Ok(id)
    }

    async fn evaluate_with(&self, mut params: Value) -> Result<Value> {
        params["returnByValue"] = json!(true);
        params["awaitPromise"] = json!(true);
        let reply = self.call("Runtime.evaluate", params).await?;
        if let Some(details) = reply.get("exceptionDetails") {
            let message = details["exception"]["description"]
                .as_str()
                .or(details["text"].as_str())
                .unwrap_or("unknown error");
            return Err(Error::Script(message.to_owned()));
        }
        Ok(reply["result"]["value"].clone())
    }

    async fn screenshot(
        &self,
        path: Option<PathBuf>,
        annotate: bool,
        full: bool,
        target: Option<&str>,
    ) -> Result<Value> {
        if annotate && (full || target.is_some()) {
            return Err(Error::Screenshot(
                "annotate draws on the viewport only; leave out full and target".to_owned(),
            ));
        }
        if full && target.is_some() {
            return Err(Error::Screenshot(
                "give full or a target, not both".to_owned(),
            ));
        }
        let legend = if annotate {
            // A fresh snapshot gives every element on screen a ref to draw.
            self.snapshot(true, usize::MAX).await?;
            Some(
                self.evaluate(&format!("({ANNOTATE_JS})({ELEMENTS_JS})"))
                    .await?,
            )
        } else {
            None
        };
        let shot = match target {
            Some(target) => self.capture_element(target).await,
            None if full => self.capture_full().await,
            None => self.capture_viewport().await,
        };
        if annotate {
            // A failed capture's error matters more than a failed clean up.
            let cleared = self.evaluate(ANNOTATE_CLEAR_JS).await;
            if shot.is_ok() {
                cleared?;
            }
        }
        let shot = shot?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(shot["data"].as_str().unwrap_or_default())
            .map_err(|e| Error::Script(format!("screenshot data: {e}")))?;
        let path = path.unwrap_or_else(|| {
            let millis = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            std::env::temp_dir().join(format!("okyra-{}-{millis}.png", self.label))
        });
        std::fs::write(&path, bytes)?;
        let mut result = json!({ "path": path });
        if let Some(legend) = legend {
            result["refs"] = legend;
        }
        for field in ["origin", "cut"] {
            if let Some(value) = shot.get(field) {
                result[field] = value.clone();
            }
        }
        Ok(result)
    }

    /// The viewport at one image pixel per CSS pixel, also on a 2x screen,
    /// so points read off the image are click targets as they are. It is
    /// also a quarter of the pixels to send to a model.
    async fn capture_viewport(&self) -> Result<Value> {
        let metrics = self.call("Page.getLayoutMetrics", json!({})).await?;
        let view = &metrics["cssVisualViewport"];
        let (x, y) = (num(&view["pageX"]), num(&view["pageY"]));
        let (width, height) = (num(&view["clientWidth"]), num(&view["clientHeight"]));
        self.capture(x, y, width, height, false).await
    }

    /// The whole page from its top left corner, at one image pixel per CSS
    /// pixel. A point on it is a page point; `origin` is where the page's
    /// corner was in the viewport, minus the scroll.
    async fn capture_full(&self) -> Result<Value> {
        let metrics = self.call("Page.getLayoutMetrics", json!({})).await?;
        let (content, view) = (&metrics["cssContentSize"], &metrics["cssVisualViewport"]);
        let (width, height) = (num(&content["width"]), num(&content["height"]));
        let (width_cut, height_cut) = (width.min(FULL_SHOT_MAX), height.min(FULL_SHOT_MAX));
        let mut shot = self.capture(0.0, 0.0, width_cut, height_cut, true).await?;
        shot["origin"] = json!({ "x": 0.0 - num(&view["pageX"]), "y": 0.0 - num(&view["pageY"]) });
        if (width_cut, height_cut) != (width, height) {
            shot["cut"] = json!(format!(
                "the page is {width}x{height}; the image stops at {width_cut}x{height_cut}"
            ));
        }
        Ok(shot)
    }

    /// One element, clipped to its box. `origin` is the box's top left
    /// corner in the viewport.
    async fn capture_element(&self, target: &str) -> Result<Value> {
        let rect = if parse_point(target).is_some() {
            // The element under the point, as a click there would hit it.
            let found = format!("({BOX_JS})({}, {})", *FIND_JS, json!(target));
            let rect = self.evaluate(&found).await?;
            if !rect.is_object() {
                return Err(Error::NotFound(target.to_owned()));
            }
            rect
        } else {
            self.poll_element(BOX_JS, target).await?
        };
        let view = self
            .evaluate(
                "({ x: scrollX, y: scrollY, width: document.documentElement.clientWidth, \
                   height: document.documentElement.clientHeight })",
            )
            .await?;
        let (x, y) = (num(&rect["x"]), num(&rect["y"]));
        let (width, height) = (num(&rect["width"]), num(&rect["height"]));
        // Drawing beyond the viewport resizes the page, so only a box that
        // does not fit asks for it.
        let beyond = x < 0.0
            || y < 0.0
            || x + width > num(&view["width"])
            || y + height > num(&view["height"]);
        let mut shot = self
            .capture(
                x + num(&view["x"]),
                y + num(&view["y"]),
                width,
                height,
                beyond,
            )
            .await?;
        shot["origin"] = json!({ "x": x, "y": y });
        Ok(shot)
    }

    /// A PNG of the page area at x, y (page points), one image pixel per
    /// CSS pixel. `beyond` draws parts outside the viewport too.
    async fn capture(
        &self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        beyond: bool,
    ) -> Result<Value> {
        let ratio = self
            .evaluate("devicePixelRatio")
            .await?
            .as_f64()
            .unwrap_or(1.0);
        let clip =
            json!({ "x": x, "y": y, "width": width, "height": height, "scale": 1.0 / ratio });
        let shot = self
            .call(
                "Page.captureScreenshot",
                json!({ "format": "png", "clip": clip, "captureBeyondViewport": beyond }),
            )
            .await;
        if beyond {
            // A failed capture's error matters more than a failed restore.
            let restored = self.restore_metrics().await;
            if shot.is_ok() {
                restored?;
            }
        }
        shot
    }

    /// Puts back the screen size after a capture beyond the viewport.
    /// Chromium resizes the page to draw it and, with no size emulated,
    /// leaves it without scrollbars, 15 px wider than before. Emulating
    /// another size and clearing it brings them back; the same size as now
    /// changes nothing, so it is one pixel taller. The clear returns before
    /// the page has its own size back, so it waits for that, up to a second.
    async fn restore_metrics(&self) -> Result<()> {
        let ours = self.metrics.lock().unwrap().clone();
        if let Some(metrics) = ours {
            self.call("Emulation.setDeviceMetricsOverride", metrics)
                .await?;
            return Ok(());
        }
        let size = self
            .evaluate("({ width: innerWidth, height: innerHeight + 1 })")
            .await?;
        let metrics = json!({ "width": size["width"], "height": size["height"], "deviceScaleFactor": 0, "mobile": false });
        self.call("Emulation.setDeviceMetricsOverride", metrics)
            .await?;
        self.call("Emulation.clearDeviceMetricsOverride", json!({}))
            .await?;
        self.evaluate(&format!(
            "new Promise(done => {{ const end = Date.now() + 1000; \
               (function check() {{ innerHeight !== {} || Date.now() > end \
                 ? done() : setTimeout(check, 10); }})(); }})",
            size["height"]
        ))
        .await?;
        Ok(())
    }

    /// Emulates a screen size, a phone (touch, user agent, layout) and dark
    /// mode, replacing what the last call set. The browser keeps it for this
    /// tab across navigations and drops it when okyra lets go of the tab.
    async fn viewport(
        &self,
        width: Option<u32>,
        height: Option<u32>,
        mobile: bool,
        dark: bool,
    ) -> Result<Value> {
        let size = match (width, height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => Some((w, h)),
            (None, None) if mobile => Some(PHONE_SIZE),
            (None, None) => None,
            _ => {
                return Err(Error::Viewport(
                    "give both width and height, above 0, such as 390 and 844".to_owned(),
                ));
            }
        };
        let metrics = size.map(|(width, height)| {
            json!({ "width": width, "height": height, "deviceScaleFactor": 0, "mobile": mobile })
        });
        match &metrics {
            Some(metrics) => {
                self.call("Emulation.setDeviceMetricsOverride", metrics.clone())
                    .await?
            }
            None => {
                self.call("Emulation.clearDeviceMetricsOverride", json!({}))
                    .await?
            }
        };
        *self.metrics.lock().unwrap() = metrics;
        let mut touch = json!({ "enabled": mobile });
        if mobile {
            touch["maxTouchPoints"] = json!(5);
        }
        self.call("Emulation.setTouchEmulationEnabled", touch)
            .await?;
        let scheme = if dark { "dark" } else { "" };
        self.call(
            "Emulation.setEmulatedMedia",
            json!({ "features": [{ "name": "prefers-color-scheme", "value": scheme }] }),
        )
        .await?;
        // An empty agent drops the override.
        let agent = if mobile {
            self.phone_agent().await?
        } else {
            self.agent.clone().unwrap_or_default()
        };
        self.call(
            "Emulation.setUserAgentOverride",
            json!({ "userAgent": agent }),
        )
        .await?;
        let mut info = self
            .evaluate(
                "({ width: innerWidth, height: innerHeight, \
                   dark: matchMedia('(prefers-color-scheme: dark)').matches, \
                   touch: navigator.maxTouchPoints > 0 })",
            )
            .await?;
        if size.is_some() || dark {
            info["until"] = json!("viewport with no size or flags, or okyra letting go of the tab");
        }
        Ok(info)
    }

    /// Chrome on Android of the browser's own version.
    async fn phone_agent(&self) -> Result<String> {
        let version = self.cdp.call("Browser.getVersion", json!({})).await?;
        let product = version["product"].as_str().unwrap_or_default();
        let number = product.split_once('/').map_or("", |(_, n)| n);
        Ok(format!(
            "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/{number} Mobile Safari/537.36"
        ))
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value> {
        let sent = self.cdp.call_session(&self.session_id, method, params);
        match self.unless_gone(async { Ok(sent.await) }).await? {
            Err(okyra_cdp::Error::Protocol {
                code: SESSION_NOT_FOUND,
                ..
            }) => {
                self.gone.send_replace(true);
                Err(Error::TabGone(self.label.clone()))
            }
            reply => Ok(reply?),
        }
    }

    fn owns(&self, event: &okyra_cdp::Event) -> bool {
        event.session_id.as_deref() == Some(self.session_id.as_str())
    }
}

/// A target written as a viewport point, `420,260` or `420.5, 260`. The
/// same grammar as `POINT` in elements.js: digits, then an optional fraction.
fn parse_point(target: &str) -> Option<(f64, f64)> {
    let (x, y) = target.split_once(',')?;
    let number = |s: &str| {
        let s = s.trim();
        let digits = |d: &str| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit());
        let valid = match s.split_once('.') {
            Some((whole, fraction)) => digits(whole) && digits(fraction),
            None => digits(s),
        };
        valid.then(|| s.parse::<f64>().ok()).flatten()
    };
    Some((number(x)?, number(y)?))
}

/// A number from a CDP or page reply; 0 when missing.
fn num(value: &Value) -> f64 {
    value.as_f64().unwrap_or_default()
}

/// The x, y of a point `LOCATE_JS` returned.
fn point(value: &Value) -> (f64, f64) {
    (
        value["x"].as_f64().unwrap_or_default(),
        value["y"].as_f64().unwrap_or_default(),
    )
}

/// The next CDP event, skipping over a lag; fails once the connection closed.
async fn next_event(
    events: &mut broadcast::Receiver<okyra_cdp::Event>,
) -> Result<okyra_cdp::Event> {
    loop {
        match events.recv().await {
            Ok(event) => return Ok(event),
            Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => {
                return Err(Error::Cdp(okyra_cdp::Error::Closed));
            }
        }
    }
}

fn str_field(value: &Value, field: &str) -> Result<String> {
    value[field]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::Script(format!("CDP reply missing {field}: {value}")))
}

/// Maps a key name to (key, code, Windows key code, text it types).
fn key_info(name: &str) -> Result<(String, String, u32, Option<String>)> {
    let named = |key: &str, code: u32, text: Option<&str>| {
        Ok((
            key.to_owned(),
            key.to_owned(),
            code,
            text.map(str::to_owned),
        ))
    };
    match name {
        "Enter" => named("Enter", 13, Some("\r")),
        "Tab" => named("Tab", 9, None),
        "Escape" => named("Escape", 27, None),
        "Backspace" => named("Backspace", 8, None),
        "Delete" => named("Delete", 46, None),
        "ArrowUp" => named("ArrowUp", 38, None),
        "ArrowDown" => named("ArrowDown", 40, None),
        "ArrowLeft" => named("ArrowLeft", 37, None),
        "ArrowRight" => named("ArrowRight", 39, None),
        "Home" => named("Home", 36, None),
        "End" => named("End", 35, None),
        "PageUp" => named("PageUp", 33, None),
        "PageDown" => named("PageDown", 34, None),
        "Space" => Ok((" ".into(), "Space".into(), 32, Some(" ".into()))),
        _ => {
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => {
                    let upper = c.to_ascii_uppercase();
                    let code = if c.is_ascii_alphabetic() {
                        format!("Key{upper}")
                    } else if c.is_ascii_digit() {
                        format!("Digit{c}")
                    } else {
                        String::new()
                    };
                    Ok((c.to_string(), code, upper as u32, Some(c.to_string())))
                }
                _ => Err(Error::UnknownKey(name.to_owned())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{EXTENSION_ID, parse_point, profile_matches};
    use base64::Engine as _;
    use sha2::{Digest, Sha256};

    #[test]
    fn profile_matches_folder_or_given_name() {
        let data = std::env::temp_dir().join(format!("okyra-profiles-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(
            data.join("Local State"),
            r#"{"profile":{"info_cache":{"Profile 2":{"name":"OKTO Thalassinos"},"Profile 3":{"name":"STH Labs"}}}}"#,
        )
        .unwrap();
        let sth = data.join("Profile 3");
        assert!(profile_matches(&sth, "STH Labs"));
        assert!(profile_matches(&sth, " sth labs "));
        assert!(profile_matches(&sth, "Profile 3"));
        assert!(!profile_matches(&sth, "OKTO Thalassinos"));
        assert!(!profile_matches(&data.join("Profile 9"), "STH Labs"));
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn points_parse_and_selectors_do_not() {
        assert_eq!(parse_point("420,260"), Some((420.0, 260.0)));
        assert_eq!(parse_point(" 420.5 , 260 "), Some((420.5, 260.0)));
        assert_eq!(parse_point("h1, h2"), None);
        assert_eq!(parse_point("button \"1,2\""), None);
        assert_eq!(parse_point(",260"), None);
        assert_eq!(parse_point("@e7"), None);
        // Only what elements.js POINT also accepts.
        assert_eq!(parse_point(".5,3"), None);
        assert_eq!(parse_point("5.,3"), None);
        assert_eq!(parse_point("1.2.3,4"), None);
    }

    /// Chromium makes an extension's id from the hash of its manifest key,
    /// digits 0 to f written as letters a to p.
    #[test]
    fn extension_id_matches_the_manifest_key() {
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../../../extension/manifest.json")).unwrap();
        let key = base64::engine::general_purpose::STANDARD
            .decode(manifest["key"].as_str().unwrap())
            .unwrap();
        let id: String = Sha256::digest(key)[..16]
            .iter()
            .flat_map(|byte| [byte >> 4, byte & 15])
            .map(|nibble| char::from(b'a' + nibble))
            .collect();
        assert_eq!(id, EXTENSION_ID);
    }
}
