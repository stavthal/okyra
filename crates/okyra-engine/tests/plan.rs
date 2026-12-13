use okyra_engine::{Plan, Session, SessionOptions, cdp::find_chromium};
use serde_json::{Value, json};

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    format!("file://{}", path.display())
}

fn plan(steps: Value) -> Plan {
    serde_json::from_value(json!({ "steps": steps })).unwrap()
}

#[tokio::test]
async fn login_and_extract_in_one_call() {
    if find_chromium().is_none() {
        eprintln!("skipped: no Chromium found, set OKYRA_CHROME");
        return;
    }
    let s = Session::new(SessionOptions::default());
    let login = plan(json!([
        { "action": "goto", "url": fixture("login.html") },
        { "action": "type", "target": "#user", "text": "ana@example.com" },
        { "action": "type", "target": "#pass", "text": "hunter2" },
        { "action": "click", "target": "#login" },
        { "action": "text", "target": "#hello", "name": "greeting" },
        { "action": "text", "target": ".balance", "name": "balance" },
        // Agents write `script` as often as `expression`.
        { "action": "evaluate", "script": "document.title", "name": "title" },
    ]));

    let result = serde_json::to_value(s.run_plan(&login, "p1").await).unwrap();
    assert_eq!(result["ok"], true, "{result:#}");
    assert_eq!(result["steps_run"], 7);
    assert_eq!(result["results"]["title"], "Dashboard");
    assert_eq!(result["results"]["greeting"], "Welcome ana@example.com");
    assert_eq!(result["results"]["balance"], "€1,240");
    // The last step is named, so its result is not repeated as `last`.
    assert!(result.get("last").is_none(), "{result:#}");
    assert!(result.get("failed").is_none());
}

#[tokio::test]
async fn failure_stops_and_reports_the_page() {
    if find_chromium().is_none() {
        return;
    }
    let s = Session::new(SessionOptions::default());
    let broken = plan(json!([
        { "action": "goto", "url": fixture("login.html") },
        { "action": "click", "target": "#cookie-banner", "optional": true },
        { "action": "click", "target": "#sign-in" },
        { "action": "text", "target": "body", "name": "never" },
    ]));

    let result = serde_json::to_value(s.run_plan(&broken, "p1").await).unwrap();
    assert_eq!(result["ok"], false);
    assert_eq!(result["steps_run"], 3);
    assert_eq!(result["skipped"][0]["index"], 1);
    assert_eq!(result["failed"]["index"], 2);
    assert_eq!(result["failed"]["error"], "no element matches #sign-in");
    assert!(result["results"].get("never").is_none());

    // The caller sees the real button and its ref without another call.
    let snapshot = result["snapshot"].as_str().unwrap();
    assert!(snapshot.contains("button \"Log in\" @e"), "{snapshot}");
    assert!(snapshot.contains("textbox \"Password\" @e"), "{snapshot}");
}

#[tokio::test]
async fn repeat_reads_every_page_and_stops_on_the_last() {
    if find_chromium().is_none() {
        return;
    }
    let s = Session::new(SessionOptions::default());
    let paging = plan(json!([
        { "action": "goto", "url": fixture("table.html") },
        {
            "action": "repeat",
            "steps": [{ "action": "extract", "target": "#rows tr", "name": "rows" }],
            "next": "button \"Next\"",
        },
        { "action": "text", "target": "#page", "name": "page" },
    ]));

    let result = serde_json::to_value(s.run_plan(&paging, "p1").await).unwrap();
    assert_eq!(result["ok"], true, "{result:#}");
    // Every page's rows in one array, read after each delayed render.
    let rows = result["results"]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 23, "{result:#}");
    assert_eq!(rows[0], json!(["item 1", "10"]));
    assert_eq!(rows[22], json!(["item 23", "32"]));
    assert_eq!(result["results"]["page"], "Page 3 of 3");
    assert_eq!(result["skipped"], Value::Null);

    // "Load more" until the button goes, then one read of the whole list.
    let more = plan(json!([
        { "action": "repeat", "next": "#load", "max": 10, "name": "loading" },
        { "action": "extract", "target": "#more", "name": "entries" },
    ]));
    let result = serde_json::to_value(s.run_plan(&more, "p1").await).unwrap();
    assert_eq!(result["ok"], true, "{result:#}");
    assert_eq!(
        result["results"]["loading"]["stopped"],
        "next disabled or gone"
    );
    let entries = result["results"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 12, "{result:#}");
    assert_eq!(entries[11], "entry 12");
}

