use okyra_engine::{
    Action, DialogAnswer, Error, Plan, Session, SessionOptions, cdp::find_chromium,
};
use serde_json::{Value, json};

fn fixture() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dialog.html");
    format!("file://{}", path.display())
}

async fn run(s: &Session, action: Action) -> okyra_engine::Result<Value> {
    s.run("p1", &action).await
}

fn click(target: &str) -> Action {
    Action::click(target)
}

fn dialog(answer: DialogAnswer, text: Option<&str>) -> Action {
    Action::Dialog {
        answer,
        text: text.map(str::to_owned),
    }
}

async fn out(s: &Session) -> Value {
    let text = Action::Text {
        target: "#out".into(),
    };
    run(s, text).await.unwrap()
}

#[tokio::test]
async fn a_dialog_stops_the_action_and_a_dialog_step_answers_it() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    run(s, Action::goto(fixture())).await.unwrap();

    // The click returns the confirm instead of hanging behind it.
    let clicked = run(s, click("#delete")).await.unwrap();
    assert_eq!(
        clicked,
        json!({ "dialog": { "type": "confirm", "message": "Delete invoice 7?" } })
    );
    // Other actions fail at once while it waits.
    let blocked = run(
        s,
        Action::Text {
            target: "#out".into(),
        },
    )
    .await;
    assert!(matches!(blocked, Err(Error::DialogOpen(_))), "{blocked:?}");

    // OK on the confirm opens the prompt, which the answer returns.
    let next = run(s, dialog(DialogAnswer::Accept, None)).await.unwrap();
    assert_eq!(
        next["dialog"],
        json!({ "type": "prompt", "message": "Your name, to sign the deletion", "default": "guest" })
    );
    assert_eq!(next["answered"][0]["answer"], "accept");
    let signed = run(s, dialog(DialogAnswer::Accept, Some("Ana Silva")))
        .await
        .unwrap();
    assert_eq!(signed["answered"][0]["text"], "Ana Silva");
    assert!(signed.get("dialog").is_none(), "{signed}");
    assert_eq!(out(s).await, "deleted by Ana Silva");

    // Cancel on the confirm.
    run(s, click("#delete")).await.unwrap();
    run(s, dialog(DialogAnswer::Dismiss, None)).await.unwrap();
    assert_eq!(out(s).await, "kept");

    // A dialog opened by script in evaluate returns the same way.
    let evaluated = Action::Evaluate {
        expression: "alert('From script')".into(),
    };
    let alert = run(s, evaluated).await.unwrap();
    assert_eq!(alert["dialog"]["type"], "alert");
    run(s, dialog(DialogAnswer::Accept, None)).await.unwrap();
}

#[tokio::test]
async fn answers_given_first_meet_the_dialogs_as_they_open() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    let plan: Plan = serde_json::from_value(json!({ "steps": [
        { "action": "goto", "url": fixture() },
        { "action": "dialog", "answer": "accept" },
        { "action": "dialog", "answer": "accept", "text": "Rui" },
        { "action": "click", "target": "#delete", "name": "click" },
        { "action": "text", "target": "#out", "name": "out" },
    ] }))
    .unwrap();
    let result = s.run_plan(&plan, "p1").await;
    assert!(result.ok, "{result:?}");
    assert_eq!(result.results["out"], "deleted by Rui");
    let answered = &result.results["click"]["answered"];
    assert_eq!(answered[0]["type"], "confirm");
    assert_eq!(
        answered[1],
        json!({ "type": "prompt", "message": "Your name, to sign the deletion", "default": "guest", "answer": "accept", "text": "Rui" })
    );

    // A plan that meets a dialog it has no answer for stops on it.
    let plan: Plan = serde_json::from_value(json!({ "steps": [
        { "action": "click", "target": "#hello" },
        { "action": "text", "target": "#out" },
    ] }))
    .unwrap();
    let result = s.run_plan(&plan, "p1").await;
    assert!(!result.ok);
    let failed = result.failed.unwrap();
    assert_eq!(failed.index, 1);
    assert!(
        failed.error.contains("alert \"Hello there\""),
        "{}",
        failed.error
    );
    run(s, dialog(DialogAnswer::Accept, None)).await.unwrap();
    assert_eq!(out(s).await, "greeted");

    // An answer the next action did not use is dropped, not kept for a
    // later dialog nobody expected.
    let queued = run(s, dialog(DialogAnswer::Accept, None)).await.unwrap();
    assert_eq!(queued["waiting"], 1);
    run(s, click("#guard")).await.unwrap();
    let clicked = run(s, click("#delete")).await.unwrap();
    assert_eq!(clicked["dialog"]["type"], "confirm", "{clicked}");
    run(s, dialog(DialogAnswer::Dismiss, None)).await.unwrap();
}

#[tokio::test]
async fn leaving_a_guarded_page_asks_first() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    run(s, Action::goto(fixture())).await.unwrap();
    run(s, click("#guard")).await.unwrap();
    let leave = run(s, Action::goto("about:blank")).await.unwrap();
    assert_eq!(leave["dialog"]["type"], "beforeunload", "{leave}");
    run(s, dialog(DialogAnswer::Accept, None)).await.unwrap();
    let url = Action::Evaluate {
        expression: "location.href".into(),
    };
    assert_eq!(run(s, url).await.unwrap(), "about:blank");
}
