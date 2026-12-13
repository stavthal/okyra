use okyra_engine::{Action, Session, SessionOptions, cdp::find_chromium};
use serde_json::Value;

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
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

/// Width and height from a PNG header.
fn png_size(bytes: &[u8]) -> (u32, u32) {
    let be = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    (be(16), be(20))
}

#[tokio::test]
async fn annotated_screenshot_lists_refs_whose_points_click() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    let url = format!("file://{}", fixture("vision.html").display());
    run(s, Action::goto(url)).await.unwrap();

    let shot = run(
        s,
        Action::Screenshot {
            path: None,
            annotate: true,
            full: false,
            target: None,
        },
    )
    .await
    .unwrap();
    let refs: Vec<&str> = shot["refs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    // Centre of #go: 100 + 120 / 2, 100 + 40 / 2.
    let go = refs.iter().find(|r| r.contains("button \"Go\"")).unwrap();
    assert!(go.ends_with(" at 160,120"), "{go}");
    // Off screen elements are not drawn.
    assert!(!refs.iter().any(|r| r.contains("Far below")), "{refs:?}");

    // One image pixel per CSS pixel.
    let bytes = std::fs::read(shot["path"].as_str().unwrap()).unwrap();
    // The scrollbar is left out, as in clientWidth.
    let viewport = eval(
        s,
        "[document.documentElement.clientWidth, document.documentElement.clientHeight]",
    )
    .await;
    let (w, h) = png_size(&bytes);
    assert_eq!(json_pair(&viewport), (w, h));
    // The drawing is gone after the capture.
    assert_eq!(
        eval(s, "!!document.getElementById('__okyra_marks')").await,
        false
    );

    // The legend's ref and point both reach the button.
    let r = go.split_whitespace().next().unwrap();
    run(s, Action::click(r)).await.unwrap();
    run(s, Action::click("160,120")).await.unwrap();
    assert_eq!(
        eval(s, "document.getElementById('go').dataset.clicks").await,
        "2"
    );

    // Under a modal dialog only the dialog's controls can be clicked, so
    // only they are listed.
    eval(s, "document.getElementById('dialog').showModal()").await;
    let shot = run(
        s,
        Action::Screenshot {
            path: None,
            annotate: true,
            full: false,
            target: None,
        },
    )
    .await
    .unwrap();
    let refs = shot["refs"].to_string();
    assert!(refs.contains("button \\\"Submit\\\""), "{refs}");
    assert!(!refs.contains("button \\\"Go\\\""), "{refs}");
}

fn json_pair(v: &Value) -> (u32, u32) {
    (v[0].as_u64().unwrap() as u32, v[1].as_u64().unwrap() as u32)
}

#[tokio::test]
async fn points_reach_canvas_spots_and_fields() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    let url = format!("file://{}", fixture("vision.html").display());
    run(s, Action::goto(url)).await.unwrap();

    // The canvas starts at 400,100, so this is 50,70 inside it.
    run(s, Action::click("450,170")).await.unwrap();
    assert_eq!(
        eval(s, "document.getElementById('hit').textContent").await,
        "hit 50,70"
    );

    // Typing at a point replaces the field's text, as with any target.
    run(
        s,
        Action::Type {
            target: "150, 215".into(),
            text: "Stavros".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        eval(s, "document.getElementById('name').value").await,
        "Stavros"
    );
    let text = run(
        s,
        Action::Text {
            target: "160,120".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(text, "Go");
}