#[tokio::test]
async fn repeat_stops_on_until_unchanged_or_max() {
    if find_chromium().is_none() {
        return;
    }
    let s = Session::new(SessionOptions::default());
    let stops = plan(json!([
        { "action": "goto", "url": fixture("table.html") },
        // Already true before the first run: the steps never run.
        { "action": "repeat", "until": { "disabled": "#prev" }, "name": "until",
          "steps": [{ "action": "click", "target": "#next" }] },
        // Scrolling a page that loads nothing changes no text.
        { "action": "repeat", "name": "unchanged", "steps": [{ "action": "scroll", "dy": 50 }] },
        { "action": "repeat", "name": "max", "max": 2,
          "steps": [{ "action": "click", "target": "#load" }] },
    ]));
    let result = serde_json::to_value(s.run_plan(&stops, "p1").await).unwrap();
    assert_eq!(result["ok"], true, "{result:#}");
    assert_eq!(
        result["results"]["until"],
        json!({ "runs": 0, "stopped": "until disabled" })
    );
    assert_eq!(
        result["results"]["unchanged"],
        json!({ "runs": 1, "stopped": "unchanged" })
    );
    assert_eq!(
        result["results"]["max"],
        json!({ "runs": 2, "stopped": "max" })
    );
}

#[tokio::test]
async fn repeat_failures_name_the_run_and_repeat_needs_a_plan() {
    if find_chromium().is_none() {
        return;
    }
    let s = Session::new(SessionOptions::default());
    let broken = plan(json!([
        { "action": "goto", "url": fixture("table.html") },
        { "action": "repeat", "steps": [
            { "action": "click", "target": "#missing", "optional": true },
            { "action": "click", "target": "#next" },
            { "action": "text", "target": "#nowhere" },
        ] },
    ]));
    let result = serde_json::to_value(s.run_plan(&broken, "p1").await).unwrap();
    assert_eq!(result["ok"], false);
    assert_eq!(result["failed"]["index"], 1);
    assert_eq!(
        result["failed"]["error"],
        "repeat run 1, step 2: no element matches #nowhere"
    );
    assert_eq!(
        result["skipped"][0]["error"],
        "repeat run 1, step 0: no element matches #missing"
    );

    let alone: okyra_engine::Action =
        serde_json::from_value(json!({ "action": "repeat", "steps": [] })).unwrap();
    let err = s.run("p1", &alone).await.unwrap_err();
    assert_eq!(err.to_string(), "repeat only works as a step of a plan");
}

#[tokio::test]
async fn each_follows_links_and_keeps_the_list() {
    if find_chromium().is_none() {
        return;
    }
    let s = Session::new(SessionOptions::default());
    let visit = plan(json!([
        { "action": "goto", "url": fixture("people.html") },
        { "action": "click", "target": "#search" },
        // One list: its links are the items, read after each delayed render.
        { "action": "each", "target": "#results", "name": "people",
          "steps": [{ "action": "text", "target": "#office", "name": "office" }] },
        // Links opened in a page of their own, so the results are still here.
        { "action": "extract", "target": "#results", "name": "list" },
    ]));
    let result = serde_json::to_value(s.run_plan(&visit, "p1").await).unwrap();
    assert_eq!(result["ok"], true, "{result:#}");
    let people = result["results"]["people"].as_array().unwrap();
    assert_eq!(people.len(), 5, "{result:#}");
    assert_eq!(people[0]["item"], "Ana Silva");
    assert_eq!(people[0]["office"], "Athens");
    assert_eq!(people[4]["item"], "Eli Moss");
    assert_eq!(people[4]["office"], "Madrid");
    assert!(
        people[2]["url"]
            .as_str()
            .unwrap()
            .ends_with("person.html?id=2")
    );
    assert_eq!(result["results"]["list"].as_array().unwrap().len(), 5);
    // The page used for the visits is closed again.
    assert_eq!(s.page_labels().await, vec!["p1"]);
}

#[tokio::test]
async fn each_stops_at_max_or_until() {
    if find_chromium().is_none() {
        return;
    }
    let s = Session::new(SessionOptions::default());
    let visit = plan(json!([
        { "action": "goto", "url": fixture("people.html") },
        { "action": "click", "target": "#search" },
        { "action": "each", "target": "#results a", "max": 2, "name": "first",
          "steps": [{ "action": "text", "target": "#office", "name": "office" }] },
        // A bare role means every element with that role.
        { "action": "each", "target": "link", "until": { "text": "Lisbon" }, "name": "found",
          "steps": [{ "action": "text", "target": "#office", "name": "office" }] },
    ]));
    let result = serde_json::to_value(s.run_plan(&visit, "p1").await).unwrap();
    assert_eq!(result["ok"], true, "{result:#}");
    let first = result["results"]["first"].as_array().unwrap();
    assert_eq!(first.len(), 3, "{result:#}");
    assert_eq!(first[1]["office"], "Berlin");
    assert_eq!(first[2], "… 3 more items, raise max to visit them");
    let found = result["results"]["found"].as_array().unwrap();
    assert_eq!(found.len(), 3, "{result:#}");
    assert_eq!(found[2]["item"], "Chen Wu");
    assert_eq!(found[2]["office"], "Lisbon");
}

