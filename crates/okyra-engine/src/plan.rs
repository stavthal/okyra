use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::page::EachItem;
use crate::{Action, EachOpen, Error, Result, Session, Until};

/// Lines of interactive snapshot attached when a step fails.
const FAILURE_SNAPSHOT_LINES: usize = 80;
/// Runs of a `repeat` without `max`, and the most any `repeat` may ask for.
const REPEAT_DEFAULT: usize = 20;
const REPEAT_LIMIT: usize = 100;
/// Items an `each` visits without `max`, and the most any `each` may ask for.
const EACH_DEFAULT: usize = 20;
const EACH_LIMIT: usize = 100;

/// Many actions run in one call: one model turn instead of one per step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    /// Page for steps that do not name one.
    #[serde(default)]
    pub page: Option<String>,
    /// Tab group for every tab the plan opens or uses; see `Session::in_group`.
    #[serde(default)]
    pub group: Option<String>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    #[serde(default)]
    pub page: Option<String>,
    /// Keeps this step's result in the plan result under this name.
    #[serde(default)]
    pub name: Option<String>,
    /// A failure is recorded and the plan goes on.
    #[serde(default)]
    pub optional: bool,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Debug, Serialize)]
pub struct PlanResult {
    pub ok: bool,
    pub steps_run: usize,
    /// Named step results. Unnamed ones are dropped to save tokens. Inside a
    /// `repeat`, a name collects one result per run; when every result is an
    /// array (as `extract` gives), they are joined into one array.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub results: BTreeMap<String, Value>,
    /// Result of the last step that ran when it has no name. A named one is
    /// in `results` already, so it is not sent twice.
    #[serde(skip_serializing_if = "Value::is_null")]
    pub last: Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<StepFailure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<StepFailure>,
    /// Interactive snapshot of the page where the plan stopped, so the
    /// caller can pick a fix without another round trip.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct StepFailure {
    pub index: usize,
    pub action: Action,
    pub error: String,
}

impl Session {
    pub async fn run_plan(&self, plan: &Plan, default_page: &str) -> PlanResult {
        match &plan.group {
            Some(group) => {
                let steps = self.run_steps(plan, default_page);
                self.in_group(Some(group.clone()), steps).await
            }
            None => self.run_steps(plan, default_page).await,
        }
    }

    async fn run_steps(&self, plan: &Plan, default_page: &str) -> PlanResult {
        let plan_page = plan.page.as_deref().unwrap_or(default_page);
        let mut result = PlanResult {
            ok: true,
            steps_run: 0,
            results: BTreeMap::new(),
            last: Value::Null,
            skipped: Vec::new(),
            failed: None,
            snapshot: None,
        };

        for (index, step) in plan.steps.iter().enumerate() {
            let page = step.page.as_deref().unwrap_or(plan_page);
            result.steps_run = index + 1;
            match self.run_step(index, step, page, &mut result).await {
                Ok(value) => match &step.name {
                    Some(name) => {
                        result.results.insert(name.clone(), value);
                        result.last = Value::Null;
                    }
                    None => result.last = value,
                },
                Err(err) => {
                    let failure = StepFailure {
                        index,
                        action: step.action.clone(),
                        error: err.to_string(),
                    };
                    if step.optional {
                        result.skipped.push(failure);
                        continue;
                    }
                    result.ok = false;
                    result.failed = Some(failure);
                    // An `each` that failed on its own page leaves a snapshot
                    // of that page already. A gone tab has nothing to show.
                    if result.snapshot.is_none() && !matches!(err, Error::TabGone(_)) {
                        result.snapshot = self.failure_snapshot(page).await;
                    }
                    break;
                }
            }
        }
        result
    }

    /// Runs one step. `index` is the top level step it belongs to, for
    /// failures inside a `repeat`.
    async fn run_step(
        &self,
        index: usize,
        step: &Step,
        page: &str,
        result: &mut PlanResult,
    ) -> Result<Value> {
        match &step.action {
            Action::Repeat {
                steps,
                next,
                until,
                max,
            } => {
                let repeat = Repeat {
                    steps,
                    next: next.as_deref(),
                    until: until.as_ref(),
                    max: max.unwrap_or(REPEAT_DEFAULT).min(REPEAT_LIMIT),
                };
                Box::pin(self.repeat(index, repeat, page, result)).await
            }
            Action::Each {
                target,
                steps,
                open,
                back,
                until,
                max,
            } => {
                let each = Each {
                    target,
                    steps,
                    open: *open,
                    back: back.as_deref(),
                    until: until.as_ref(),
                    max: max.unwrap_or(EACH_DEFAULT).min(EACH_LIMIT),
                };
                Box::pin(self.each(index, step.name.as_deref(), each, page, result)).await
            }
            action => self.run(page, action).await,
        }
    }

