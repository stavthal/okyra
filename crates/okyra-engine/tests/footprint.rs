//! The hostile page of bench task t25: it replaces `Array.prototype.map`,
//! `JSON.stringify`, `querySelector` and `setTimeout` with broken ones.
//! okyra's own scripts run in their isolated world, so they still read and
//! act, and they leave nothing on the page's `window`.

use okyra_engine::{Action, Session, SessionOptions, cdp::find_chromium};
use serde_json::json;

fn fixture() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../bench/fixtures/hostile.html")
        .canonicalize()
        .unwrap();
    format!("file://{}", path.display())
}

#[tokio::test]
async fn a_page_that_breaks_built_ins_cannot_break_okyra() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    s.run("p1", &Action::goto(fixture())).await.unwrap();

    let snapshot = Action::Snapshot {
        interactive: true,
        max_lines: None,
    };
    let outline = s.run("p1", &snapshot).await.unwrap();
    let outline = outline.as_str().unwrap();
    assert!(outline.contains("Open a ticket"), "{outline}");
    // A ref from the snapshot still works on the next call.
    let open = outline
        .lines()
        .find(|l| l.contains("Open a ticket"))
        .and_then(|l| l.split_whitespace().find(|w| w.starts_with("@e")))
        .unwrap();
    s.run("p1", &Action::click(open)).await.unwrap();

    let steps = [
        Action::Type {
            target: "#order".into(),
            text: "5521".into(),
        },
        Action::Select {
            target: "#reason".into(),
            value: "Damaged item".into(),
        },
        Action::click("#refund"),
        Action::click("button \"Send ticket\""),
    ];
    for step in &steps {
        s.run("p1", step).await.unwrap();
    }
    // Settle still waits for the page's 400 ms timer.
    let result = Action::Text {
        target: "#result".into(),
    };
    let result = s.run("p1", &result).await.unwrap();
    assert_eq!(result, json!("Ticket BC-7Q4X opened for order 5521."));

    let extract = Action::Extract {
        target: "label".into(),
        limit: None,
    };
    let labels = s.run("p1", &extract).await.unwrap();
    assert_eq!(labels.as_array().map(Vec::len), Some(3), "{labels}");

    // `eval` runs in the page's world: it sees the page's broken built ins
    // and none of okyra's globals.
    let globals = Action::Evaluate {
        expression:
            "[[1].map((x) => x).length, typeof window.__okyra, typeof window.__okyraMutated]".into(),
    };
    let globals = s.run("p1", &globals).await.unwrap();
    assert_eq!(globals, json!([0, "undefined", "undefined"]));
}
