use okyra_engine::{Action, Plan, Session, SessionOptions, cdp::find_chromium};
use serde_json::{Value, json};

fn fixture() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/input.html");
    format!("file://{}", path.display())
}

async fn run(session: &Session, action: Action) -> okyra_engine::Result<Value> {
    session.run("p1", &action).await
}

async fn read(session: &Session, expression: &str) -> Value {
    let action = Action::Evaluate {
        expression: expression.into(),
    };
    run(session, action).await.unwrap()
}

async fn open() -> Option<Session> {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return None;
    }
    let s = Session::new(SessionOptions::default());
    run(&s, Action::goto(fixture())).await.unwrap();
    Some(s)
}

fn drag(from: &str, to: &str) -> Action {
    Action::Drag {
        from: from.into(),
        to: to.into(),
    }
}

#[tokio::test]
async fn drag_moves_html5_cards_and_pointer_rows() {
    let Some(s) = open().await else { return };

    // HTML5: the card id set in dragstart arrives in drop. A heading
    // targets its column, as a snapshot shows it.
    let moved = run(&s, drag("#c1", "heading \"Done\"")).await.unwrap();
    assert_eq!(moved, json!({ "via": "html5" }));
    assert_eq!(
        read(&s, "document.getElementById('c1').parentElement.id").await,
        "done"
    );

    // A drop nobody takes is an error, not a silent success.
    let err = run(&s, drag("#c1", "#target")).await.unwrap_err();
    assert_eq!(
        err.to_string(),
        "drag: nothing at #target took the drop of #c1"
    );

    // Pointer events: press, moves past the threshold, release over Three.
    let sorted = run(&s, drag("li:first-child", "li:last-child"))
        .await
        .unwrap();
    assert_eq!(sorted, json!({ "via": "pointer" }));
    let order = "[...document.querySelectorAll('#sortable li')].map((li) => li.textContent).join()";
    assert_eq!(read(&s, order).await, "Two,One,Three");

    let err = run(&s, drag("#nope", "#done")).await.unwrap_err();
    assert_eq!(err.to_string(), "no element matches #nope");
}

#[tokio::test]
async fn click_double_and_right() {
    let Some(s) = open().await else { return };
    let click = |double, right| Action::Click {
        target: "button \"Target\"".into(),
        double,
        right,
    };
    run(&s, click(true, false)).await.unwrap();
    assert_eq!(
        read(&s, "document.getElementById('target').dataset.got").await,
        "dblclick"
    );
    run(&s, click(false, true)).await.unwrap();
    assert_eq!(
        read(&s, "document.getElementById('target').dataset.got").await,
        "contextmenu"
    );

    // A heading target with no such heading still finds the control.
    run(&s, Action::click("heading \"Target\"")).await.unwrap();

    // Plans spell them as fields of click.
    let plan: Plan = serde_json::from_value(json!({ "steps": [
        { "action": "evaluate", "expression": "delete document.getElementById('target').dataset.got" },
        { "action": "click", "target": "#target", "double": true },
        { "action": "evaluate", "expression": "document.getElementById('target').dataset.got", "name": "got" }
    ] }))
    .unwrap();
    let out = serde_json::to_value(s.run_plan(&plan, "p1").await).unwrap();
    assert_eq!(out["results"]["got"], "dblclick", "{out}");
}

#[tokio::test]
async fn paste_html_into_editors_and_text_into_fields() {
    let Some(s) = open().await else { return };
    let paste = |target: &str, html: Option<&str>, text: Option<&str>| Action::Paste {
        target: target.into(),
        html: html.map(Into::into),
        text: text.map(Into::into),
    };
    let table = "<table><tr><th>Version</th><th>Owner</th></tr><tr><td>2.4.0</td><td>Maria</td></tr></table>";

    // A rich editor's paste handler gets both flavours.
    let pasted = run(&s, paste("#editor", Some(table), None)).await.unwrap();
    assert_eq!(pasted, json!({ "via": "paste" }));
    assert_eq!(
        read(&s, "document.querySelectorAll('#editor td').length").await,
        2
    );
    assert_eq!(
        read(&s, "document.getElementById('editor').dataset.plain").await,
        "Version\tOwner\n2.4.0\tMaria"
    );

    // No handler: the editor inserts the html itself.
    let inserted = run(&s, paste("#plain-editor", Some(table), None))
        .await
        .unwrap();
    assert_eq!(inserted, json!({ "via": "insert_html" }));
    assert_eq!(
        read(&s, "document.querySelectorAll('#plain-editor th').length").await,
        2
    );

    // A plain field gets the text.
    let typed = run(&s, paste("#field", Some(table), None)).await.unwrap();
    assert_eq!(typed, json!({ "via": "insert_text" }));
    assert_eq!(
        read(&s, "document.getElementById('field').value").await,
        "Version\tOwner 2.4.0\tMaria"
    );

    let err = run(&s, paste("#field", None, None)).await.unwrap_err();
    assert_eq!(err.to_string(), "paste: give text, html or both");
}
