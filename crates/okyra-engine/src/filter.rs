//! Which requests a page may make: by resource type, and against EasyList
//! and EasyPrivacy through Brave's adblock engine.
//!
//! Cuts time and tokens: fewer requests and bytes before a page is usable,
//! and no ad or tracker frames in snapshots. A profile picks what to block.
//! `full` blocks nothing and never turns interception on, so a page on it
//! behaves exactly as before.
//!
//! The lists live in a cache folder: the two list texts plus the compiled
//! engine, which loads in milliseconds. They download on the first page
//! that needs them and refresh in the background once they are a week old.
//! Until a list is there, only resource types are blocked.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

/// What a page blocks. Set per page with `goto --profile`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    /// Blocks nothing.
    #[default]
    Full,
    /// Ads, trackers, media and fonts.
    Fast,
    /// `fast` plus images and stylesheets.
    Reader,
}

impl Profile {
    /// CDP resource types this profile blocks, and whether it uses the lists.
    fn policy(self) -> (&'static [&'static str], bool) {
        match self {
            Profile::Full => (&[], false),
            Profile::Fast => (&["Media", "Font"], true),
            Profile::Reader => (&["Media", "Font", "Image", "Stylesheet"], true),
        }
    }

    pub fn blocks_anything(self) -> bool {
        self != Profile::Full
    }
}

impl fmt::Display for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Profile::Full => "full",
            Profile::Fast => "fast",
            Profile::Reader => "reader",
        })
    }
}

impl FromStr for Profile {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "full" => Ok(Profile::Full),
            "fast" => Ok(Profile::Fast),
            "reader" => Ok(Profile::Reader),
            other => Err(format!(
                "unknown profile {other:?}: use full, fast or reader"
            )),
        }
    }
}

/// Why a request was blocked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// Its resource type is off in this profile.
    BlockType,
    /// An EasyList or EasyPrivacy rule matched.
    BlockList,
}

/// One request as the browser describes it in `Fetch.requestPaused`.
#[derive(Debug, Clone, Copy)]
pub struct RequestInfo<'a> {
    pub url: &'a str,
    /// The page's address, for first or third party rules.
    pub page_url: &'a str,
    /// The CDP resource type: `Document`, `Script`, `Image`, `XHR` and so on.
    pub resource_type: &'a str,
    /// True for the page's own main document, which is never blocked.
    pub main_document: bool,
}

/// A profile plus the list engine it uses, if any is loaded.
#[derive(Clone)]
pub struct Filter {
    pub profile: Profile,
    lists: Option<Arc<Blocklist>>,
}

impl Filter {
    pub fn new(profile: Profile, lists: Option<Arc<Blocklist>>) -> Self {
        Self { profile, lists }
    }

    /// True when a list engine is loaded, so ads and trackers are blocked.
    pub fn has_lists(&self) -> bool {
        self.lists.is_some()
    }

    pub fn decide(&self, request: RequestInfo<'_>) -> Decision {
        if request.main_document {
            return Decision::Allow;
        }
        let (types, use_lists) = self.profile.policy();
        if types.contains(&request.resource_type) {
            return Decision::BlockType;
        }
        if use_lists
            && let Some(lists) = &self.lists
            && lists.blocks(request)
        {
            return Decision::BlockList;
        }
        Decision::Allow
    }
}

/// A compiled adblock engine.
pub struct Blocklist {
    engine: adblock::Engine,
}

impl Blocklist {
    /// Compiles list texts in Adblock Plus syntax.
    pub fn from_lists<'a>(lists: impl IntoIterator<Item = &'a str>) -> Self {
        let mut set = adblock::lists::FilterSet::new(false);
        for text in lists {
            set.add_filter_list(text.to_owned(), adblock::lists::ParseOptions::default());
        }
        Self {
            engine: adblock::Engine::new_with_filter_set(set),
        }
    }

    fn serialize(&self) -> Vec<u8> {
        self.engine.serialize()
    }

    fn deserialize(bytes: &[u8]) -> Option<Self> {
        let mut engine = adblock::Engine::default();
        engine.deserialize(bytes).ok()?;
        Some(Self { engine })
    }

    fn blocks(&self, request: RequestInfo<'_>) -> bool {
        let kind = adblock_type(request.resource_type);
        match adblock::request::Request::new(request.url, request.page_url, kind, "GET") {
            Ok(r) => self.engine.check_network_request(&r).should_block(),
            // data:, blob: and other addresses no rule is written for.
            Err(_) => false,
        }
    }
}