    async fn repeat(
        &self,
        index: usize,
        repeat: Repeat<'_>,
        page: &str,
        result: &mut PlanResult,
    ) -> Result<Value> {
        let Repeat {
            steps,
            next,
            until,
            max,
        } = repeat;
        // `next` counts as finished when it is disabled, missing or hidden.
        let next_done = next.map(|target| Until {
            disabled: Some(target.to_owned()),
            ..Until::default()
        });
        let mut collected: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        let mut runs = 0;
        let stopped = loop {
            if let Some(until) = until
                && let Some(held) = self.page(page).await?.until_holds(until).await?
            {
                break format!("until {held}");
            }
            if runs == max {
                break "max".to_owned();
            }
            let before = self.page(page).await?.fingerprint().await?;
            for (number, step) in steps.iter().enumerate() {
                let step_page = step.page.as_deref().unwrap_or(page);
                match self.run_step(index, step, step_page, result).await {
                    Ok(value) => {
                        if let Some(name) = &step.name {
                            collected.entry(name.clone()).or_default().push(value);
                        }
                    }
                    Err(err) => {
                        let err = Error::InRepeat {
                            run: runs + 1,
                            step: number,
                            error: Box::new(err),
                        };
                        if !step.optional {
                            return Err(err);
                        }
                        result.skipped.push(StepFailure {
                            index,
                            action: step.action.clone(),
                            error: err.to_string(),
                        });
                    }
                }
            }
            runs += 1;
            if let (Some(target), Some(done)) = (next, &next_done) {
                if self.page(page).await?.until_holds(done).await?.is_some() {
                    break "next disabled or gone".to_owned();
                }
                let click = Action::click(target);
                self.run(page, &click)
                    .await
                    .map_err(|err| Error::InRepeat {
                        run: runs,
                        step: steps.len(),
                        error: Box::new(err),
                    })?;
            }
            if self.page(page).await?.fingerprint().await? == before {
                break "unchanged".to_owned();
            }
        };
        for (name, values) in collected {
            result.results.insert(name, join_runs(values));
        }
        Ok(serde_json::json!({ "runs": runs, "stopped": stopped }))
    }

    /// Visits every item, runs the steps on each, and returns one record per
    /// item. On a failure the records so far still reach the results under
    /// the step's name.
    async fn each(
        &self,
        index: usize,
        name: Option<&str>,
        each: Each<'_>,
        page: &str,
        result: &mut PlanResult,
    ) -> Result<Value> {
        if each.steps.is_empty() {
            return Err(Error::Each(
                "give steps to run on each item, such as a named text or extract".to_owned(),
            ));
        }
        let list = self.page(page).await?;
        let list_url = list.url().await?;
        let items = list.each_items(each.target).await?;
        let open = match each.open {
            EachOpen::Auto if items.iter().all(|item| item.href.is_some()) => EachOpen::Page,
            EachOpen::Auto => EachOpen::Click,
            open => open,
        };
        if open != EachOpen::Click
            && let Some((n, item)) = items.iter().enumerate().find(|(_, i)| i.href.is_none())
        {
            return Err(Error::Each(format!(
                "item {} ({:?}) is not a link to follow; use open \"click\"",
                n + 1,
                item.label
            )));
        }
        // Links open in a page of their own, so the list keeps its state.
        let worker = format!("{page}.each");
        let item_page = if open == EachOpen::Page {
            worker.as_str()
        } else {
            page
        };
        let visit = Visit {
            index,
            each: &each,
            open,
            list_page: page,
            list_url: &list_url,
            item_page,
        };
        let mut records = Vec::new();
        let visited = self.visit_items(&visit, &items, &mut records, result).await;

        match &visited {
            Ok(_) if open == EachOpen::Same => {
                self.run(page, &Action::goto(list_url.clone())).await?;
            }
            Err(_) if open == EachOpen::Page => {
                result.snapshot = self.failure_snapshot(&worker).await;
            }
            _ => {}
        }
        if open == EachOpen::Page {
            // The worker page may never have opened; nothing to close then.
            let _ = self.close(&worker).await;
        }
        match visited {
            Ok(stopped) => {
                if stopped.is_none() && items.len() > each.max {
                    records.push(json!(format!(
                        "… {} more items, raise max to visit them",
                        items.len() - each.max
                    )));
                }
                Ok(Value::Array(records))
            }
            Err(err) => {
                if let Some(name) = name {
                    result
                        .results
                        .insert(name.to_owned(), Value::Array(records));
                }
                Err(err)
            }
        }
    }

