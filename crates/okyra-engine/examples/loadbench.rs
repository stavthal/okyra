//! Page load benchmark: request count, bytes and time to a usable DOM, per
//! filter profile, through okyra's own `Session` and `goto`.
//!
//! Launches its own headless Chromium with a throwaway profile, never the
//! person's browser. Each run opens a new tab with the cache off and the
//! cookies cleared, so runs do not feed each other.
//!
//! Usage:
//!   cargo run --release -p okyra-engine --example loadbench -- \
//!     [--runs 3] [--profile full|fast|reader] [--ready load|dom] [url...]
//! With no URLs it loads the five default sites. Prints one Markdown table.
//! Lists come from ~/.local/share/okyra/filters, downloaded on first use.

use std::time::{Duration, Instant};

use okyra_engine::{Action, Profile, Ready, Session, SessionOptions};
use serde_json::{Value, json};

const SITES: &[(&str, &str)] = &[
    ("news", "https://www.bbc.com/news"),
    ("hn", "https://news.ycombinator.com/"),
    (
        "wikipedia",
        "https://en.wikipedia.org/wiki/Rust_(programming_language)",
    ),
    (
        "recipe",
        "https://www.bbcgoodfood.com/recipes/easy-chocolate-chip-cookies",
    ),
    (
        "shop",
        "https://www.ikea.com/us/en/p/billy-bookcase-white-00263850/",
    ),
];

/// The run ends this long after the load event once no request is running.
const AFTER_LOAD_QUIET: Duration = Duration::from_secs(2);
/// No DOM mutation for this long after DOMContentLoaded counts as stable.
const DOM_QUIET_MS: f64 = 300.0;
/// Hard cap for one run.
const RUN_CAP: Duration = Duration::from_secs(25);

/// Records the time of every DOM mutation, in ms since navigation start.
const MUTATIONS_JS: &str = r#"(() => {
  const times = (window.__benchMutations = []);
  new MutationObserver(() => { if (times.length < 20000) times.push(performance.now()); })
    .observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
})()"#;

#[derive(Debug, Clone, Default)]
struct Run {
    requests: u64,
    blocked: u64,
    bytes: f64,
    dcl_ms: Option<u128>,
    stable_ms: Option<u128>,
    load_ms: Option<u128>,
    /// When okyra's `goto` returned.
    goto_ms: Option<u128>,
}

struct Args {
    runs: usize,
    profile: Profile,
    ready: Ready,
    urls: Vec<(String, String)>,
}

fn args() -> Result<Args, String> {
    let mut out = Args {
        runs: 3,
        profile: Profile::Full,
        ready: Ready::Load,
        urls: Vec::new(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--runs" => out.runs = value()?.parse().map_err(|e| format!("--runs: {e}"))?,
            "--profile" => out.profile = value()?.parse()?,
            "--ready" => out.ready = value()?.parse()?,
            url => out.urls.push((url.to_owned(), url.to_owned())),
        }
    }
    if out.urls.is_empty() {
        out.urls = SITES
            .iter()
            .map(|(n, u)| ((*n).to_owned(), (*u).to_owned()))
            .collect();
    }
    Ok(out)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = args()?;
    let filter_dir = std::env::var_os("HOME")
        .map(|home| std::path::PathBuf::from(home).join(".local/share/okyra/filters"));
    let session = Session::new(SessionOptions {
        filter_dir,
        ..SessionOptions::default()
    });
    if args.profile.blocks_anything() && session.filter_lists().load_now().is_none() {
        eprintln!("no ad lists: blocking by resource type only");
    }

    println!(
        "profile `{}`, ready `{}`, median of {} runs\n",
        args.profile,
        serde_json::to_value(args.ready)?
            .as_str()
            .unwrap_or_default(),
        args.runs
    );
    println!(
        "| site | requests | blocked | KB | DOMContentLoaded ms | DOM stable ms | load ms | okyra goto ms |"
    );
    println!("| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |");
    let mut n = 0;
    for (name, url) in &args.urls {
        let mut results = Vec::new();
        for _ in 0..args.runs {
            n += 1;
            match one_run(&session, &format!("bench{n}"), url, &args).await {
                Ok(run) => results.push(run),
                Err(err) => eprintln!("{name}: {err}"),
            }
        }
        if results.is_empty() {
            println!("| {name} | failed | | | | | | |");
            continue;
        }
        println!(
            "| {name} | {} | {} | {:.0} | {} | {} | {} | {} |",
            median(results.iter().map(|r| r.requests as f64)),
            median(results.iter().map(|r| r.blocked as f64)),
            median(results.iter().map(|r| r.bytes)) / 1024.0,
            opt_median(results.iter().map(|r| r.dcl_ms)),
            opt_median(results.iter().map(|r| r.stable_ms)),
            opt_median(results.iter().map(|r| r.load_ms)),
            opt_median(results.iter().map(|r| r.goto_ms)),
        );
    }
    Ok(())
}

