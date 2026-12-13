use okyra_engine::{Action, Session, SessionOptions, cdp::find_chromium};
use serde_json::Value;

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    format!("file://{}", path.display())
}

async fn run(session: &Session, action: Action) -> Value {
    session.run("p1", &action).await.unwrap()
}

async fn eval(session: &Session, expression: &str) -> Value {
    run(
        session,
        Action::Evaluate {
            expression: expression.into(),
        },
    )
    .await
}

fn viewport(width: Option<u32>, height: Option<u32>, mobile: bool, dark: bool) -> Action {
    Action::Viewport {
        width,
        height,
        mobile,
        dark,
    }
}

fn shot(full: bool, target: Option<&str>) -> Action {
    Action::Screenshot {
        path: None,
        annotate: false,
        full,
        target: target.map(str::to_owned),
    }
}

/// Width and height of the PNG a screenshot saved.
fn png_size(shot: &Value) -> (u32, u32) {
    let bytes = std::fs::read(shot["path"].as_str().unwrap()).unwrap();
    let be = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    (be(16), be(20))
}

#[tokio::test]
async fn a_phone_in_dark_mode_lasts_across_navigations_until_reset() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    run(s, Action::goto(fixture("viewport.html"))).await;
    let normal = eval(
        s,
        "[innerWidth, navigator.userAgent, matchMedia('(prefers-color-scheme: dark)').matches]",
    )
    .await;
    assert!(normal[0].as_u64().unwrap() > 480, "{normal}");

    let set = run(s, viewport(Some(390), Some(844), true, true)).await;
    assert_eq!(set["width"], 390, "{set}");
    assert_eq!(set["height"], 844, "{set}");
    assert_eq!(set["dark"], true, "{set}");
    assert_eq!(set["touch"], true, "{set}");
    assert!(set["until"].is_string(), "{set}");

    // A new load keeps all of it.
    run(s, Action::goto(fixture("viewport.html"))).await;
    let page = eval(
        s,
        "[innerWidth, matchMedia('(prefers-color-scheme: dark)').matches, \
          navigator.maxTouchPoints, navigator.userAgent, \
          getComputedStyle(document.body).backgroundColor]",
    )
    .await;
    assert_eq!(page[0], 390, "{page}");
    assert_eq!(page[1], true, "{page}");
    assert!(page[2].as_u64().unwrap() > 0, "{page}");
    let agent = page[3].as_str().unwrap();
    assert!(
        agent.contains("Mobile") && !agent.contains("Headless"),
        "{agent}"
    );
    assert_eq!(page[4], "rgb(0, 0, 0)", "{page}");
    let narrow = run(
        s,
        Action::Text {
            target: "#narrow".into(),
        },
    )
    .await;
    assert_eq!(narrow, "Narrow screen");

    // Screenshots stay one image pixel per CSS pixel.
    assert_eq!(png_size(&run(s, shot(false, None)).await), (390, 844));
    // A full shot is as wide, and leaves the phone size on.
    assert_eq!(png_size(&run(s, shot(true, None)).await).0, 390);
    assert_eq!(eval(s, "innerWidth").await, 390);

    // A size alone is a desktop window: no touch, and the system's colours.
    let desktop = run(s, viewport(Some(1000), Some(700), false, false)).await;
    assert_eq!(desktop["width"], 1000, "{desktop}");
    assert_eq!(desktop["touch"], false, "{desktop}");
    assert_eq!(desktop["dark"], normal[2], "{desktop}");

    // No size and no flags put the page back as it was.
    let reset = run(s, viewport(None, None, false, false)).await;
    assert!(reset.get("until").is_none(), "{reset}");
    let after = eval(
        s,
        "[innerWidth, navigator.userAgent, navigator.maxTouchPoints]",
    )
    .await;
    assert_eq!(after[0], normal[0], "{after}");
    assert_eq!(after[1], normal[1], "{after}");
    assert_eq!(after[2], 0, "{after}");

    // An element taller than the viewport comes out whole, and the page
    // keeps its scrollbar.
    let layout = "[document.documentElement.clientWidth, innerWidth]";
    let before = eval(s, layout).await;
    assert_eq!(png_size(&run(s, shot(false, Some("#tall"))).await).1, 3000);
    assert_eq!(eval(s, layout).await, before);

    // Half a size is a mistake, not a reset.
    let half = s.run("p1", &viewport(Some(390), None, false, false)).await;
    assert!(half.unwrap_err().to_string().contains("width and height"));
}

#[tokio::test]
async fn full_and_element_shots_keep_css_pixels_and_say_where_they_start() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    run(s, Action::goto(fixture("vision.html"))).await;
    run(
        s,
        Action::Scroll {
            target: None,
            dx: 0.0,
            dy: 50.0,
        },
    )
    .await;

    // The whole page, from its top left corner, without the scrollbar.
    let layout = "[document.documentElement.clientWidth, innerWidth, innerHeight, scrollY]";
    let before = eval(s, layout).await;
    let full = run(s, shot(true, None)).await;
    // The page looks as it did, scrollbar and all.
    assert_eq!(eval(s, layout).await, before);
    let size = eval(
        s,
        "[document.documentElement.clientWidth, document.documentElement.scrollHeight]",
    )
    .await;
    let (w, h) = png_size(&full);
    assert_eq!(
        (w as u64, h as u64),
        (size[0].as_u64().unwrap(), size[1].as_u64().unwrap())
    );
    assert_eq!(full["origin"]["y"], -50.0, "{full}");

    // One element: its own size, and its corner as origin.
    let go = run(s, shot(false, Some("button \"Go\""))).await;
    assert_eq!(png_size(&go), (120, 40));
    assert_eq!(go["origin"]["x"], 100.0, "{go}");
    assert_eq!(go["origin"]["y"], 50.0, "{go}");
    // Origin plus a point on the image is a target.
    let (x, y) = (
        go["origin"]["x"].as_f64().unwrap() + 60.0,
        go["origin"]["y"].as_f64().unwrap() + 20.0,
    );
    run(s, Action::click(format!("{x},{y}"))).await;
    assert_eq!(
        eval(s, "document.getElementById('go').dataset.clicks").await,
        "1"
    );

    // A point target captures the element under it.
    let canvas = run(s, shot(false, Some("450,150"))).await;
    assert_eq!(png_size(&canvas), (200, 200));

    // An element below the fold comes into view first.
    let below = run(s, shot(false, Some("#below"))).await;
    let y = below["origin"]["y"].as_f64().unwrap();
    let inner = eval(s, "innerHeight").await.as_f64().unwrap();
    assert!((0.0..inner).contains(&y), "{below}");

    let both = s
        .run(
            "p1",
            &Action::Screenshot {
                path: None,
                annotate: true,
                full: true,
                target: None,
            },
        )
        .await;
    assert!(both.unwrap_err().to_string().contains("annotate"));
}