    /// The loop of `each`. Returns why it stopped early, if `until` held.
    async fn visit_items(
        &self,
        visit: &Visit<'_>,
        items: &[EachItem],
        records: &mut Vec<Value>,
        result: &mut PlanResult,
    ) -> Result<Option<String>> {
        let each = visit.each;
        for (n, item) in items.iter().enumerate().take(each.max) {
            let fail = |at: String, err: Error| Error::InEach {
                item: n + 1,
                label: item.label.clone(),
                at,
                error: Box::new(err),
            };
            self.open_item(visit, n, item)
                .await
                .map_err(|err| fail("opening it".to_owned(), err))?;

            let mut record = Map::new();
            // Items with no text (chart bars) leave it out to save tokens.
            if !item.label.is_empty() {
                record.insert("item".into(), json!(item.label));
            }
            if let Some(href) = &item.href {
                record.insert("url".into(), json!(href));
            }
            for (number, step) in each.steps.iter().enumerate() {
                let step_page = step.page.as_deref().unwrap_or(visit.item_page);
                match self.run_step(visit.index, step, step_page, result).await {
                    Ok(value) => {
                        if let Some(name) = &step.name {
                            record.insert(name.clone(), value);
                        }
                    }
                    Err(err) => {
                        let err = fail(format!("step {number}"), err);
                        if !step.optional {
                            records.push(Value::Object(record));
                            return Err(err);
                        }
                        result.skipped.push(StepFailure {
                            index: visit.index,
                            action: step.action.clone(),
                            error: err.to_string(),
                        });
                    }
                }
            }
            records.push(Value::Object(record));

            if let Some(until) = each.until
                && let Some(held) = self.page(visit.item_page).await?.until_holds(until).await?
            {
                return Ok(Some(format!("until {held}")));
            }
            if visit.open == EachOpen::Click {
                self.leave_item(visit)
                    .await
                    .map_err(|err| fail("going back".to_owned(), err))?;
            }
        }
        Ok(None)
    }

    async fn open_item(&self, visit: &Visit<'_>, n: usize, item: &EachItem) -> Result<()> {
        let goto = |url: &str| Action::goto(url);
        match (visit.open, &item.href) {
            (EachOpen::Click, _) => {
                // Going back can render the list again; find and mark its
                // items afresh so the click hits the right one.
                let list = self.page(visit.list_page).await?;
                if n > 0 {
                    let now = match list.each_items(visit.each.target).await {
                        Ok(now) => now.len(),
                        Err(Error::NotFound(_)) => 0,
                        Err(err) => return Err(err),
                    };
                    if now <= n {
                        return Err(Error::Each(format!(
                            "the list changed after the last item and has {now} items now; \
                             for links use open \"page\", for a panel give back"
                        )));
                    }
                }
                list.mark_item(n).await?;
                let click = Action::click("@item");
                self.run(visit.list_page, &click).await?;
            }
            (_, Some(href)) => {
                self.run(visit.item_page, &goto(href)).await?;
            }
            (_, None) => unreachable!("links were checked before the first visit"),
        }
        Ok(())
    }

    /// Back to the list after a clicked item: the `back` target, else the
    /// browser's Back when the click went to another address.
    async fn leave_item(&self, visit: &Visit<'_>) -> Result<()> {
        if let Some(back) = visit.each.back {
            let click = Action::click(back);
            self.run(visit.list_page, &click).await?;
            return Ok(());
        }
        let list = self.page(visit.list_page).await?;
        if list.url().await? != visit.list_url {
            list.back_to(visit.list_url).await?;
        }
        Ok(())
    }

    async fn failure_snapshot(&self, page: &str) -> Option<String> {
        let action = Action::Snapshot {
            interactive: true,
            max_lines: Some(FAILURE_SNAPSHOT_LINES),
        };
        let snapshot = self.run(page, &action).await.ok()?;
        snapshot.as_str().map(str::to_owned)
    }
}

/// A `repeat` step's settings, borrowed from its action.
struct Repeat<'a> {
    steps: &'a [Step],
    next: Option<&'a str>,
    until: Option<&'a Until>,
    max: usize,
}

/// An `each` step's settings, borrowed from its action.
struct Each<'a> {
    target: &'a str,
    steps: &'a [Step],
    open: EachOpen,
    back: Option<&'a str>,
    until: Option<&'a Until>,
    max: usize,
}

/// What one `each` run needs at every item, with `open` already resolved.
struct Visit<'a> {
    index: usize,
    each: &'a Each<'a>,
    open: EachOpen,
    list_page: &'a str,
    list_url: &'a str,
    /// Where the item's steps run: the worker page or the list page.
    item_page: &'a str,
}

/// One array when every run gave an array (rows from each page), else the
/// list of results per run.
fn join_runs(values: Vec<Value>) -> Value {
    if !values.iter().all(Value::is_array) {
        return Value::Array(values);
    }
    let mut joined = Vec::new();
    for value in values {
        if let Value::Array(items) = value {
            joined.extend(items);
        }
    }
    Value::Array(joined)
}
