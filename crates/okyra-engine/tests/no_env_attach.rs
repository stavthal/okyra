// Its own test binary, so setting the variable cannot reach other tests.
use okyra_engine::{Session, SessionOptions, cdp::find_chromium};

/// The library never reads OKYRA_CONNECT: only the CLI does. Otherwise
/// `cargo test` with the variable exported drives the user's own browser.
#[tokio::test]
async fn exported_connect_does_not_attach_the_library() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    // SAFETY: the only test in this binary, set before any thread reads it.
    unsafe { std::env::set_var("OKYRA_CONNECT", "/nonexistent/okyra-profile") };
    let session = Session::new(SessionOptions::default());
    // Attaching would fail on the missing folder; a started browser answers.
    session.version().await.unwrap();
    assert!(!session.browser().await.unwrap().is_attached());
}
