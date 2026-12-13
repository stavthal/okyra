use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use okyra_cdp::{Browser, LaunchOptions};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::filter::{Filter, Lists, Profile};
use crate::page::{NO_OVERLAY, close_target};
use crate::registry::{Key, Registry, Tab};
use crate::{Action, Error, Page, Ready, Result, StatusState};

tokio::task_local! {
    /// The tab group of the call being served; see `Session::in_group`.
    static GROUP: Option<String>;
    /// The agent of the call being served; see `Session::as_agent`.
    static AGENT: Option<String>;
}

/// The agent of the call being served.
fn agent() -> Option<String> {
    AGENT.try_with(Clone::clone).ok().flatten()
}

/// The page key of `label` for the agent of the call being served.
fn key(label: &str) -> Key {
    (agent(), label.to_owned())
}

/// The tab group of the call being served: the one it names, else one of
/// its agent's own, so each agent's tabs sit together. A Claude Code
/// session id is cut to its first 8 characters to keep the title short.
fn group() -> Option<String> {
    GROUP.try_with(Clone::clone).ok().flatten().or_else(|| {
        agent().map(|agent| match agent.len() {
            36 if agent.chars().all(|c| c.is_ascii_hexdigit() || c == '-') => {
                format!("okyra {}", &agent[..8])
            }
            _ => agent,
        })
    })
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// One agent's calls: how many run now, and when the last one ran.
#[derive(Debug, Clone, Copy)]
struct Activity {
    running: usize,
    last: u64,
}

/// Counts a call as running for its agent until it is dropped.
struct Busy<'a> {
    session: &'a Session,
    agent: Option<String>,
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        let mut activity = self.session.activity.lock().unwrap();
        if let Some(entry) = activity.get_mut(&self.agent) {
            entry.running = entry.running.saturating_sub(1);
            entry.last = now_secs();
        }
        self.session.dirty.store(true, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone, Default)]
pub struct SessionOptions {
    pub executable: Option<PathBuf>,
    pub headful: bool,
    /// Attach to a running browser instead of starting one; see LaunchOptions.
    pub connect: Option<String>,
    /// File that remembers the open tabs, so a new session on the same
    /// attached browser takes them back. None keeps them in memory only.
    pub registry: Option<PathBuf>,
    /// How long each CDP call waits for its reply; None for the default.
    pub call_timeout: Option<Duration>,
    /// When attached, the browser profile to open tabs in, by folder or name.
    pub profile: Option<String>,
    /// What new pages block until a `goto` names another profile.
    pub filter: Profile,
    /// When `goto` returns if it does not say.
    pub ready: Ready,
    /// Cache folder for EasyList and EasyPrivacy. None blocks by type only.
    pub filter_dir: Option<PathBuf>,
    /// A launched browser's profile folder, kept between daemons so logins
    /// persist. None uses a throwaway profile per browser.
    pub user_data_dir: Option<PathBuf>,
}

/// The open pages, and the tabs a session before this one left open that
/// no call has taken back yet.
#[derive(Default)]
struct Tabs {
    live: BTreeMap<Key, Arc<Page>>,
    remembered: BTreeMap<Key, Tab>,
}

/// How long a health check waits for the browser to answer.
pub const HEALTH_TIMEOUT: Duration = Duration::from_secs(2);

/// What a health check found out about the link to the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// No browser yet; the first page call starts or attaches one.
    Idle,
    /// The browser answered `Browser.getVersion` in this time.
    Ok(Duration),
    /// The browser did not answer; the next call reattaches.
    Dead,
}

impl Link {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Ok(_) => "ok",
            Self::Dead => "dead",
        }
    }
}

