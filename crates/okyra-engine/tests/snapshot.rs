use okyra_engine::{Action, Error, Session, SessionOptions, cdp::find_chromium};
use serde_json::Value;

fn fixture_url() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/form.html");
    format!("file://{}", path.display())
}

async fn snapshot(s: &Session, interactive: bool) -> String {
    let out = s
        .run(
            "p1",
            &Action::Snapshot {
                interactive,
                max_lines: None,
            },
        )
        .await
        .unwrap();
    out.as_str().unwrap().to_owned()
}

async fn run(s: &Session, action: Action) -> okyra_engine::Result<Value> {
    s.run("p1", &action).await
}

#[tokio::test]
async fn refs_drive_actions_and_never_repeat() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    run(s, Action::goto(fixture_url())).await.unwrap();

    let snap = snapshot(s, false).await;
    assert!(snap.starts_with("page \"okyra fixture\" file://"), "{snap}");
    assert!(
        snap.contains("form:\n  textbox \"Name\" @e1\n  button \"Greet\" @e2\n"),
        "{snap}"
    );
    assert!(snap.contains("text \"bottom\""), "{snap}");
    assert!(
        !snap.contains("text \"Name\""),
        "a label is not repeated: {snap}"
    );

    // The same elements keep their refs on a second snapshot.
    assert_eq!(snapshot(s, false).await, snap);

    run(
        s,
        Action::Type {
            target: "@e1".into(),
            text: "ref".into(),
        },
    )
    .await
    .unwrap();
    run(s, Action::click("@e2")).await.unwrap();
    let out = run(
        s,
        Action::Evaluate {
            expression: "out.textContent".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(out, "Hello ref");

    // Interactive only drops text; the late button gets the next ref once shown.
    run(
        s,
        Action::Evaluate {
            expression: "new Promise((done) => { const check = () => \
                late.checkVisibility() ? done() : setTimeout(check, 10); check(); })"
                .into(),
        },
    )
    .await
    .unwrap();
    let widgets = snapshot(s, true).await;
    assert!(!widgets.contains("text "), "{widgets}");
    assert!(widgets.contains("button \"Late\" @e3"), "{widgets}");

    // After a navigation old refs fail fast and new ones do not reuse them.
    run(s, Action::goto(fixture_url())).await.unwrap();
    let stale = run(s, Action::click("@e2")).await.unwrap_err();
    assert!(matches!(stale, Error::StaleRef(_)), "{stale}");
    let fresh = snapshot(s, true).await;
    assert!(fresh.contains("textbox \"Name\" @e4"), "{fresh}");
}

#[tokio::test]
async fn controls_inside_labels_are_listed_and_fillable() {
    if find_chromium().is_none() {
        return;
    }
    let s = &Session::new(SessionOptions::default());
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/order.html");
    let url = format!("file://{}", path.display());
    run(s, Action::goto(url)).await.unwrap();

    let widgets = snapshot(s, true).await;
    for line in [
        "textbox \"Customer name:\" @e1 = \"Old name\"",
        "radio \"Small\" @e2",
        "radio \"Medium\" @e3",
        "checkbox \"Onion\" @e4",
        "combobox \"Crust\" @e5 = \"Thin\"",
        "textbox \"Delivery time:\" @e6",
        "button \"Submit order\" @e7",
    ] {
        assert!(widgets.contains(line), "missing {line}: {widgets}");
    }

    for action in [
        Action::Type {
            target: "@e1".into(),
            text: "Ana".into(),
        },
        Action::click("@e3"),
        Action::click("@e4"),
        Action::Select {
            target: "@e5".into(),
            value: "Deep pan".into(),
        },
        // A time input ignores typed keys; okyra sets it like a user edit.
        Action::Type {
            target: "@e6".into(),
            text: "19:30".into(),
        },
        Action::click("@e7"),
    ] {
        run(s, action).await.unwrap();
    }
    let out = run(
        s,
        Action::Evaluate {
            expression: "out.textContent".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        out,
        "custname=Ana&size=medium&topping=onion&crust=deep&delivery=19%3A30"
    );

    let missing = run(
        s,
        Action::Select {
            target: "@e5".into(),
            value: "Stuffed".into(),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(
        missing.to_string(),
        "@e5 has no option Stuffed; options: Thin, Deep pan"
    );
}

#[tokio::test]
async fn rows_toggles_and_role_name_targets() {
    if find_chromium().is_none() {
        return;
    }
    let s = &Session::new(SessionOptions::default());
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/widgets.html");
    run(s, Action::goto(format!("file://{}", path.display())))
        .await
        .unwrap();

    let snap = snapshot(s, false).await;
    // A table row is one line, with its widgets inline.
    assert!(snap.contains("row \"Name | Role\""), "{snap}");
    assert!(
        snap.contains("row \"Ana | Admin [link \"edit\" @e"),
        "{snap}"
    );
    // Checkboxes drawn over at opacity 0 are listed, named by their row.
    assert!(snap.contains("checkbox \"feed cat\" @e"), "{snap}");

    // Targets written like snapshot lines, no snapshot ref needed.
    for action in [
        Action::click("checkbox \"feed cat\""),
        Action::click("button \"Open settings\""),
        Action::Type {
            target: "textbox \"Nickname\"".into(),
            text: "bo".into(),
        },
        // The placeholder works as the name too.
        Action::Type {
            target: "textbox \"Pick a short name\"".into(),
            text: "ana".into(),
        },
        // Two buttons are called Save; the open modal dialog wins.
        Action::click("button \"save\""),
    ] {
        run(s, action).await.unwrap();
    }
    let text = |target: &str| Action::Text {
        target: target.into(),
    };
    assert_eq!(run(s, text("#left")).await.unwrap(), "1 left");
    assert_eq!(run(s, text("#saved")).await.unwrap(), "dialog ana");
    // `text "..."` finds the innermost element holding those words.
    assert_eq!(run(s, text("text \"left\"")).await.unwrap(), "1 left");
    // A guessed role falls back to any role with that name.
    run(s, Action::click("link \"Save\"")).await.unwrap();
    assert_eq!(run(s, text("#saved")).await.unwrap(), "page");

    let missing = run(s, text("button \"Delete everything\""))
        .await
        .unwrap_err();
    assert!(matches!(missing, Error::NotFound(_)), "{missing}");

    // Extract reads a table as rows and a list as items.
    let table = run(
        s,
        Action::Extract {
            target: "table".into(),
            limit: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        table,
        serde_json::json!([["Name", "Role"], ["Ana", "Admin edit"]])
    );
    let todos = run(
        s,
        Action::Extract {
            target: "#todos".into(),
            limit: Some(1),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        todos,
        serde_json::json!(["wash car", "… 1 more, raise limit to see them"])
    );
}

#[tokio::test]
async fn bare_ref_numbers_work_like_refs() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    run(s, Action::goto(fixture_url())).await.unwrap();
    let snap = snapshot(s, true).await;
    assert!(snap.contains("textbox \"Name\" @e1"), "{snap}");

    // `1` and `e1` both mean @e1, as `okyra type 1 ...` sends them.
    run(
        s,
        Action::Type {
            target: "1".into(),
            text: "num".into(),
        },
    )
    .await
    .unwrap();
    run(s, Action::click("e2")).await.unwrap();
    let out = run(
        s,
        Action::Evaluate {
            expression: "out.textContent".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(out, "Hello num");

    // A number whose element went away is a stale ref, not a bad selector.
    run(s, Action::goto(fixture_url())).await.unwrap();
    let stale = run(s, Action::click("2")).await.unwrap_err();
    assert!(matches!(stale, Error::StaleRef(_)), "{stale}");
}