#[tokio::test]
async fn each_clicks_rows_in_place_and_goes_back() {
    if find_chromium().is_none() {
        return;
    }
    let s = Session::new(SessionOptions::default());
    let visit = plan(json!([
        { "action": "goto", "url": fixture("people.html") },
        // Buttons are not links, so each is clicked; the panel is closed after.
        { "action": "each", "target": "#grid button", "back": "button \"Close\"", "name": "panel",
          "steps": [{ "action": "text", "target": "#panel .office", "name": "office" }] },
        // Links clicked in place: the browser's Back returns to the list.
        { "action": "each", "target": "#static", "open": "click", "name": "static",
          "steps": [{ "action": "text", "target": "#office", "name": "office" }] },
        { "action": "evaluate", "expression": "location.pathname.endsWith('people.html')", "name": "home" },
    ]));
    let result = serde_json::to_value(s.run_plan(&visit, "p1").await).unwrap();
    assert_eq!(result["ok"], true, "{result:#}");
    let panel = result["results"]["panel"].as_array().unwrap();
    assert_eq!(panel.len(), 3, "{result:#}");
    assert_eq!(panel[0]["item"], "Ana Silva Open");
    assert_eq!(panel[0]["office"], "Athens");
    assert_eq!(panel[2]["office"], "Lisbon");
    assert!(panel[0].get("url").is_none());
    let links = result["results"]["static"].as_array().unwrap();
    assert_eq!(links.len(), 2, "{result:#}");
    assert_eq!(links[0]["item"], "Chen Wu");
    assert_eq!(links[0]["office"], "Dublin");
    assert_eq!(links[1]["office"], "Madrid");
    assert_eq!(result["results"]["home"], true);
}

#[tokio::test]
async fn each_errors_say_which_item_and_what_to_do() {
    if find_chromium().is_none() {
        return;
    }
    let s = Session::new(SessionOptions::default());
    let setup = plan(json!([
        { "action": "goto", "url": fixture("people.html") },
        { "action": "click", "target": "#search" },
    ]));
    assert_eq!(
        serde_json::to_value(s.run_plan(&setup, "p1").await).unwrap()["ok"],
        true
    );

    let run = |steps: Value| {
        let s = &s;
        async move { serde_json::to_value(s.run_plan(&plan(steps), "p1").await).unwrap() }
    };

    // A step that fails on an item names the item; earlier items are kept,
    // and the snapshot shows the page where it failed.
    let result = run(
        json!([{ "action": "each", "target": "#results a", "name": "people", "steps": [
        { "action": "text", "target": "#office", "name": "office" },
        { "action": "text", "target": "#nickname", "optional": true },
        { "action": "click", "target": "text \"Berlin\"" },
        { "action": "text", "target": "#missing" },
    ] }]),
    )
    .await;
    assert_eq!(result["ok"], false);
    assert_eq!(result["failed"]["index"], 0);
    assert_eq!(
        result["failed"]["error"],
        "each item 1 (\"Ana Silva\"), step 2: no element matches text \"Berlin\""
    );
    assert_eq!(
        result["skipped"][0]["error"],
        "each item 1 (\"Ana Silva\"), step 1: no element matches #nickname"
    );
    assert_eq!(result["results"]["people"][0]["office"], "Athens");
    assert!(
        result["snapshot"]
            .as_str()
            .unwrap()
            .contains("person.html?id=0"),
        "{result:#}"
    );
    assert_eq!(s.page_labels().await, vec!["p1"]);

    let result = run(json!([{ "action": "each", "target": "#results a", "steps": [] }])).await;
    assert_eq!(
        result["failed"]["error"],
        "each: give steps to run on each item, such as a named text or extract"
    );

    let result = run(
        json!([{ "action": "each", "target": "#grid button", "open": "page",
        "steps": [{ "action": "text", "target": "#office" }] }]),
    )
    .await;
    assert_eq!(
        result["failed"]["error"],
        "each: item 1 (\"Ana Silva Open\") is not a link to follow; use open \"click\""
    );

    // Clicking script rendered links in place loses the list on Back.
    let result = run(
        json!([{ "action": "each", "target": "#results a", "open": "click",
        "steps": [{ "action": "text", "target": "#office" }] }]),
    )
    .await;
    assert_eq!(
        result["failed"]["error"],
        "each item 2 (\"Bo Berg\"), opening it: each: the list changed after the last item and \
         has 0 items now; for links use open \"page\", for a panel give back"
    );

    let alone: okyra_engine::Action =
        serde_json::from_value(json!({ "action": "each", "target": "a", "steps": [] })).unwrap();
    let err = s.run("p1", &alone).await.unwrap_err();
    assert_eq!(err.to_string(), "each only works as a step of a plan");
}