/// The browser plus everything open in it.
///
/// The browser starts on first use, so `okyra status` and `okyra ping` stay
/// instant and never open Chromium. Pages are named by label (`p1`) and
/// opened the first time an action names them. Each agent has its own
/// labels (see `as_agent`), so two agents' `p1` are two tabs.
///
/// The link to the browser repairs itself: once its socket is dead the
/// session drops the browser handle and starts or attaches again, and tabs
/// that are still open are taken back by target id.
pub struct Session {
    options: SessionOptions,
    /// The browser in use; replaced when its link dies.
    browser: std::sync::Mutex<Option<Arc<Browser>>>,
    /// Held while starting or attaching, so only one caller does it.
    linking: Mutex<()>,
    /// How many times the link was found dead and made again.
    repairs: AtomicU64,
    registry: Option<Registry>,
    pages: Mutex<Tabs>,
    /// Per agent calls, for closing the tabs of agents that went quiet.
    activity: std::sync::Mutex<BTreeMap<Option<String>, Activity>>,
    /// A call ended since the registry was last written.
    dirty: AtomicBool,
    /// Ad and tracker lists, loaded on the first page that blocks.
    lists: Arc<Lists>,
}

impl Session {
    pub fn new(options: SessionOptions) -> Self {
        let registry = options
            .registry
            .clone()
            .map(|path| Registry::new(path, options.connect.clone()));
        let remembered: BTreeMap<Key, Tab> = registry
            .iter()
            .flat_map(Registry::load)
            .map(|tab| (tab.key(), tab))
            .collect();
        // A file from before `used` was kept gives its agents a fresh start.
        let mut activity = BTreeMap::new();
        for tab in remembered.values() {
            let last = tab.used.unwrap_or_else(now_secs);
            activity
                .entry(tab.agent.clone())
                .and_modify(|a: &mut Activity| a.last = a.last.max(last))
                .or_insert(Activity { running: 0, last });
        }
        Self {
            browser: std::sync::Mutex::default(),
            linking: Mutex::default(),
            repairs: AtomicU64::new(0),
            registry,
            pages: Mutex::new(Tabs {
                live: BTreeMap::new(),
                remembered,
            }),
            activity: std::sync::Mutex::new(activity),
            dirty: AtomicBool::new(false),
            lists: Lists::new(options.filter_dir.clone()),
            options,
        }
    }

    /// The browser, started or attached on first use, and again whenever
    /// the link to the last one is dead.
    pub async fn browser(&self) -> Result<Arc<Browser>> {
        if let Some(browser) = self.live_browser() {
            return Ok(browser);
        }
        let _linking = self.linking.lock().await;
        if let Some(browser) = self.live_browser() {
            return Ok(browser);
        }
        // Dropping the old handle kills a browser okyra started; an
        // attached browser keeps running and only loses the dead socket.
        if self.browser.lock().unwrap().take().is_some() {
            self.repairs.fetch_add(1, Ordering::Relaxed);
            eprintln!("{}", self.reattach_notice());
        }
        let browser = Arc::new(
            Browser::launch(LaunchOptions {
                executable: self.options.executable.clone(),
                headless: !self.options.headful,
                connect: self.options.connect.clone(),
                call_timeout: self.options.call_timeout,
                user_data_dir: self.options.user_data_dir.clone(),
            })
            .await?,
        );
        *self.browser.lock().unwrap() = Some(browser.clone());
        Ok(browser)
    }

    /// The browser in use if its link still works. Through the okyra
    /// extension's relay it always does: the relay takes the extension
    /// back on its own when it reconnects, with no click.
    /// Lets a launched browser with a kept profile quit cleanly, so its
    /// cookies are on disk for the next session. The daemon calls it on
    /// exit; dropping the session without it still ends the browser.
    pub async fn shutdown(&self) {
        let browser = self.browser.lock().unwrap().take();
        if let Some(browser) = browser {
            browser.close().await;
        }
    }

    fn live_browser(&self) -> Option<Arc<Browser>> {
        let browser = self.browser.lock().unwrap().clone()?;
        let cdp = &browser.connection;
        (cdp.is_relay() || cdp.is_alive()).then_some(browser)
    }

