//! A kept profile folder carries cookies from one browser to the next, as a
//! daemon restart would. Without one, each browser starts signed out.

use okyra_engine::{Action, Session, SessionOptions, cdp::find_chromium};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// `/login` sets a cookie that lasts a day; `/` shows the cookies it got.
async fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or("/");
                let cookie = request
                    .lines()
                    .find_map(|l| l.strip_prefix("Cookie: "))
                    .unwrap_or("none")
                    .to_owned();
                let (extra, body) = if path == "/login" {
                    (
                        "Set-Cookie: session=signed-in; Max-Age=86400; Path=/\r\n",
                        "<title>login</title>".to_owned(),
                    )
                } else {
                    ("", format!("<title>home</title><p id=c>{cookie}</p>"))
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}/")
}

async fn cookie_seen(s: &Session, url: &str) -> String {
    s.run("p1", &Action::goto(url)).await.unwrap();
    s.run(
        "p1",
        &Action::Text {
            target: "#c".into(),
        },
    )
    .await
    .unwrap()
    .as_str()
    .unwrap_or_default()
    .to_owned()
}

#[tokio::test]
async fn a_kept_profile_keeps_logins_across_browser_restarts() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let url = serve().await;
    let dir = std::env::temp_dir().join(format!("okyra-persist-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let kept = || {
        Session::new(SessionOptions {
            user_data_dir: Some(dir.clone()),
            ..SessionOptions::default()
        })
    };

    let first = kept();
    first
        .run("p1", &Action::goto(format!("{url}login")))
        .await
        .unwrap();
    assert_eq!(cookie_seen(&first, &url).await, "session=signed-in");
    first.shutdown().await; // As a daemon exit does.
    drop(first);

    let second = kept();
    assert_eq!(cookie_seen(&second, &url).await, "session=signed-in");
    second.shutdown().await;
    drop(second);

    // The default throwaway profile starts signed out.
    let fresh = Session::new(SessionOptions::default());
    assert_eq!(cookie_seen(&fresh, &url).await, "none");
    drop(fresh);
    let _ = std::fs::remove_dir_all(&dir);
}
