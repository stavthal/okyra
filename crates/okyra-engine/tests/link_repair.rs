//! The session finds a dead browser link and makes a new one on its own.
//! Runs against a fake browser on a private port, never a real one.

use std::time::Duration;

use okyra_engine::cdp::fake_browser::{FakeBrowser, Fault};
use okyra_engine::{Action, Error, Link, Session, SessionOptions};
use serde_json::json;

fn session(fake: &FakeBrowser, call_timeout: Duration) -> Session {
    Session::new(SessionOptions {
        connect: Some(fake.url()),
        call_timeout: Some(call_timeout),
        ..SessionOptions::default()
    })
}

/// A read, so a link repair may run it again.
fn eval() -> Action {
    Action::Text {
        target: "title".to_owned(),
    }
}

/// A script may already have changed the page, so it is never run twice.
fn script() -> Action {
    Action::Evaluate {
        expression: "document.title".to_owned(),
    }
}

/// Waits until the session sees the socket as gone.
async fn until_dead(session: &Session) {
    for _ in 0..100 {
        if session.health().await == Link::Dead {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the link never showed as dead");
}

#[tokio::test]
async fn a_socket_that_closes_mid_call_is_reattached_and_the_call_retried() {
    let fake = FakeBrowser::start().await;
    let session = session(&fake, Duration::from_secs(5));
    assert_eq!(session.run("p1", &eval()).await.unwrap(), json!("ok"));
    assert_eq!(fake.sockets(), 1);

    fake.fault_on("Runtime.evaluate", Fault::Drop);
    assert_eq!(session.run("p1", &eval()).await.unwrap(), json!("ok"));
    assert_eq!(fake.sockets(), 2, "one new socket for the repair");
    assert_eq!(session.repairs(), 1);
    // The tab survived, so the page took it back instead of opening another.
    assert_eq!(session.page_labels().await, ["p1"]);
    assert!(matches!(session.health().await, Link::Ok(_)));
}

#[tokio::test]
async fn a_half_open_socket_times_out_then_is_reattached() {
    let fake = FakeBrowser::start().await;
    let session = session(&fake, Duration::from_millis(300));
    session.run("p1", &eval()).await.unwrap();

    // The socket stays open but nothing answers: a laptop that slept.
    fake.fault_on("Runtime.evaluate", Fault::Stall);
    let started = std::time::Instant::now();
    assert_eq!(session.run("p1", &eval()).await.unwrap(), json!("ok"));
    assert!(started.elapsed() < Duration::from_secs(10), "no hang");
    assert_eq!(fake.sockets(), 2);
    assert_eq!(session.repairs(), 1);
}

#[tokio::test]
async fn a_slow_call_on_a_live_link_fails_fast_and_is_not_retried() {
    let fake = FakeBrowser::start().await;
    let session = session(&fake, Duration::from_millis(300));
    session.run("p1", &eval()).await.unwrap();

    fake.fault_on("Runtime.evaluate", Fault::Ignore);
    let err = session.run("p1", &eval()).await.unwrap_err();
    assert!(
        matches!(
            err,
            Error::Cdp(okyra_engine::cdp::Error::CallTimeout { .. })
        ),
        "{err}"
    );
    assert!(err.to_string().contains("Runtime.evaluate"), "{err}");
    assert_eq!(fake.sockets(), 1, "the link still works, so no reattach");
    assert_eq!(session.repairs(), 0);
    assert_eq!(session.run("p1", &eval()).await.unwrap(), json!("ok"));
}

#[tokio::test]
async fn health_says_dead_once_the_socket_is_gone_and_the_next_call_repairs() {
    let fake = FakeBrowser::start().await;
    let session = session(&fake, Duration::from_secs(5));
    assert_eq!(session.health().await, Link::Idle, "no browser yet");
    session.run("p1", &eval()).await.unwrap();
    assert!(matches!(session.health().await, Link::Ok(_)));

    fake.drop_sockets();
    until_dead(&session).await;

    assert_eq!(session.run("p1", &eval()).await.unwrap(), json!("ok"));
    assert!(matches!(session.health().await, Link::Ok(_)));
    assert_eq!(session.repairs(), 1);
}

#[tokio::test]
async fn a_tab_lost_with_the_link_says_to_reopen_it() {
    let fake = FakeBrowser::start().await;
    let session = session(&fake, Duration::from_secs(5));
    session.run("p1", &eval()).await.unwrap();

    // The browser restarted: the socket and every tab are gone.
    fake.close_tabs();
    fake.drop_sockets();
    until_dead(&session).await;

    let err = session.run("p1", &eval()).await.unwrap_err();
    assert!(
        matches!(err, Error::TabLost(ref label) if label == "p1"),
        "{err}"
    );
    assert!(err.to_string().contains("goto"), "{err}");
    // The page has its new tab now, so the next call just works.
    assert_eq!(session.run("p1", &eval()).await.unwrap(), json!("ok"));
}

#[tokio::test]
async fn an_action_that_may_have_taken_effect_is_not_repeated_after_a_repair() {
    let fake = FakeBrowser::start().await;
    let session = session(&fake, Duration::from_secs(5));
    session.run("p1", &script()).await.unwrap();

    // The link dies under a script, as it could under a Submit click.
    fake.fault_on("Runtime.evaluate", Fault::Drop);
    let err = session.run("p1", &script()).await.unwrap_err();
    assert!(matches!(err, Error::NotRepeated("evaluate")), "{err}");
    // The link is already repaired, so the next call works at once.
    assert_eq!(session.repairs(), 1);
    assert_eq!(session.run("p1", &script()).await.unwrap(), json!("ok"));
}

/// A tab okyra opens but cannot ready is closed again, so no blank tab is
/// left in the person's browser, and no empty group with it.
#[tokio::test]
async fn a_tab_that_fails_to_open_is_closed_again() {
    let fake = FakeBrowser::start().await;
    let session = session(&fake, Duration::from_secs(5));
    fake.fault_on("Page.enable", Fault::Fail);
    assert!(session.run("p1", &eval()).await.is_err());
    assert_eq!(fake.tabs(), Vec::<String>::new(), "no tab left behind");
}

/// A tab the person closed already counts as closed, so closing every page
/// still succeeds and forgets it.
#[tokio::test]
async fn closing_a_tab_the_person_closed_already_succeeds() {
    let fake = FakeBrowser::start().await;
    let session = session(&fake, Duration::from_secs(5));
    session.run("p1", &eval()).await.unwrap();
    fake.close_tabs();
    assert_eq!(session.close_all().await.unwrap(), vec!["p1".to_owned()]);
    assert!(
        session.close_all().await.unwrap().is_empty(),
        "p1 is forgotten"
    );
}
