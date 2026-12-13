//! The state the worker thread keeps: one entry per app okyra has touched,
//! with the elements its last snapshot handed out as refs.

use std::collections::HashMap;

use std::time::{Duration, Instant};

use super::ax::{AxElement, is_trusted};
use super::{apps, input, observe};
use crate::policy;
use crate::settle::{self, Rule};
use crate::target::{self, Key, Target};
use crate::tree::{self, Limits};
use crate::{AppAction, Error};

#[derive(Default)]
pub(crate) struct State {
    apps: HashMap<i32, AppState>,
}

struct AppState {
    pid: i32,
    app: AxElement,
    /// Elements by ref number, from the last snapshot only. Older refs are
    /// dropped, so a stale ref fails instead of hitting a moved element.
    refs: HashMap<u32, AxElement>,
    next_ref: u32,
}

impl State {
    pub(crate) fn run(
        &mut self,
        app: &str,
        action: AppAction,
        allow: Option<&[String]>,
    ) -> Result<String, Error> {
        policy::ensure_on()?;
        if action == AppAction::Open {
            policy::check(app, "", allow)?;
        }
        if !is_trusted() {
            return Err(Error::NotTrusted);
        }
        if action == AppAction::Open {
            let opened = open(app)?;
            if let Ok(found) = apps::find(app) {
                policy::check(&found.name, &found.bundle_id, allow)?;
            }
            return Ok(opened);
        }
        let found = apps::find(app)?;
        policy::check(&found.name, &found.bundle_id, allow)?;
        let entry = match self.apps.entry(found.pid) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => e.insert(AppState {
                pid: found.pid,
                app: AxElement::open_app(found.pid)?,
                refs: HashMap::new(),
                next_ref: 1,
            }),
        };
        // Pids of apps that quit are not reused soon; dropping them keeps
        // the table small.
        let live: Vec<i32> = apps::running().iter().map(|a| a.pid).collect();
        let result = entry.run(action);
        self.apps.retain(|pid, _| live.contains(pid));
        result
    }
}

/// Starts the app, or brings it forward when it runs, and waits until its
/// window can be read.
fn open(app: &str) -> Result<String, Error> {
    let status = std::process::Command::new("/usr/bin/open")
        .args(["-a", app])
        .status()
        .map_err(|_| Error::AppNotFound(app.to_string()))?;
    if !status.success() {
        return Err(Error::AppNotFound(app.to_string()));
    }
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(10) {
        if let Ok(found) = apps::find(app) {
            let element = AxElement::open_app(found.pid)?;
            if element.element("AXFocusedWindow").ok().flatten().is_some()
                || element.element("AXMainWindow").ok().flatten().is_some()
            {
                return Ok(format!("opened {}", found.name));
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(format!("opened {app}; no window yet"))
}

impl AppState {
    fn run(&mut self, action: AppAction) -> Result<String, Error> {
        match action {
            AppAction::Snapshot {
                interactive,
                max_lines,
            } => {
                let window = self.window()?;
                let limits = Limits {
                    interactive,
                    max_lines: max_lines.unwrap_or(Limits::default().max_lines),
                    ..Limits::default()
                };
                let snap = tree::snapshot(window, &limits, &mut self.next_ref)?;
                let text = snap.text(&limits);
                self.refs = snap.refs.into_iter().collect();
                Ok(text)
            }
            AppAction::Click { target } => {
                let done = self.click(&Target::parse(&target)?)?;
                self.settled(done)
            }
            AppAction::Type { target, text } => {
                let done = self.type_into(&Target::parse(&target)?, &text)?;
                self.settled(done)
            }
            AppAction::Press { key } => {
                input::key(self.pid, Key::parse(&key)?)?;
                self.settled(format!("pressed {key}"))
            }
            AppAction::Menu { path } => {
                let parts = target::menu_path(&path)?;
                let bar = self.app.element("AXMenuBar")?.ok_or(Error::NoMenuBar)?;
                target::find_menu_item(bar, &parts)?.perform("AXPress")?;
                self.settled(format!("chose {}", parts.join(" > ")))
            }
            AppAction::Wait {
                quiet_ms,
                timeout_ms,
            } => {
                let rule = Rule {
                    quiet: Duration::from_millis(quiet_ms.unwrap_or(300)),
                    max: Duration::from_millis(timeout_ms.unwrap_or(5_000)),
                };
                Ok(settle::report(observe::settle(self.pid, &self.app, rule)?))
            }
            AppAction::Open => unreachable!("handled before the app is looked up"),
        }
    }

    /// The action's answer with how long the app took to go quiet. A
    /// failed observer only loses the timing, never the action's result.
    fn settled(&self, done: String) -> Result<String, Error> {
        match observe::settle(self.pid, &self.app, settle::AFTER_ACTION) {
            Ok(step) => Ok(format!("{done}; {}", settle::report(step))),
            Err(_) => Ok(done),
        }
    }

    fn click(&mut self, target: &Target) -> Result<String, Error> {
        let element = match target {
            Target::Point(x, y) => {
                input::activate(self.pid);
                input::click(*x, *y)?;
                return Ok(format!("clicked {x},{y}"));
            }
            other => self.resolve(other)?,
        };
        // AXPress works without bringing the app forward; a click at the
        // element's centre is the fallback for elements with no action.
        match element.perform("AXPress") {
            Ok(()) => Ok("clicked".into()),
            Err(Error::Ax(_)) => {
                let (x, y, w, h) = element.frame()?.ok_or(Error::NotClickable)?;
                input::activate(self.pid);
                input::click(x + w / 2.0, y + h / 2.0)?;
                Ok("clicked at the element's centre".into())
            }
            Err(other) => Err(other),
        }
    }

    fn type_into(&mut self, target: &Target, text: &str) -> Result<String, Error> {
        let element = self.resolve(target)?;
        if element.info()?.is_secure() {
            return Err(Error::SecureField);
        }
        // Focus first: many apps only commit a value set on a focused field.
        let _ = element.set_flag("AXFocused", true);
        if element.settable("AXValue")? {
            element.set_string("AXValue", text)?;
            if element.string("AXValue")?.as_deref() == Some(text) {
                return Ok("typed".into());
            }
        }
        // The app took no value through AX: select what is there and type
        // over it as key events.
        input::activate(self.pid);
        input::key(self.pid, Key::parse("cmd+a")?)?;
        input::type_text(self.pid, text)?;
        Ok("typed as keys".into())
    }

    fn resolve(&mut self, target: &Target) -> Result<AxElement, Error> {
        match target {
            Target::Ref(n) => self.refs.get(n).cloned().ok_or(Error::StaleRef(*n)),
            Target::RoleName { role, name } => {
                target::find_by_role_name(self.window()?, role, name, Limits::default().max_nodes)?
                    .ok_or_else(|| Error::NotFound(format!("{role} \"{name}\"")))
            }
            Target::Point(..) => Err(Error::NotClickable),
        }
    }

    /// The window a person would act in: the focused one, else the first.
    fn window(&self) -> Result<AxElement, Error> {
        if let Some(window) = self.app.element("AXFocusedWindow")? {
            return Ok(window);
        }
        self.app.element("AXMainWindow")?.ok_or(Error::NoWindow)
    }
}