/// CDP's resource type in the names adblock rules use.
fn adblock_type(cdp: &str) -> &'static str {
    match cdp {
        "Document" => "sub_frame",
        "Stylesheet" => "stylesheet",
        "Image" => "image",
        "Media" => "media",
        "Font" => "font",
        "Script" => "script",
        "XHR" | "Fetch" | "EventSource" => "xmlhttprequest",
        "WebSocket" => "websocket",
        "Ping" => "ping",
        "CSPViolationReport" => "csp_report",
        _ => "other",
    }
}

/// The lists okyra blocks with, and where they come from.
pub const LISTS: &[(&str, &str)] = &[
    ("easylist.txt", "https://easylist.to/easylist/easylist.txt"),
    (
        "easyprivacy.txt",
        "https://easylist.to/easylist/easyprivacy.txt",
    ),
];
const ENGINE_FILE: &str = "engine.dat";
/// Lists older than this are fetched again, in the background.
pub const REFRESH_AFTER: Duration = Duration::from_secs(7 * 24 * 3600);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);

/// The list cache for one daemon. Loads lazily: nothing is read or fetched
/// until the first page with a blocking profile asks.
pub struct Lists {
    dir: Option<PathBuf>,
    state: Mutex<ListState>,
}

#[derive(Default)]
struct ListState {
    loaded: Option<Arc<Blocklist>>,
    /// A load or refresh is running, so no second one starts.
    busy: bool,
    tried: bool,
}

impl Lists {
    /// `dir` None turns the lists off: profiles then block by type only.
    pub fn new(dir: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            dir,
            state: Mutex::default(),
        })
    }

    /// The engine to block with. The first call reads the cache from disk
    /// (milliseconds for the compiled engine). A missing or week old cache
    /// is fetched in the background; this never waits on the network.
    pub fn current(self: &Arc<Self>) -> Option<Arc<Blocklist>> {
        let dir = self.dir.clone()?;
        let mut state = self.state.lock().unwrap();
        if !state.tried {
            state.tried = true;
            state.loaded = load_cached(&dir).map(Arc::new);
        }
        if is_stale(&dir) && !state.busy {
            state.busy = true;
            let lists = self.clone();
            tokio::task::spawn_blocking(move || {
                let fresh = refresh(&dir).map(Arc::new);
                let mut state = lists.state.lock().unwrap();
                if fresh.is_some() {
                    state.loaded = fresh;
                }
                state.busy = false;
            });
        }
        state.loaded.clone()
    }

    /// Loads the cache, waiting for a download if there is none yet. For
    /// tests, benchmarks and `okyra filters update`.
    pub fn load_now(&self) -> Option<Arc<Blocklist>> {
        let loaded = load(self.dir.as_deref()?).map(Arc::new);
        let mut state = self.state.lock().unwrap();
        state.tried = true;
        if loaded.is_some() {
            state.loaded = loaded.clone();
        }
        loaded
    }

    /// Where the cache lives and how old its lists are, for `status`.
    pub fn describe(&self) -> serde_json::Value {
        let Some(dir) = &self.dir else {
            return serde_json::json!({ "lists": "off" });
        };
        let loaded = self.state.lock().unwrap().loaded.is_some();
        let age_hours = list_age(dir).map(|age| age.as_secs() / 3600);
        serde_json::json!({ "dir": dir, "loaded": loaded, "age_hours": age_hours })
    }
}

fn list_age(dir: &Path) -> Option<Duration> {
    LISTS
        .iter()
        .map(|(name, _)| {
            let modified = std::fs::metadata(dir.join(name)).ok()?.modified().ok()?;
            SystemTime::now().duration_since(modified).ok()
        })
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .max()
}

