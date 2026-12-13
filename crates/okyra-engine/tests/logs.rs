//! `console` and `network` against a local server whose save fails.

use okyra_engine::{Action, Plan, Session, SessionOptions, cdp::find_chromium};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const PAGE: &str = r#"<!doctype html><title>logs</title>
<button id="save" onclick="save()">Save</button><p id="toast"></p>
<script>
  console.log("ready", { draft: 7 });
  async function save() {
    const response = await fetch("/api/save", { method: "POST", body: "x" });
    if (!response.ok) {
      console.error("Save failed:", response.status);
      toast.textContent = "Something went wrong";
    }
    setTimeout(() => { throw new Error("late boom"); }, 10);
  }
</script>"#;

/// `/` serves PAGE; `/api/save` fails with a 500 and a JSON body.
async fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let (status, kind, body) = match path.as_str() {
                    "/api/save" => (
                        "500 Internal Server Error",
                        "application/json",
                        r#"{"error":"disk full","code":"E-42"}"#,
                    ),
                    "/" => ("200 OK", "text/html", PAGE),
                    _ => ("404 Not Found", "text/plain", "no"),
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}/")
}

#[tokio::test]
async fn console_and_network_report_a_failed_save() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let url = serve().await;
    let s = &Session::new(SessionOptions::default());
    s.run("p1", &Action::goto(url.clone())).await.unwrap();

    // The first console call still lists what was logged before it, with
    // objects by type only: the browser kept no preview of them. The
    // favicon request the browser made on its own is left out.
    let console = |errors| Action::Console { errors };
    let first = s.run("p1", &console(false)).await.unwrap();
    assert_eq!(first, format!("log ready Object ({url}:4)"));
    assert_eq!(
        s.run("p1", &console(false)).await.unwrap(),
        "no console messages since the last call"
    );

    let plan: Plan = serde_json::from_value(json!({ "steps": [
        { "action": "click", "target": "#save" },
        { "action": "network", "name": "requests" },
        { "action": "network", "name": "again" },
        { "action": "console", "errors": true, "name": "errors" },
    ]}))
    .unwrap();
    let result = serde_json::to_value(s.run_plan(&plan, "p1").await).unwrap();
    let requests = result["results"]["requests"].as_str().unwrap();
    let lines: Vec<&str> = requests.lines().collect();
    assert_eq!(lines.len(), 2, "{requests}");
    assert!(lines[0].starts_with("#1 GET 200 document "), "{requests}");
    assert!(
        lines[1].starts_with("#2 POST 500 fetch ")
            && lines[1].ends_with(&format!(" B {url}api/save")),
        "{requests}"
    );
    assert_eq!(
        result["results"]["again"],
        "no requests since the last call"
    );
    let errors = result["results"]["errors"].as_str().unwrap();
    assert!(
        errors.contains(&format!("error Save failed: 500 ({url}:8)")),
        "{errors}"
    );
    assert!(errors.contains("Failed to load resource"), "{errors}");
    assert!(
        errors.contains(&format!("error Uncaught Error: late boom ({url}:11)")),
        "{errors}"
    );

    let body = Action::Network {
        url: None,
        body: Some(2),
    };
    assert_eq!(
        s.run("p1", &body).await.unwrap(),
        r#"{"error":"disk full","code":"E-42"}"#
    );
    let filtered = Action::Network {
        url: Some("nothing-like-this".into()),
        body: None,
    };
    assert_eq!(
        s.run("p1", &filtered).await.unwrap(),
        "no requests since the last call"
    );
}
