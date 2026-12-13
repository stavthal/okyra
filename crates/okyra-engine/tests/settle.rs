//! Settle detection against a local server with slow and hanging endpoints.
//! The test itself never sleeps: every check runs right after an action
//! returns, so it passes only if the action waited for the page.

use std::time::{Duration, Instant};

use okyra_engine::{Action, Session, SessionOptions, cdp::find_chromium};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const PAGE: &str = r#"<!doctype html><title>settle</title>
<p id="late"></p><p id="later"></p><p id="clicked"></p><p id="polled"></p><p id="delayed"></p>
<button id="show" onclick="setTimeout(() => setTimeout(() => delayed.textContent = 'shown', 200), 200)">show</button>
<button id="load" onclick="fetch('/slow?ms=300').then(r => r.text()).then(t => clicked.textContent = t)">load</button>
<button id="poll" onclick="fetch('/hang'); fetch('/slow?ms=100').then(r => r.text()).then(t => polled.textContent = t)">poll</button>
<a id="next" href="/page?ms=4000">next</a>
<script>
  // A polling loop that never ends; it must not hold actions back.
  (function poll() { window.polls = (window.polls || 0) + 1; setTimeout(poll, 100); })();
  setTimeout(async () => {
    late.textContent = await (await fetch('/slow?ms=400')).text();
    later.textContent = await (await fetch('/slow?ms=200')).text();
  }, 100);
</script>"#;

/// `/` serves PAGE, `/slow?ms=N` answers after N ms, `/hang` never answers,
/// `/page?ms=N` serves another page after N ms.
async fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let (kind, body) = if path == "/hang" {
                    std::future::pending::<()>().await;
                    unreachable!()
                } else if let Some(ms) = path.strip_prefix("/page?ms=") {
                    let ms: u64 = ms.parse().unwrap();
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                    (
                        "text/html",
                        "<!doctype html><title>next page</title>".to_owned(),
                    )
                } else if let Some(ms) = path.strip_prefix("/slow?ms=") {
                    let ms: u64 = ms.parse().unwrap();
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                    ("text/plain", format!("waited {ms}"))
                } else {
                    ("text/html", PAGE.to_owned())
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}/")
}

async fn text(s: &Session, id: &str) -> Value {
    s.run(
        "p1",
        &Action::Evaluate {
            expression: format!("{id}.textContent"),
        },
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn actions_return_once_the_page_has_settled() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let url = serve().await;
    let s = &Session::new(SessionOptions::default());

    // Content arrives in two chained requests after load; goto waits for both.
    let loaded = s.run("p1", &Action::goto(url)).await.unwrap();
    assert_eq!(loaded["settled"], true, "{loaded}");
    assert_eq!(text(s, "late").await, "waited 400");
    assert_eq!(text(s, "later").await, "waited 200");

    // A click that fetches returns after the response is on the page.
    s.run("p1", &Action::click("#load")).await.unwrap();
    assert_eq!(text(s, "clicked").await, "waited 300");

    // A click whose handler updates the page after two short timers returns
    // once they fired, without waiting out the polling loop.
    let started = Instant::now();
    s.run("p1", &Action::click("#show")).await.unwrap();
    assert_eq!(text(s, "delayed").await, "shown");
    let waited = started.elapsed();
    assert!(waited < Duration::from_secs(2), "click waited {waited:?}");

    // A request that never ends stops blocking once it counts as a long poll.
    let started = Instant::now();
    s.run("p1", &Action::click("#poll")).await.unwrap();
    assert_eq!(text(s, "polled").await, "waited 100");
    let waited = started.elapsed();
    assert!(waited < Duration::from_secs(6), "click waited {waited:?}");

    // An explicit wait on a quiet page returns after the quiet window.
    let quiet = s
        .run(
            "p1",
            &Action::Wait {
                ms: None,
                quiet_ms: Some(100),
                timeout_ms: Some(5000),
            },
        )
        .await
        .unwrap();
    assert!(quiet["waited_ms"].as_u64().unwrap() <= 3500, "{quiet}");

    // Agents often ask for a fixed pause; `ms` sleeps exactly that long.
    let step: Action =
        serde_json::from_value(serde_json::json!({ "action": "wait", "ms": 150 })).unwrap();
    let started = std::time::Instant::now();
    let fixed = s.run("p1", &step).await.unwrap();
    assert_eq!(fixed["waited_ms"], 150);
    assert!(started.elapsed() >= Duration::from_millis(150));

    // A click that navigates to a slow page returns once that page is
    // loaded, even though its request outlives the long poll limit.
    let started = std::time::Instant::now();
    s.run("p1", &Action::click("#next")).await.unwrap();
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_secs(4),
        "click returned after {waited:?}"
    );
    let title = s
        .run(
            "p1",
            &Action::Evaluate {
                expression: "document.title".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(title, "next page");
}
