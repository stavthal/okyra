//! Who controls a tab, through a fake okyra extension: an action waits
//! while the person has the tab, gives up with human_in_control when they
//! keep it, and the extension's own refusal of input says the same. No
//! browser runs. One test in this file, as it sets the environment.

use std::net::{Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use okyra_engine::cdp::relay::fake::FakeExtension;
use okyra_engine::{Action, Error, Session, SessionOptions};
use serde_json::{Value, json};

/// The person's part, set by the test: how many Okyra.control asks they
/// still hold the tab for (usize::MAX for good), and whether the extension
/// refuses input because they took the tab mid action.
#[derive(Default)]
struct Person {
    holds_for: AtomicUsize,
    refuses_input: AtomicUsize,
}

fn methods(log: &Mutex<Vec<String>>) -> Vec<String> {
    log.lock().unwrap().clone()
}

#[tokio::test]
async fn actions_wait_for_the_person_and_reads_say_who_has_the_tab() {
    let config = std::env::temp_dir().join(format!("okyra-test-control-{}", std::process::id()));
    // SAFETY: the only test in this binary, set before any thread reads it.
    unsafe {
        std::env::set_var("XDG_CONFIG_HOME", &config);
        std::env::set_var("OKYRA_HUMAN_WAIT_MS", "600");
    }
    let token_path = okyra_engine::cdp::relay::token_path().unwrap();
    let token = okyra_engine::cdp::relay::load_or_create_token(&token_path).unwrap();
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();

    let person = Arc::new(Person::default());
    let log = Arc::new(Mutex::new(Vec::new()));
    let (p, l) = (person.clone(), log.clone());
    tokio::spawn(async move {
        let extension = loop {
            match FakeExtension::connect((Ipv4Addr::LOCALHOST, port).into(), &token).await {
                Ok(extension) => break extension,
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        };
        extension
            .serve(move |command, _events| {
                let method = command["method"].as_str().unwrap_or_default().to_owned();
                l.lock().unwrap().push(method.clone());
                Ok(match method.as_str() {
                    "Target.createTarget" => json!({ "targetId": "T1" }),
                    "Target.attachToTarget" => json!({ "sessionId": "S1" }),
                    "Okyra.control" => {
                        let held = p.holds_for.load(Ordering::SeqCst);
                        if held == 0 {
                            json!({ "control": "agent" })
                        } else {
                            if held != usize::MAX {
                                p.holds_for.store(held - 1, Ordering::SeqCst);
                            }
                            json!({ "control": "human", "idle_ms": 500, "back_in_ms": 7500 })
                        }
                    }
                    "Input.dispatchMouseEvent" if p.refuses_input.load(Ordering::SeqCst) > 0 => {
                        return Err(json!({ "code": -32000, "message": "human_in_control: the person is using this tab, so okyra is paused there; wait, then try again" }));
                    }
                    "Runtime.evaluate" => json!({ "result": { "type": "undefined" } }),
                    "Page.createIsolatedWorld" => json!({ "executionContextId": 7 }),
                    _ => json!({}),
                })
            })
            .await;
    });

    let session = Session::new(SessionOptions {
        connect: Some(format!("extension:{port}")),
        ..SessionOptions::default()
    });
    let click = Action::click("10,20".to_owned());
    let snapshot = Action::Snapshot {
        interactive: false,
        max_lines: None,
    };

    // okyra has the tab: nothing is in the way, and a snapshot says nothing.
    session.run("p1", &click).await.unwrap();
    let outline = session.run("p1", &snapshot).await.unwrap();
    assert!(!outline.as_str().unwrap().contains("control human"));

    // The person holds it for two asks: the click waits, then goes.
    person.holds_for.store(2, Ordering::SeqCst);
    log.lock().unwrap().clear();
    session.run("p1", &click).await.unwrap();
    let seen = methods(&log);
    let first_input = seen
        .iter()
        .position(|m| m == "Input.dispatchMouseEvent")
        .unwrap();
    let asked = seen[..first_input]
        .iter()
        .filter(|m| *m == "Okyra.control")
        .count();
    assert_eq!(asked, 3, "{seen:?}");

    // The person keeps it: a read works and says so, an action gives up.
    person.holds_for.store(usize::MAX, Ordering::SeqCst);
    let outline = session.run("p1", &snapshot).await.unwrap();
    assert!(
        outline.as_str().unwrap().starts_with("control human:"),
        "{outline}"
    );
    log.lock().unwrap().clear();
    let started = std::time::Instant::now();
    let err = session.run("p1", &click).await.unwrap_err();
    assert!(matches!(err, Error::HumanInControl(_)), "{err}");
    assert!(err.to_string().starts_with("human_in_control:"), "{err}");
    assert!(started.elapsed() >= Duration::from_millis(600));
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(!methods(&log).iter().any(|m| m.starts_with("Input.")));

    // The person took the tab after okyra looked: the extension refuses the
    // input, and the error is the same one, not a CDP failure.
    person.holds_for.store(0, Ordering::SeqCst);
    person.refuses_input.store(1, Ordering::SeqCst);
    let err = session.run("p1", &click).await.unwrap_err();
    assert!(matches!(err, Error::HumanInControl(_)), "{err}");
    assert!(err.to_string().contains("took the tab"), "{err}");

    // Reads never wait for the person.
    person.holds_for.store(usize::MAX, Ordering::SeqCst);
    let started = std::time::Instant::now();
    let read = Action::Evaluate {
        expression: "document.title".into(),
    };
    assert_eq!(session.run("p1", &read).await.unwrap(), Value::Null);
    assert!(started.elapsed() < Duration::from_millis(500));

    let _ = std::fs::remove_dir_all(&config);
}
