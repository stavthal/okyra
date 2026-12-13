use okyra_engine::{Action, Session, SessionOptions, cdp::find_chromium};

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn download(target: &str, to: &std::path::Path, timeout_ms: Option<u64>) -> Action {
    Action::Download {
        target: target.into(),
        to: Some(to.to_path_buf()),
        timeout_ms,
    }
}

#[tokio::test]
async fn download_keeps_the_file_under_its_name() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let dest = std::env::temp_dir().join(format!("okyra-download-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dest);
    let s = &Session::new(SessionOptions::default());
    let url = format!("file://{}", fixture("download.html").display());
    s.run("p1", &Action::goto(url)).await.unwrap();

    let first = s
        .run("p1", &download("#invoice", &dest, None))
        .await
        .unwrap();
    assert_eq!(first["name"], "invoice-7.pdf", "{first}");
    assert_eq!(first["bytes"], 19);
    let path = std::path::PathBuf::from(first["path"].as_str().unwrap());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "%PDF-1.4 invoice 7\n"
    );

    // The same file again never overwrites the first.
    let second = s
        .run("p1", &download("#invoice", &dest, None))
        .await
        .unwrap();
    assert_eq!(second["name"], "invoice-7 (2).pdf", "{second}");

    // A click that downloads nothing fails within the timeout.
    let none = s.run("p1", &download("#nothing", &dest, Some(1500))).await;
    let message = none.unwrap_err().to_string();
    assert!(message.contains("started no download"), "{message}");
    std::fs::remove_dir_all(dest).unwrap();
}
