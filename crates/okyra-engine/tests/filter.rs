//! Request filtering and the DOM ready mode, against a local server that
//! records every request it gets. A blocked request never reaches it.
//!
//! The page lives on 127.0.0.1 and its "ad" on localhost, so the ad is
//! third party, as on a real site. The lists are a tiny cache written here,
//! fresh, so nothing is downloaded.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use okyra_engine::{Action, Profile, Ready, Session, SessionOptions, cdp::find_chromium};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

type Hits = Arc<Mutex<Vec<String>>>;

fn page(port: u16) -> String {
    format!(
        r#"<!doctype html><title>filter</title>
<link rel="stylesheet" href="/style.css">
<style>@font-face {{ font-family: f; src: url(/font.woff2); }} body {{ font-family: f; }}</style>
<p>hello</p>
<img src="/photo.png">
<img src="/pixel/tracker.gif">
<script src="http://localhost:{port}/ads/banner.js"></script>"#
    )
}

const SLOW_PAGE: &str = r#"<!doctype html><title>slow</title>
<p id="content">ready to read</p>
<img src="/photo.png?ms=4000">"#;

/// Serves the pages and records each path asked for. `?ms=N` answers late.
async fn serve() -> (String, u16, Hits) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits: Hits = Arc::default();
    let seen = hits.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                seen.lock().unwrap().push(path.clone());
                if let Some((_, ms)) = path.split_once("?ms=") {
                    let ms: u64 = ms.parse().unwrap_or(0);
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                }
                let route = path.split('?').next().unwrap_or("/");
                let (kind, body) = match route {
                    "/" => ("text/html", page(port)),
                    "/slow" => ("text/html", SLOW_PAGE.to_owned()),
                    "/style.css" => ("text/css", "p { color: red }".to_owned()),
                    "/ads/banner.js" => ("text/javascript", "window.ad = 1".to_owned()),
                    _ => ("application/octet-stream", String::new()),
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}/"), port, hits)
}

/// A fresh list cache: the ad host as third party, and a tracker path.
fn lists() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("okyra-filter-it-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("easylist.txt"), "||localhost^$third-party\n").unwrap();
    std::fs::write(dir.join("easyprivacy.txt"), "/pixel/tracker.gif\n").unwrap();
    let _ = std::fs::remove_file(dir.join("engine.dat"));
    dir
}

fn session() -> Session {
    Session::new(SessionOptions {
        filter_dir: Some(lists()),
        ..SessionOptions::default()
    })
}

fn goto(url: &str, profile: Option<Profile>, ready: Option<Ready>) -> Action {
    Action::Goto {
        url: url.to_owned(),
        profile,
        ready,
        quiet_ms: None,
        timeout_ms: None,
    }
}

/// Paths asked for since the last call, settled a moment so late requests
/// (the font) are in.
async fn take(hits: &Hits) -> Vec<String> {
    tokio::time::sleep(Duration::from_millis(300)).await;
    std::mem::take(&mut *hits.lock().unwrap())
}

fn asked(hits: &[String], path: &str) -> bool {
    hits.iter().any(|h| h.starts_with(path))
}

#[tokio::test]
async fn profiles_block_what_they_say_and_full_blocks_nothing() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let (url, _, hits) = serve().await;
    let s = session();

    // full: the default. Every request goes out, nothing is reported.
    let loaded = s.run("p1", &goto(&url, None, None)).await.unwrap();
    assert!(loaded.get("blocked").is_none(), "{loaded}");
    let got = take(&hits).await;
    for path in [
        "/style.css",
        "/font.woff2",
        "/photo.png",
        "/pixel/tracker.gif",
        "/ads/banner.js",
    ] {
        assert!(asked(&got, path), "full should load {path}: {got:?}");
    }

    // fast: no ad, no tracker, no font. Content, images and styles load.
    let loaded = s
        .run("p1", &goto(&url, Some(Profile::Fast), None))
        .await
        .unwrap();
    assert_eq!(loaded["profile"], "fast", "{loaded}");
    let got = take(&hits).await;
    for path in ["/ads/banner.js", "/pixel/tracker.gif", "/font.woff2"] {
        assert!(!asked(&got, path), "fast should block {path}: {got:?}");
    }
    for path in ["/", "/style.css", "/photo.png"] {
        assert!(asked(&got, path), "fast should load {path}: {got:?}");
    }
    assert!(loaded["blocked"].as_u64().unwrap() >= 2, "{loaded}");
    let ad = s
        .run(
            "p1",
            &Action::Evaluate {
                expression: "window.ad ?? null".into(),
            },
        )
        .await
        .unwrap();
    assert!(ad.is_null(), "the ad script must not have run: {ad}");

    // reader: also no images and no stylesheet.
    s.run("p1", &goto(&url, Some(Profile::Reader), None))
        .await
        .unwrap();
    let got = take(&hits).await;
    for path in ["/style.css", "/photo.png", "/ads/banner.js"] {
        assert!(!asked(&got, path), "reader should block {path}: {got:?}");
    }
    assert!(asked(&got, "/"), "{got:?}");

    // The profile sticks to the page: a goto without one keeps reader.
    s.run("p1", &goto(&url, None, None)).await.unwrap();
    assert!(!asked(&take(&hits).await, "/photo.png"));

    // Back to full: interception is off and everything loads again.
    s.run("p1", &goto(&url, Some(Profile::Full), None))
        .await
        .unwrap();
    let got = take(&hits).await;
    for path in ["/style.css", "/photo.png", "/ads/banner.js"] {
        assert!(asked(&got, path), "full again should load {path}: {got:?}");
    }
}

#[tokio::test]
async fn a_daemon_default_profile_applies_to_new_pages() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let (url, _, hits) = serve().await;
    let s = Session::new(SessionOptions {
        filter_dir: Some(lists()),
        filter: Profile::Fast,
        ..SessionOptions::default()
    });
    s.run("p1", &goto(&url, None, None)).await.unwrap();
    let got = take(&hits).await;
    assert!(!asked(&got, "/ads/banner.js"), "{got:?}");
    assert!(asked(&got, "/photo.png"), "{got:?}");
}

#[tokio::test]
async fn dom_ready_returns_before_a_slow_image_finishes() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let (url, _, _) = serve().await;
    let slow = format!("{url}slow");
    let s = session();
    // Starts the browser and the page, which the timings must not include.
    s.run("p1", &goto(&url, None, None)).await.unwrap();

    let started = Instant::now();
    let loaded = s
        .run("p1", &goto(&slow, None, Some(Ready::Dom)))
        .await
        .unwrap();
    let dom = started.elapsed();
    assert_eq!(loaded["settled"], true, "{loaded}");
    let text = s
        .run(
            "p1",
            &Action::Text {
                target: "#content".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(text, "ready to read");

    let started = Instant::now();
    s.run("p1", &goto(&slow, None, Some(Ready::Load)))
        .await
        .unwrap();
    let load = started.elapsed();

    eprintln!("dom ready {dom:?}, load {load:?}");
    assert!(dom < Duration::from_millis(2500), "dom ready took {dom:?}");
    assert!(
        load >= Duration::from_secs(4),
        "load returned before the image: {load:?}"
    );
}