    fn reattach_notice(&self) -> String {
        match self.options.connect.as_deref() {
            None => "okyra: the browser link is dead; starting a new browser".to_owned(),
            Some(target) if target.starts_with("ws://") => {
                format!("okyra: the browser link is dead; attaching again to {target}")
            }
            Some(target) => format!(
                "okyra: the browser link is dead; attaching again to {target}. The browser \
                 shows its Allow prompt for remote debugging: click Allow. \
                 OKYRA_CONNECT=extension repairs the link without a click"
            ),
        }
    }

    pub fn browser_started(&self) -> bool {
        self.browser.lock().unwrap().is_some()
    }

    /// How many times the link to the browser was found dead and made again.
    pub fn repairs(&self) -> u64 {
        self.repairs.load(Ordering::Relaxed)
    }

    /// Checks the link with a real round trip to the browser. Never starts
    /// a browser. A link that does not answer is closed, so the next call
    /// reattaches instead of waiting on it.
    pub async fn health(&self) -> Link {
        let Some(browser) = self.browser.lock().unwrap().clone() else {
            return Link::Idle;
        };
        match browser.connection.check(HEALTH_TIMEOUT).await {
            Ok(took) => Link::Ok(took),
            Err(_) => {
                browser.connection.close();
                Link::Dead
            }
        }
    }

    pub async fn version(&self) -> Result<Value> {
        let version = self
            .browser()
            .await?
            .connection
            .call("Browser.getVersion", json!({}))
            .await?;
        Ok(version)
    }

    /// Runs one call in a tab group: tabs it opens join the group with this
    /// title, and tabs it uses move there. Only the okyra extension's relay
    /// (`OKYRA_CONNECT=extension`) groups tabs; elsewhere the name is ignored.
    pub async fn in_group<T>(&self, group: Option<String>, call: impl Future<Output = T>) -> T {
        GROUP.scope(group, call).await
    }

    /// Runs one call for an agent: page labels name that agent's own pages,
    /// so agents never drive or close each other's tabs. None is the shared
    /// space of callers that name no agent.
    pub async fn as_agent<T>(&self, agent: Option<String>, call: impl Future<Output = T>) -> T {
        let _busy = self.busy(agent.clone());
        AGENT.scope(agent, call).await
    }

