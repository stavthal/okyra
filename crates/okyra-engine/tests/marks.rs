use okyra_engine::{Action, Error, Session, SessionOptions, cdp::find_chromium};
use serde_json::Value;

fn fixture() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/chart.html");
    format!("file://{}", path.display())
}

async fn run(s: &Session, action: Action) -> okyra_engine::Result<Value> {
    s.run("p1", &action).await
}

#[tokio::test]
async fn chart_marks_show_in_snapshots_and_take_actions() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    run(s, Action::goto(fixture())).await.unwrap();
    let snapshot = Action::Snapshot {
        interactive: false,
        max_lines: None,
    };
    let snap = run(s, snapshot.clone()).await.unwrap();
    let snap = snap.as_str().unwrap();

    // Ten unlabelled bars: the run, its first three, and how to reach all.
    assert!(snap.contains("graphics:\n"), "{snap}");
    assert!(snap.contains("  text \"Weeks 1 to 10\"\n"), "{snap}");
    assert!(snap.contains("  marks #rain rect.bar (10):\n"), "{snap}");
    assert!(snap.contains("    mark 1 @e"), "{snap}");
    assert!(snap.contains("    mark 3 @e"), "{snap}");
    assert!(!snap.contains("    mark 4 @e"), "{snap}");
    assert!(
        snap.contains("    … 7 more, each \"#rain rect.bar\" visits all\n"),
        "{snap}"
    );
    // The background and the axis are not marks.
    assert!(!snap.contains("marks #rain rect (1)"), "{snap}");
    assert!(!snap.contains("path"), "{snap}");
    // Labelled points show every label: aria-label, data-*, an SVG title.
    assert!(snap.contains("graphics \"Stations\":\n"), "{snap}");
    assert!(snap.contains("marks circle.pt (3):"), "{snap}");
    assert!(
        snap.contains("mark 1 @e") && snap.contains(" \"Lisbon 24\""),
        "{snap}"
    );
    assert!(snap.contains(" \"city=Porto temp=19\""), "{snap}");
    assert!(snap.contains(" \"Faro 27\""), "{snap}");
    // An icon is not a chart.
    assert_eq!(snap.matches("graphics").count(), 2, "{snap}");
    // Refs are stable across snapshots.
    assert_eq!(run(s, snapshot).await.unwrap(), snap);

    // A mark's ref and the run's selector both work as targets.
    let line = snap.lines().find(|l| l.contains("mark 2 @e")).unwrap();
    let mark = line.trim().split(' ').nth(2).unwrap();
    let hover = Action::Hover {
        target: mark.into(),
    };
    assert_eq!(run(s, hover).await.unwrap(), "Week 2: 30 mm");
    let hover_all = serde_json::from_value(serde_json::json!({ "steps": [
        { "action": "each", "target": "#rain rect.bar", "open": "click", "name": "weeks",
          "steps": [{ "action": "hover", "target": "@item", "name": "tip" }] },
    ] }))
    .unwrap();
    let result = serde_json::to_value(s.run_plan(&hover_all, "p1").await).unwrap();
    let weeks = result["results"]["weeks"].as_array().unwrap();
    assert_eq!(weeks.len(), 10, "{result:#}");
    assert_eq!(weeks[4]["tip"], "Week 5: 41 mm");
}

#[tokio::test]
async fn bare_roles_are_the_first_visible_match() {
    if find_chromium().is_none() {
        return;
    }
    let s = &Session::new(SessionOptions::default());
    run(s, Action::goto(fixture())).await.unwrap();

    // `textbox` in type means the first visible text box on the page.
    let typed = Action::Type {
        target: "textbox".into(),
        text: "hello".into(),
    };
    run(s, typed).await.unwrap();
    let text = |target: &str| Action::Text {
        target: target.into(),
    };
    assert_eq!(run(s, text("#echo")).await.unwrap(), "first hello");
    let click = Action::click("textbox");
    run(s, click).await.unwrap();
    let extract = Action::Extract {
        target: "textbox".into(),
        limit: None,
    };
    assert_eq!(run(s, extract).await.unwrap().as_array().unwrap().len(), 2);

    // No visible element with the role: a clear not found error.
    let missing = run(s, Action::click("checkbox")).await.unwrap_err();
    assert!(matches!(missing, Error::NotFound(_)), "{missing}");
    assert_eq!(missing.to_string(), "no element matches checkbox");
}