async fn one_run(
    session: &Session,
    label: &str,
    url: &str,
    args: &Args,
) -> Result<Run, Box<dyn std::error::Error>> {
    let page = session.page(label).await?;
    let cdp = session.browser().await?.connection.clone();
    let sid = page.session_id().to_owned();
    cdp.call_session(
        &sid,
        "Network.setCacheDisabled",
        json!({ "cacheDisabled": true }),
    )
    .await?;
    cdp.call_session(&sid, "Network.clearBrowserCookies", json!({}))
        .await?;
    cdp.call_session(
        &sid,
        "Page.addScriptToEvaluateOnNewDocument",
        json!({ "source": MUTATIONS_JS }),
    )
    .await?;

    let mut events = cdp.events();
    let goto = Action::Goto {
        url: url.to_owned(),
        profile: Some(args.profile),
        ready: Some(args.ready),
        quiet_ms: None,
        timeout_ms: None,
    };
    let started = Instant::now();
    let nav = session.run(label, &goto);
    tokio::pin!(nav);
    let mut navigating = true;

    let mut run = Run::default();
    let mut in_flight: std::collections::HashSet<String> = Default::default();
    let mut quiet_since: Option<Instant> = None;
    loop {
        let now = Instant::now();
        if now.duration_since(started) >= RUN_CAP {
            break;
        }
        if !navigating && run.load_ms.is_some() && in_flight.is_empty() {
            let since = *quiet_since.get_or_insert(now);
            if now.duration_since(since) >= AFTER_LOAD_QUIET {
                break;
            }
        } else {
            quiet_since = None;
        }
        let event = tokio::select! {
            result = &mut nav, if navigating => {
                navigating = false;
                result?;
                run.goto_ms = Some(started.elapsed().as_millis());
                continue;
            }
            event = tokio::time::timeout(Duration::from_millis(100), events.recv()) => event,
        };
        let event = match event {
            Ok(Ok(event)) => event,
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
            Ok(Err(_)) => break,
            Err(_) => continue,
        };
        if event.session_id.as_deref() != Some(sid.as_str()) {
            continue;
        }
        let id = || {
            event.params["requestId"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        match event.method.as_str() {
            "Network.requestWillBeSent" => {
                // A redirect reuses the request id; count it once.
                if in_flight.insert(id()) {
                    run.requests += 1;
                }
                quiet_since = None;
            }
            "Network.loadingFinished" => {
                in_flight.remove(&id());
                run.bytes += event.params["encodedDataLength"].as_f64().unwrap_or(0.0);
            }
            "Network.loadingFailed" => {
                in_flight.remove(&id());
                if is_blocked(&event.params) {
                    run.blocked += 1;
                }
            }
            "Page.domContentEventFired" if run.dcl_ms.is_none() => {
                run.dcl_ms = Some(started.elapsed().as_millis());
            }
            "Page.loadEventFired" if run.load_ms.is_none() => {
                run.load_ms = Some(started.elapsed().as_millis());
            }
            _ => {}
        }
    }

    run.stable_ms = dom_stable(&cdp, &sid, run.dcl_ms).await;
    let _ = session.close(label).await;
    Ok(run)
}

/// The first moment after DOMContentLoaded followed by `DOM_QUIET_MS` with
/// no mutation. Times come from the page clock, which starts at navigation.
async fn dom_stable(
    cdp: &okyra_engine::cdp::Connection,
    session: &str,
    dcl_ms: Option<u128>,
) -> Option<u128> {
    let reply = cdp
        .call_session(
            session,
            "Runtime.evaluate",
            json!({ "expression": "window.__benchMutations || []", "returnByValue": true }),
        )
        .await
        .ok()?;
    let times: Vec<f64> = reply["result"]["value"]
        .as_array()?
        .iter()
        .filter_map(Value::as_f64)
        .collect();
    first_quiet(&times, dcl_ms? as f64, DOM_QUIET_MS).map(|t| t as u128)
}

fn first_quiet(times: &[f64], from: f64, quiet: f64) -> Option<f64> {
    let mut last = from;
    for &t in times.iter().filter(|&&t| t > from) {
        if t - last >= quiet {
            return Some(last);
        }
        last = t;
    }
    Some(last)
}

fn is_blocked(params: &Value) -> bool {
    params["blockedReason"].is_string()
        || params["errorText"].as_str() == Some("net::ERR_BLOCKED_BY_CLIENT")
}

fn median(values: impl Iterator<Item = f64>) -> f64 {
    let mut v: Vec<f64> = values.collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn opt_median(values: impl Iterator<Item = Option<u128>>) -> String {
    let v: Vec<f64> = values.flatten().map(|x| x as f64).collect();
    if v.is_empty() {
        "none".to_owned()
    } else {
        format!("{:.0}", median(v.into_iter()))
    }
}