fn is_stale(dir: &Path) -> bool {
    list_age(dir).is_none_or(|age| age >= REFRESH_AFTER)
}

/// What the cache holds, without the network: the compiled engine, else
/// the list texts compiled now, else nothing.
fn load_cached(dir: &Path) -> Option<Blocklist> {
    if let Ok(bytes) = std::fs::read(dir.join(ENGINE_FILE))
        && let Some(engine) = Blocklist::deserialize(&bytes)
    {
        return Some(engine);
    }
    compile(dir)
}

/// Downloads the lists, compiles and saves them. A failed download keeps
/// the old list text, however old.
fn refresh(dir: &Path) -> Option<Blocklist> {
    let _ = std::fs::create_dir_all(dir);
    for (name, url) in LISTS {
        match download(url) {
            Ok(text) => {
                let tmp = dir.join(format!("{name}.part"));
                if std::fs::write(&tmp, &text).is_ok() {
                    let _ = std::fs::rename(&tmp, dir.join(name));
                }
            }
            Err(err) => eprintln!("okyra: could not download {url}: {err}"),
        }
    }
    compile(dir)
}

/// Compiles the list texts in the cache and saves the engine beside them.
fn compile(dir: &Path) -> Option<Blocklist> {
    let texts: Vec<String> = LISTS
        .iter()
        .filter_map(|(name, _)| std::fs::read_to_string(dir.join(name)).ok())
        .collect();
    if texts.is_empty() {
        return None;
    }
    let engine = Blocklist::from_lists(texts.iter().map(String::as_str));
    let tmp = dir.join(format!("{ENGINE_FILE}.part"));
    if std::fs::write(&tmp, engine.serialize()).is_ok() {
        let _ = std::fs::rename(&tmp, dir.join(ENGINE_FILE));
    }
    Some(engine)
}

/// A fresh cache as it is, else a refresh.
fn load(dir: &Path) -> Option<Blocklist> {
    if is_stale(dir) {
        refresh(dir).or_else(|| load_cached(dir))
    } else {
        load_cached(dir)
    }
}

