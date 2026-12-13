use okyra_engine::{Action, Plan, Session, SessionOptions, cdp::find_chromium};
use serde_json::{Value, json};

fn fixture() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hover.html");
    format!("file://{}", path.display())
}

async fn hover(session: &Session, target: &str) -> Value {
    let action = Action::Hover {
        target: target.into(),
    };
    session.run("p1", &action).await.unwrap()
}

fn plan(steps: Value) -> Plan {
    serde_json::from_value(json!({ "steps": steps })).unwrap()
}

#[tokio::test]
async fn hover_returns_what_appeared() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = &Session::new(SessionOptions::default());
    let goto = Action::goto(fixture());
    s.run("p1", &goto).await.unwrap();
    // Past the 1.5 s after load in which any short timer counts, so only
    // the hover itself makes settle wait for the tooltip's timer.
    let idle = Action::Wait {
        ms: Some(1600),
        quiet_ms: None,
        timeout_ms: None,
    };
    s.run("p1", &idle).await.unwrap();

    // A tooltip drawn by script 300 ms after the mouse enters.
    assert_eq!(hover(s, "circle.dot").await, "Lisbon: 24 °C");
    // The next point replaces the text of the same tooltip.
    assert_eq!(hover(s, "circle.dot:nth-of-type(3)").await, "Faro: 27 °C");
    // A tooltip shown by CSS :hover alone, with no script.
    assert_eq!(
        hover(s, ".help").await,
        "Feels like adds wind and humidity."
    );
    // The description a screen reader would read, and a title attribute.
    assert_eq!(
        hover(s, "button \"Refresh\"").await,
        "Fetches readings from all stations."
    );
    assert_eq!(hover(s, "#uv").await, "Ultraviolet index");
    // Nothing appears: null, not the page.
    assert_eq!(hover(s, "#plain").await, Value::Null);

    let missing = Action::Hover {
        target: "#nope".into(),
    };
    let err = s.run("p1", &missing).await.unwrap_err();
    assert_eq!(err.to_string(), "no element matches #nope");
}

#[tokio::test]
async fn each_hovers_and_clicks_every_point() {
    if find_chromium().is_none() {
        return;
    }
    let s = Session::new(SessionOptions::default());
    // The click that opens each item leaves the mouse on it, so the hover
    // must still show the tooltip.
    let every = plan(json!([
        { "action": "goto", "url": fixture() },
        {
            "action": "each",
            "target": "circle.dot",
            "open": "click",
            "name": "points",
            "steps": [
                { "action": "hover", "target": "@item", "name": "tip" },
                { "action": "text", "target": "#note", "name": "forecast" },
            ],
        },
    ]));
    let result = serde_json::to_value(s.run_plan(&every, "p1").await).unwrap();
    assert_eq!(result["ok"], true, "{result:#}");
    let points = result["results"]["points"].as_array().unwrap();
    // A point has no text, so its record has no empty item field.
    assert!(points[0].get("item").is_none(), "{result:#}");
    let read: Vec<(&str, &str)> = points
        .iter()
        .map(|p| (p["tip"].as_str().unwrap(), p["forecast"].as_str().unwrap()))
        .collect();
    assert_eq!(
        read,
        [
            ("Lisbon: 24 °C", "Lisbon forecast: Sunny"),
            ("Porto: 19 °C", "Porto forecast: Showers"),
            ("Faro: 27 °C", "Faro forecast: Clear"),
        ]
    );
}

#[tokio::test]
async fn repeat_hovers_on_every_page() {
    if find_chromium().is_none() {
        return;
    }
    let s = Session::new(SessionOptions::default());
    let weeks = plan(json!([
        { "action": "goto", "url": fixture() },
        {
            "action": "repeat",
            "steps": [{ "action": "hover", "target": "circle.dot", "name": "lisbon" }],
            "next": "#next",
        },
    ]));
    let result = serde_json::to_value(s.run_plan(&weeks, "p1").await).unwrap();
    assert_eq!(result["ok"], true, "{result:#}");
    assert_eq!(
        result["results"]["lisbon"],
        json!(["Lisbon: 24 °C", "Lisbon: 22 °C", "Lisbon: 21 °C"])
    );
}
