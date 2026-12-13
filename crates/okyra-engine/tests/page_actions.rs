use okyra_engine::{Action, Session, SessionOptions, cdp::find_chromium};
use serde_json::Value;

fn fixture_url() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/form.html");
    format!("file://{}", path.display())
}

async fn run(session: &Session, action: Action) -> okyra_engine::Result<Value> {
    session.run("p1", &action).await
}

async fn eval(session: &Session, expression: &str) -> Value {
    run(
        session,
        Action::Evaluate {
            expression: expression.into(),
        },
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn every_action_works_on_the_fixture() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());

    let loaded = run(s, Action::goto(fixture_url())).await.unwrap();
    assert_eq!(loaded["title"], "okyra fixture");

    run(
        s,
        Action::Type {
            target: "#name".into(),
            text: "okyra".into(),
        },
    )
    .await
    .unwrap();
    run(s, Action::click("#greet")).await.unwrap();
    assert_eq!(eval(s, "out.textContent").await, "Hello okyra");

    // Typing replaces the old text; Enter submits through a real key event.
    run(
        s,
        Action::Type {
            target: "#name".into(),
            text: "okyra!".into(),
        },
    )
    .await
    .unwrap();
    run(
        s,
        Action::Press {
            key: "Enter".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(eval(s, "out.textContent").await, "Hello okyra!");
    let pressed = eval(s, "pressed.textContent").await;
    assert!(pressed.as_str().unwrap().contains("Enter"), "{pressed}");

    // The button appears 300 ms after load; click waits for it.
    run(s, Action::click("#late")).await.unwrap();
    assert_eq!(eval(s, "out.textContent").await, "late clicked");

    let scrolled = run(
        s,
        Action::Scroll {
            target: None,
            dx: 0.0,
            dy: 500.0,
        },
    )
    .await
    .unwrap();
    assert_eq!(scrolled["y"], 500);
    let scrolled = run(
        s,
        Action::Scroll {
            target: Some("#bottom".into()),
            dx: 0.0,
            dy: 0.0,
        },
    )
    .await
    .unwrap();
    assert!(scrolled["y"].as_f64().unwrap() > 2000.0, "{scrolled}");

    let shot = run(
        s,
        Action::Screenshot {
            path: None,
            annotate: false,
            full: false,
            target: None,
        },
    )
    .await
    .unwrap();
    let path = shot["path"].as_str().unwrap();
    assert_eq!(&std::fs::read(path).unwrap()[..4], b"\x89PNG");
    std::fs::remove_file(path).unwrap();

    let missing = run(s, Action::click("#nope")).await.unwrap_err();
    assert_eq!(missing.to_string(), "no element matches #nope");
    let thrown = run(
        s,
        Action::Evaluate {
            expression: "null.x".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(
        thrown.to_string().starts_with("script error: TypeError"),
        "{thrown}"
    );

    // Pages are independent tabs.
    s.run("p2", &Action::goto("data:text/html,<title>two</title>"))
        .await
        .unwrap();
    assert_eq!(s.page_labels().await, vec!["p1", "p2"]);
    s.close("p2").await.unwrap();
    assert_eq!(s.page_labels().await, vec!["p1"]);
}
