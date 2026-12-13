//! `handoff` in okyra's own browser: its overlay with a Done button, the
//! address and target checks, the timeout, and that page reads never see
//! the overlay.

use std::time::Duration;

use okyra_engine::{Action, Session, SessionOptions, cdp::find_chromium};
use serde_json::{Value, json};

fn fixture() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/handoff.html");
    format!("file://{}", path.display())
}

fn handoff(until_url: Option<&str>, until: Option<&str>, timeout_ms: u64) -> Action {
    Action::Handoff {
        message: "Sign in, then click Done".into(),
        until_url: until_url.map(str::to_owned),
        until: until.map(str::to_owned),
        timeout_ms: Some(timeout_ms),
    }
}

async fn eval(s: &Session, expression: &str) -> Value {
    let action = Action::Evaluate {
        expression: expression.into(),
    };
    s.run("p1", &action).await.unwrap()
}

/// Waits until the handoff overlay is in the page.
async fn overlay_shown(s: &Session) {
    for _ in 0..200 {
        if eval(s, "!!document.querySelector('okyra-handoff')").await == true {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("no handoff overlay");
}

#[tokio::test]
async fn the_person_clicks_done_and_reads_never_see_the_overlay() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    s.run("p1", &Action::goto(fixture())).await.unwrap();

    let person = async {
        overlay_shown(s).await;
        let snapshot = Action::Snapshot {
            interactive: false,
            max_lines: None,
        };
        let outline = s.run("p1", &snapshot).await.unwrap();
        let outline = outline.as_str().unwrap();
        assert!(
            !outline.contains("Done") && !outline.contains("Waiting"),
            "{outline}"
        );
        let buttons = Action::Extract {
            target: "button".into(),
            limit: None,
        };
        assert_eq!(s.run("p1", &buttons).await.unwrap(), json!(["Continue"]));
        assert_eq!(
            eval(s, "document.body.innerText.includes('Done')").await,
            false
        );

        // A real mouse click on the button, as the person makes it. Its
        // shadow root is closed and okyra's state lives in okyra's own
        // world, so the page cannot reach the button: aim by its layout,
        // the right end of the bar 14 px from the bottom right corner.
        let r = eval(s, "[innerWidth - 50, innerHeight - 32]").await;
        let point = format!("{},{}", r[0], r[1]);
        s.run("p1", &Action::click(point)).await.unwrap();
    };
    let wait = handoff(None, None, 15_000);
    let (done, ()) = tokio::join!(s.run("p1", &wait), person);
    let done = done.unwrap();
    assert_eq!(done["by"], "person", "{done}");
    assert!(done["url"].as_str().unwrap().ends_with("handoff.html"));
    assert_eq!(
        eval(
            s,
            "[typeof window.__okyraHandoff, !!document.querySelector('okyra-handoff')]"
        )
        .await,
        json!(["undefined", false]),
        "the overlay goes once the person is done"
    );

    // A target that cannot work fails at once, not after the timeout.
    let started = std::time::Instant::now();
    let bad = handoff(None, Some("div[[["), 15_000);
    let err = s.run("p1", &bad).await.unwrap_err();
    assert!(err.to_string().contains("script error"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(
        eval(s, "!!document.querySelector('okyra-handoff')").await,
        false
    );

    // A new handoff starts with a fresh Done.
    let err = s.run("p1", &handoff(None, None, 600)).await.unwrap_err();
    assert!(err.to_string().contains("did not finish"), "{err}");
}

#[tokio::test]
async fn a_handoff_ends_on_its_own_when_the_address_or_the_page_says_so() {
    if find_chromium().is_none() {
        return;
    }
    let s = &Session::new(SessionOptions::default());
    s.run("p1", &Action::goto(fixture())).await.unwrap();

    let welcome = async {
        overlay_shown(s).await;
        eval(s, "setTimeout(() => document.body.insertAdjacentHTML('beforeend', '<p>Welcome back, Dana</p>'), 300)").await;
    };
    let wait = handoff(None, Some("text \"Welcome back\""), 10_000);
    let (done, ()) = tokio::join!(s.run("p1", &wait), welcome);
    assert_eq!(done.unwrap()["by"], "selector");

    let signed_in = async {
        overlay_shown(s).await;
        eval(s, "location.hash = 'signed-in'").await;
    };
    let wait = handoff(Some("*handoff.html#signed-in"), None, 10_000);
    let (done, ()) = tokio::join!(s.run("p1", &wait), signed_in);
    let done = done.unwrap();
    assert_eq!(done["by"], "url");
    assert!(done["url"].as_str().unwrap().ends_with("#signed-in"));

    // The person loads a new page: the overlay comes back on it.
    let navigated = async {
        overlay_shown(s).await;
        eval(s, "location.href = location.pathname + '?step=2'").await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        overlay_shown(s).await;
        eval(s, "location.hash = 'done'").await;
    };
    let wait = handoff(Some("?step=2#done"), None, 10_000);
    let (done, ()) = tokio::join!(s.run("p1", &wait), navigated);
    assert_eq!(done.unwrap()["by"], "url");
}
