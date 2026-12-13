use okyra_cdp::{Browser, LaunchOptions, find_chromium};
use serde_json::json;

#[tokio::test]
async fn gets_browser_version_and_page_events() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let browser = Browser::launch(LaunchOptions::default()).await.unwrap();
    let cdp = &browser.connection;

    let version = cdp.call("Browser.getVersion", json!({})).await.unwrap();
    assert!(version["protocolVersion"].is_string(), "{version}");

    // Open a tab, attach to it, and watch a page load event arrive.
    let target = cdp
        .call("Target.createTarget", json!({ "url": "about:blank" }))
        .await
        .unwrap();
    let attached = cdp
        .call(
            "Target.attachToTarget",
            json!({ "targetId": target["targetId"], "flatten": true }),
        )
        .await
        .unwrap();
    let session = attached["sessionId"].as_str().unwrap();

    let mut events = cdp.events();
    cdp.call_session(session, "Page.enable", json!({}))
        .await
        .unwrap();
    cdp.call_session(
        session,
        "Page.navigate",
        json!({ "url": "data:text/html,<h1>okyra</h1>" }),
    )
    .await
    .unwrap();

    let loaded = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let event = events.recv().await.unwrap();
            if event.method == "Page.loadEventFired" && event.session_id.as_deref() == Some(session)
            {
                return event;
            }
        }
    })
    .await
    .expect("no Page.loadEventFired within 10 s");
    assert!(loaded.params["timestamp"].is_number());
}

#[tokio::test]
async fn reports_protocol_errors() {
    if find_chromium().is_none() {
        return;
    }
    let browser = Browser::launch(LaunchOptions::default()).await.unwrap();
    let err = browser
        .connection
        .call("Nope.notAMethod", json!({}))
        .await
        .unwrap_err();
    assert!(matches!(err, okyra_cdp::Error::Protocol { .. }), "{err}");
}
