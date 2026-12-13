//! The browser as an okyra-core `Surface`: the port answers exactly what a
//! direct `Session::run` answers, so routing the daemon through it later
//! changes nothing an agent sees.

use okyra_core::{Surface, SurfaceKind};
use okyra_engine::{Action, BrowserTarget, Session, SessionOptions, cdp::find_chromium};

fn fixture_url() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/form.html");
    format!("file://{}", path.display())
}

fn p1() -> BrowserTarget {
    BrowserTarget {
        page: "p1".into(),
        group: None,
    }
}

#[tokio::test]
async fn the_port_answers_what_a_direct_run_answers() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = Session::new(SessionOptions::default());
    assert_eq!(s.kind(), SurfaceKind::Browser);
    Surface::run(&s, &p1(), Action::goto(fixture_url()))
        .await
        .unwrap();

    let snapshot = Action::Snapshot {
        interactive: false,
        max_lines: None,
    };
    let direct = s.run("p1", &snapshot).await.unwrap();
    let through_port = Surface::run(&s, &p1(), snapshot).await.unwrap();
    assert_eq!(through_port, direct);
    assert!(
        direct.as_str().unwrap().contains("textbox \"Name\" @e1"),
        "{direct}"
    );
}

#[tokio::test]
async fn a_failed_step_keeps_the_engine_error_text() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = Session::new(SessionOptions::default());
    Surface::run(&s, &p1(), Action::goto(fixture_url()))
        .await
        .unwrap();

    let direct = s.run("p1", &Action::click("@e99")).await.unwrap_err();
    let through_port = Surface::run(&s, &p1(), Action::click("@e99"))
        .await
        .unwrap_err();
    assert_eq!(through_port.to_string(), direct.to_string());
}

#[tokio::test]
async fn snapshot_is_the_interactive_view_cut_to_max_lines() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = Session::new(SessionOptions::default());
    Surface::run(&s, &p1(), Action::goto(fixture_url()))
        .await
        .unwrap();

    let direct = s
        .run(
            "p1",
            &Action::Snapshot {
                interactive: true,
                max_lines: Some(2),
            },
        )
        .await
        .unwrap();
    let through_port = Surface::snapshot(&s, &p1(), 2).await.unwrap();
    assert_eq!(through_port, direct.as_str().unwrap());
    assert!(!through_port.contains("text \"bottom\""), "{through_port}");
}
