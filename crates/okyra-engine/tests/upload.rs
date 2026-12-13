use okyra_engine::{Action, Session, SessionOptions, UploadVia, cdp::find_chromium};
use serde_json::Value;

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

async fn run(session: &Session, action: Action) -> okyra_engine::Result<Value> {
    session.run("p1", &action).await
}

#[tokio::test]
async fn upload_reaches_hidden_inputs_through_labels_and_boxes() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    let url = format!("file://{}", fixture("upload.html").display());
    run(s, Action::goto(url)).await.unwrap();

    // The input is display:none, so only its label can be seen.
    run(
        s,
        Action::Upload {
            target: "#cv-button".into(),
            files: vec![fixture("form.html")],
            via: UploadVia::Auto,
        },
    )
    .await
    .unwrap();
    run(
        s,
        Action::Upload {
            target: "#cover-box".into(),
            files: vec![fixture("login.html"), fixture("table.html")],
            via: UploadVia::Auto,
        },
    )
    .await
    .unwrap();
    let out = run(
        s,
        Action::Text {
            target: "#out".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(out, "cv:form.html;cover:login.html,table.html;");

    // Shadow DOM: CSS, role and name, and a label all reach inside.
    run(
        s,
        Action::Upload {
            target: "#resume".into(),
            files: vec![fixture("form.html")],
            via: UploadVia::Auto,
        },
    )
    .await
    .unwrap();
    run(
        s,
        Action::Upload {
            target: "text \"Upload resume\"".into(),
            files: vec![fixture("table.html")],
            via: UploadVia::Auto,
        },
    )
    .await
    .unwrap();
    run(
        s,
        Action::Type {
            target: "#phone".into(),
            text: "123".into(),
        },
    )
    .await
    .unwrap();
    run(s, Action::click("button \"Next\"")).await.unwrap();
    let out = run(
        s,
        Action::Text {
            target: "#out".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        out,
        "cv:form.html;cover:login.html,table.html;resume:form.html;resume:table.html;next;"
    );

    // A button that makes a detached input on click goes through the picker.
    run(
        s,
        Action::Upload {
            target: "#detached".into(),
            files: vec![fixture("login.html")],
            via: UploadVia::Auto,
        },
    )
    .await
    .unwrap();
    let out = run(
        s,
        Action::Text {
            target: "#out".into(),
        },
    )
    .await
    .unwrap();
    assert!(
        out.as_str().unwrap().ends_with("detached:login.html;"),
        "{out}"
    );

    let missing = run(
        s,
        Action::Upload {
            target: "#cv".into(),
            files: vec!["no-such-file.pdf".into()],
            via: UploadVia::Auto,
        },
    )
    .await;
    assert!(missing.is_err());
}

fn upload(target: &str, files: Vec<std::path::PathBuf>, via: UploadVia) -> Action {
    Action::Upload {
        target: target.into(),
        files,
        via,
    }
}

async fn out(s: &Session) -> String {
    let text = run(
        s,
        Action::Text {
            target: "#out".into(),
        },
    )
    .await
    .unwrap();
    text.as_str().unwrap().to_owned()
}

#[tokio::test]
async fn upload_drops_on_zones_and_pastes_into_boxes() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    let url = format!("file://{}", fixture("upload.html").display());
    run(s, Action::goto(url)).await.unwrap();

    // No input inside: auto drops it, with a type the zone can filter on.
    let dropped = run(
        s,
        upload("#drop-zone", vec![fixture("form.html")], UploadVia::Auto),
    )
    .await
    .unwrap();
    assert_eq!(dropped["via"], "drop");
    assert_eq!(dropped["handled"], true);
    let size = std::fs::metadata(fixture("form.html")).unwrap().len();
    assert!(
        out(s)
            .await
            .ends_with(&format!("drop:form.html/text/html/{size};")),
        "{}",
        out(s).await
    );

    let pasted = run(
        s,
        upload(
            "#paste-box",
            vec![fixture("login.html"), fixture("table.html")],
            UploadVia::Paste,
        ),
    )
    .await
    .unwrap();
    assert_eq!(pasted["handled"], true);
    assert!(out(s).await.ends_with("paste:login.html,table.html;"));

    // Nothing takes files here: a clear error, not a silent success.
    let ignored = run(
        s,
        upload("#dead-zone", vec![fixture("form.html")], UploadVia::Auto),
    )
    .await;
    let message = ignored.unwrap_err().to_string();
    assert!(
        message.contains("nothing at #dead-zone took the files"),
        "{message}"
    );
}

#[tokio::test]
async fn upload_downloads_url_files_first() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0; 1024];
        let _ = socket.read(&mut request).await;
        let body = "%PDF-1.4 hi";
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\n\
             Content-Disposition: attachment; filename=\"report.pdf\"\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(reply.as_bytes()).await.unwrap();
    });

    let s = &Session::new(SessionOptions::default());
    let url = format!("file://{}", fixture("upload.html").display());
    run(s, Action::goto(url)).await.unwrap();
    let file = format!("http://127.0.0.1:{port}/files/download?id=7");
    run(s, upload("#drop-zone", vec![file.into()], UploadVia::Auto))
        .await
        .unwrap();
    assert!(
        out(s)
            .await
            .ends_with("drop:report.pdf/application/pdf/11;"),
        "{}",
        out(s).await
    );

    let gone = run(
        s,
        upload(
            "#cv",
            vec!["http://127.0.0.1:9/missing.pdf".into()],
            UploadVia::Auto,
        ),
    )
    .await;
    assert!(gone.unwrap_err().to_string().contains("download of"));
}