fn download(url: &str) -> Result<String, ureq::Error> {
    // ring, not ureq's default aws-lc, keeps the build free of C and cmake.
    // rustls marks it deprecated for lacking post quantum key exchange,
    // which public list files do not need.
    #[allow(deprecated)]
    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(crypto)
        .build();
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(DOWNLOAD_TIMEOUT))
        .tls_config(tls)
        .build()
        .new_agent();
    agent
        .get(url)
        .call()?
        .body_mut()
        .with_config()
        .limit(16 << 20)
        .read_to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: &str = "\
||ads.example.net^
||track.example.org^$third-party
/banner/*
@@||ads.example.net/allowed.js
";

    fn request<'a>(url: &'a str, resource_type: &'a str) -> RequestInfo<'a> {
        RequestInfo {
            url,
            page_url: "https://news.example.com/story",
            resource_type,
            main_document: false,
        }
    }

    fn filter(profile: Profile) -> Filter {
        Filter::new(profile, Some(Arc::new(Blocklist::from_lists([RULES]))))
    }

    #[test]
    fn full_blocks_nothing() {
        let f = filter(Profile::Full);
        assert_eq!(
            f.decide(request("https://ads.example.net/a.js", "Script")),
            Decision::Allow
        );
        assert_eq!(
            f.decide(request("https://cdn.example.com/x.woff2", "Font")),
            Decision::Allow
        );
        assert!(!Profile::Full.blocks_anything());
    }

    #[test]
    fn fast_blocks_ads_trackers_media_and_fonts() {
        let f = filter(Profile::Fast);
        assert_eq!(
            f.decide(request("https://ads.example.net/a.js", "Script")),
            Decision::BlockList
        );
        assert_eq!(
            f.decide(request("https://track.example.org/pixel", "Image")),
            Decision::BlockList
        );
        assert_eq!(
            f.decide(request("https://cdn.example.com/x.woff2", "Font")),
            Decision::BlockType
        );
        assert_eq!(
            f.decide(request("https://cdn.example.com/v.mp4", "Media")),
            Decision::BlockType
        );
    }

    #[test]
    fn fast_allows_content_images_styles_and_scripts() {
        let f = filter(Profile::Fast);
        for (url, kind) in [
            ("https://news.example.com/app.js", "Script"),
            ("https://news.example.com/site.css", "Stylesheet"),
            ("https://news.example.com/photo.jpg", "Image"),
            ("https://api.example.com/items", "XHR"),
        ] {
            assert_eq!(f.decide(request(url, kind)), Decision::Allow, "{url}");
        }
    }

    #[test]
    fn exception_rules_win_over_block_rules() {
        let f = filter(Profile::Fast);
        assert_eq!(
            f.decide(request("https://ads.example.net/allowed.js", "Script")),
            Decision::Allow
        );
    }

    #[test]
    fn third_party_rule_spares_first_party_requests() {
        let f = filter(Profile::Fast);
        let mut own = request("https://track.example.org/pixel", "Image");
        own.page_url = "https://www.example.org/";
        assert_eq!(f.decide(own), Decision::Allow);
    }

    #[test]
    fn reader_also_blocks_images_and_stylesheets() {
        let f = filter(Profile::Reader);
        assert_eq!(
            f.decide(request("https://news.example.com/p.jpg", "Image")),
            Decision::BlockType
        );
        assert_eq!(
            f.decide(request("https://news.example.com/s.css", "Stylesheet")),
            Decision::BlockType
        );
        assert_eq!(
            f.decide(request("https://news.example.com/app.js", "Script")),
            Decision::Allow
        );
    }

    #[test]
    fn the_main_document_is_never_blocked() {
        let f = filter(Profile::Reader);
        let mut doc = request("https://ads.example.net/landing", "Document");
        doc.main_document = true;
        assert_eq!(f.decide(doc), Decision::Allow);
    }

    #[test]
    fn ad_iframes_are_blocked_as_subdocuments() {
        let f = filter(Profile::Fast);
        assert_eq!(
            f.decide(request("https://ads.example.net/frame.html", "Document")),
            Decision::BlockList
        );
    }

    #[test]
    fn without_lists_only_types_are_blocked() {
        let f = Filter::new(Profile::Fast, None);
        assert_eq!(
            f.decide(request("https://ads.example.net/a.js", "Script")),
            Decision::Allow
        );
        assert_eq!(
            f.decide(request("https://cdn.example.com/x.woff2", "Font")),
            Decision::BlockType
        );
    }

    #[test]
    fn odd_urls_are_allowed() {
        let f = filter(Profile::Fast);
        assert_eq!(
            f.decide(request("data:image/png;base64,AAAA", "Script")),
            Decision::Allow
        );
    }

    #[test]
    fn a_compiled_engine_survives_the_cache_round_trip() {
        let engine = Blocklist::from_lists([RULES]);
        let back = Blocklist::deserialize(&engine.serialize()).expect("deserializes");
        assert!(back.blocks(request("https://ads.example.net/a.js", "Script")));
        assert!(!back.blocks(request("https://news.example.com/a.js", "Script")));
    }

    #[test]
    fn a_fresh_cache_loads_without_the_network() {
        let dir = tempfile_dir();
        for (name, _) in LISTS {
            std::fs::write(dir.join(name), RULES).unwrap();
        }
        let engine = Blocklist::from_lists([RULES, RULES]);
        std::fs::write(dir.join(ENGINE_FILE), engine.serialize()).unwrap();
        let loaded = load(&dir).expect("loads from cache");
        assert!(loaded.blocks(request("https://ads.example.net/a.js", "Script")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn profiles_parse_from_their_names() {
        assert_eq!("fast".parse::<Profile>(), Ok(Profile::Fast));
        assert_eq!("reader".parse::<Profile>(), Ok(Profile::Reader));
        assert!("turbo".parse::<Profile>().is_err());
        assert_eq!(
            serde_json::to_string(&Profile::Reader).unwrap(),
            "\"reader\""
        );
    }

    fn tempfile_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "okyra-filter-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