    fn busy(&self, agent: Option<String>) -> Busy<'_> {
        let mut activity = self.activity.lock().unwrap();
        let entry = activity.entry(agent.clone()).or_insert(Activity {
            running: 0,
            last: 0,
        });
        entry.running += 1;
        entry.last = now_secs();
        Busy {
            session: self,
            agent,
        }
    }

    /// Returns the page with this label, opening a new tab if there is none.
    pub async fn page(&self, label: &str) -> Result<Arc<Page>> {
        let group = group();
        let key = key(label);
        let mut tabs = self.pages.lock().await;
        if let Some(page) = tabs
            .live
            .get(&key)
            .filter(|p| !p.is_gone() && p.link_alive())
        {
            if let Some(group) = &group {
                page.join_group(group).await?;
            }
            return Ok(page.clone());
        }
        let browser = self.browser().await?;
        let (cdp, attached) = (&browser.connection, browser.is_attached());
        let profile = self.options.profile.as_deref();
        // A page whose session went (Cancel on the debugging bar, a daemon
        // restart that left the tab open) or whose link died takes its tab
        // back, so no second tab is left behind for the label. A tab that
        // is gone too (closed, a browser restart) makes way for a new one.
        // A tab that is still open but cannot be taken back now is never
        // closed: it may hold a half filled form.
        let old_live = tabs.live.remove(&key);
        let old_left = match old_live {
            Some(_) => None,
            None => tabs.remembered.remove(&key),
        };
        let known = match (&old_live, &old_left) {
            (Some(old), _) => Some((old.target_id.clone(), old.group())),
            (None, Some(tab)) => Some((tab.target_id.clone(), tab.group.clone())),
            (None, None) => None,
        };
        let mut lost = false;
        let page = match known {
            Some((target, old_group)) => {
                match Page::attach(cdp, label, target.clone(), attached, old_group.as_deref()).await
                {
                    Ok(page) => page,
                    Err(err) if tab_is_open(cdp, &target).await => {
                        if let Some(old) = old_live {
                            tabs.live.insert(key, old);
                        } else if let Some(tab) = old_left {
                            tabs.remembered.insert(key, tab);
                        }
                        return Err(Error::TabBlocked {
                            label: label.to_owned(),
                            cause: err.to_string(),
                        });
                    }
                    Err(_) => {
                        lost = old_live.as_ref().is_some_and(|old| !old.link_alive());
                        let _ = close_target(cdp, &target).await;
                        Page::open(cdp, label, attached, group.as_deref(), profile).await?
                    }
                }
            }
            None => Page::open(cdp, label, attached, group.as_deref(), profile).await?,
        };
        let page = Arc::new(page);
        if let Some(group) = &group {
            page.join_group(group).await?;
        }
        if self.options.filter.blocks_anything() {
            page.set_filter(self.filter(self.options.filter)).await?;
        }
        tabs.live.insert(key, page.clone());
        self.save(&tabs);
        if lost {
            // The label now has a blank tab; running the action there would
            // act on the wrong page.
            return Err(Error::TabLost(label.to_owned()));
        }
        Ok(page)
    }

    /// Writes the open and remembered tabs to the registry, if any. A
    /// failed write costs only the take back after a restart, so the call
    /// goes on.
    fn save(&self, tabs: &Tabs) {
        let Some(registry) = &self.registry else {
            return;
        };
        self.dirty.store(false, Ordering::Relaxed);
        let activity = self.activity.lock().unwrap().clone();
        let used = |agent: &Option<String>| activity.get(agent).map(|a| a.last);
        let live = tabs.live.iter().map(|((agent, label), page)| Tab {
            agent: agent.clone(),
            label: label.clone(),
            target_id: page.target_id.clone(),
            group: page.group(),
            used: used(agent),
        });
        let remembered = tabs.remembered.values().map(|tab| Tab {
            used: used(&tab.agent).or(tab.used),
            ..tab.clone()
        });
        let saved = live.chain(remembered).collect();
        if let Err(err) = registry.save(saved) {
            eprintln!("okyra: could not save the open tabs: {err}");
        }
    }

    /// Runs one action on a page. When the link to the browser fails under
    /// it, the session makes a new link. An action that only reads or
    /// navigates runs once more; any other action may already have taken
    /// effect, so it is not repeated and the caller is told to check.
    pub async fn run(&self, label: &str, action: &Action) -> Result<Value> {
        if let Action::Status { state, message } = action {
            return self.status(label, *state, message.as_deref()).await;
        }
        match self.run_once(label, action).await {
            Err(err) if err.is_link_failure() && self.link_is_dead().await => {
                if action.is_safe_to_repeat() {
                    self.run_once(label, action).await
                } else {
                    // Make the new link now, so the caller's next call is quick.
                    self.page(label).await?;
                    Err(Error::NotRepeated(action.name()))
                }
            }
            done => done,
        }
    }

    async fn run_once(&self, label: &str, action: &Action) -> Result<Value> {
        let page = self.page(label).await?;
        if let Action::Goto { profile, ready, .. } = action {
            if let Some(profile) = profile {
                page.set_filter(self.filter(*profile)).await?;
            } else if page.profile().blocks_anything() {
                // Lists that finished loading since the page opened.
                page.set_filter(self.filter(page.profile())).await?;
            }
            if ready.is_none() && self.options.ready != Ready::Load {
                let mut action = action.clone();
                if let Action::Goto { ready, .. } = &mut action {
                    *ready = Some(self.options.ready);
                }
                return page.run(&action).await;
            }
        }
        page.run(action).await
    }

    /// A filter for `profile` with the lists loaded so far.
    fn filter(&self, profile: Profile) -> Filter {
        let lists = profile
            .blocks_anything()
            .then(|| self.lists.current())
            .flatten();
        Filter::new(profile, lists)
    }

    /// The list cache, for `status`.
    pub fn filter_lists(&self) -> &Arc<Lists> {
        &self.lists
    }

    /// True when the link failed for good: closed, or no answer to a health
    /// check. A call that only ran out of time on a slow tab (a JavaScript
    /// dialog, say) leaves a working link, so it is not run again.
    async fn link_is_dead(&self) -> bool {
        let Some(browser) = self.browser.lock().unwrap().clone() else {
            return true;
        };
        !browser.connection.is_alive() || self.health().await == Link::Dead
    }

    /// Shows a status in the tab of an open page. It never opens a page,
    /// nor starts the browser outside extension mode, where it does nothing.
    async fn status(
        &self,
        label: &str,
        state: StatusState,
        message: Option<&str>,
    ) -> Result<Value> {
        let relayed = self
            .options
            .connect
            .as_deref()
            .is_some_and(|target| matches!(okyra_cdp::relay::port(target), Ok(Some(_))));
        if !relayed {
            return Ok(json!(NO_OVERLAY));
        }
        let page = self
            .pages
            .lock()
            .await
            .live
            .get(&key(label))
            .filter(|p| !p.is_gone())
            .cloned();
        let Some(page) = page else {
            return Ok(json!(format!(
                "no page {label} is open, so no tab shows the status"
            )));
        };
        let message = message.map(str::to_owned);
        page.run(&Action::Status { state, message }).await
    }

    /// Labels of the calling agent's pages, open or left by an earlier session.
    pub async fn page_labels(&self) -> Vec<String> {
        let (agent, _) = key("");
        let mut owners = self.owners().await;
        owners
            .remove(&agent)
            .unwrap_or_default()
            .into_iter()
            .collect()
    }

    /// The calling agent's pages as `{ page, url, title, group }`, so an
    /// agent that lost track (a restart, a new context) sees what it had.
    /// Tabs an earlier daemon left open are taken back first; one that is
    /// gone from the browser is forgotten.
    pub async fn pages(&self) -> Result<Vec<Value>> {
        let (agent, _) = key("");
        let mut tabs = self.pages.lock().await;
        let left: Vec<Key> = tabs
            .remembered
            .keys()
            .filter(|(owner, _)| *owner == agent)
            .cloned()
            .collect();
        if !left.is_empty() {
            let browser = self.browser().await?;
            for key in left {
                let tab = tabs.remembered.remove(&key).expect("listed above");
                let (cdp, attached) = (&browser.connection, browser.is_attached());
                match Page::attach(
                    cdp,
                    &key.1,
                    tab.target_id.clone(),
                    attached,
                    tab.group.as_deref(),
                )
                .await
                {
                    Ok(page) => {
                        tabs.live.insert(key, Arc::new(page));
                    }
                    // As in `page`: never leave a tab no label points at.
                    Err(_) => {
                        let _ = close_target(cdp, &tab.target_id).await;
                    }
                }
            }
            self.save(&tabs);
        }
        let mine: Vec<(String, Arc<Page>)> = tabs
            .live
            .iter()
            .filter(|((owner, _), _)| *owner == agent)
            .map(|((_, label), page)| (label.clone(), page.clone()))
            .collect();
        drop(tabs);
        // Only the okyra extension's relay makes real tab groups.
        let grouped = self
            .browser
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|b| b.connection.is_relay());
        let mut pages = Vec::new();
        for (label, page) in mine {
            let location = match page.is_gone() {
                true => None,
                false => tokio::time::timeout(Duration::from_secs(3), page.location())
                    .await
                    .ok()
                    .and_then(Result::ok),
            };
            let field = |name: &str| location.as_ref().map(|l| l[name].clone());
            pages.push(json!({
                "page": label,
                "url": field("url"),
                "title": field("title"),
                "group": page.group().filter(|_| grouped),
            }));
        }
        Ok(pages)
    }

    /// Every agent's page labels, open or left by an earlier session.
    pub async fn owners(&self) -> BTreeMap<Option<String>, BTreeSet<String>> {
        let tabs = self.pages.lock().await;
        let mut owners: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
        for (agent, label) in tabs.live.keys().chain(tabs.remembered.keys()) {
            owners
                .entry(agent.clone())
                .or_default()
                .insert(label.clone());
        }
        owners
    }

    pub async fn close(&self, label: &str) -> Result<()> {
        let key = key(label);
        let mut tabs = self.pages.lock().await;
        if !tabs.live.contains_key(&key) && !tabs.remembered.contains_key(&key) {
            return Err(Error::NoPage(label.to_owned()));
        }
        let closed = self.close_tab(&mut tabs, &key).await;
        self.save(&tabs);
        closed
    }

    /// Closes every page of the calling agent; returns their labels.
    pub async fn close_all(&self) -> Result<Vec<String>> {
        let (agent, _) = key("");
        let mut tabs = self.pages.lock().await;
        let mine: Vec<Key> = tabs
            .live
            .keys()
            .chain(tabs.remembered.keys())
            .filter(|(owner, _)| *owner == agent)
            .cloned()
            .collect();
        let mut first_error = None;
        for key in &mine {
            if let Err(err) = self.close_tab(&mut tabs, key).await {
                first_error.get_or_insert(err);
            }
        }
        self.save(&tabs);
        match first_error {
            Some(err) => Err(err),
            None => Ok(mine.into_iter().map(|(_, label)| label).collect()),
        }
    }

    /// Closes the tabs of every named agent with no call for `idle`, and
    /// returns their keys. Callers that name no agent are a person at a
    /// terminal, so their tabs stay. It never starts or attaches the
    /// browser itself: tabs an earlier daemon left wait until a call has.
    /// Also writes when each agent was last seen, so a new daemon goes on
    /// counting.
    pub async fn close_idle(&self, idle: Duration) -> Vec<(Option<String>, String)> {
        let mut tabs = self.pages.lock().await;
        // Read under the tabs lock: a call that starts later waits for it.
        let now = now_secs();
        let quiet: BTreeSet<Option<String>> = self
            .activity
            .lock()
            .unwrap()
            .iter()
            .filter(|(agent, a)| {
                agent.is_some() && a.running == 0 && now.saturating_sub(a.last) >= idle.as_secs()
            })
            .map(|(agent, _)| agent.clone())
            .collect();
        let left = tabs.remembered.keys().filter(|_| self.browser_started());
        let keys: Vec<Key> = tabs
            .live
            .keys()
            .chain(left)
            .filter(|(agent, _)| quiet.contains(agent))
            .cloned()
            .collect();
        for key in &keys {
            // A tab the person closed already is just as closed.
            let _ = self.close_tab(&mut tabs, key).await;
        }
        let closed = keys;
        if !closed.is_empty() || self.dirty.load(Ordering::Relaxed) {
            self.save(&tabs);
        }
        let mut activity = self.activity.lock().unwrap();
        for agent in &quiet {
            let left = tabs.live.keys().chain(tabs.remembered.keys());
            if !left.into_iter().any(|(owner, _)| owner == agent) {
                activity.remove(agent);
            }
        }
        closed
    }

    /// Closes one known tab and forgets it. A remembered tab is forgotten
    /// only once the browser answers, so a browser out of reach keeps it.
    async fn close_tab(&self, tabs: &mut Tabs, key: &Key) -> Result<()> {
        if let Some(page) = tabs.live.remove(key) {
            return page.close().await;
        }
        let Some(tab) = tabs.remembered.get(key) else {
            return Ok(());
        };
        let browser = self.browser().await?;
        let closed = close_target(&browser.connection, &tab.target_id).await;
        tabs.remembered.remove(key);
        closed
    }
}

/// True when the browser still lists the tab `target_id`. A failed lookup
/// counts as gone, so the caller opens a new tab as before.
async fn tab_is_open(cdp: &okyra_cdp::Connection, target_id: &str) -> bool {
    let Ok(targets) = cdp.call("Target.getTargets", json!({})).await else {
        return false;
    };
    targets["targetInfos"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|t| t["targetId"] == target_id)
}
