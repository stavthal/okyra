use std::time::Duration;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Cdp(#[from] okyra_cdp::Error),
    #[error("no element matches {0}")]
    NotFound(String),
    #[error("{target} has no option {value}; options: {options}")]
    NoOption {
        target: String,
        value: String,
        options: String,
    },
    #[error("{0} is no longer on the page; take a new snapshot")]
    StaleRef(String),
    #[error("navigation failed: {0}")]
    Navigation(String),
    #[error("script error: {0}")]
    Script(String),
    #[error("unknown key {0:?}")]
    UnknownKey(String),
    #[error("no page named {0}")]
    NoPage(String),
    #[error(
        "okyra lost the tab of page {0} (closed, Cancel on the debugging bar, or a browser \
         restart); the next call takes it back or opens a new one"
    )]
    TabGone(String),
    #[error(
        "okyra repaired its link to the browser, but the tab of page {0} was lost; the page \
         now has a new blank tab: run goto again to reopen what it showed"
    )]
    TabLost(String),
    #[error(
        "okyra could not take back the tab of page {label}: {cause}. The tab stays open as it \
         is. Usually another extension shows a frame in it, such as a password manager's \
         autofill menu, and while it is there Chrome lets no other extension drive the tab: \
         run the call again in a moment, or turn that menu off in this browser profile"
    )]
    TabBlocked { label: String, cause: String },
    #[error(
        "okyra repaired its link to the browser while {0} was running; it was not run again \
         because it may already have taken effect: check the page before you repeat it"
    )]
    NotRepeated(&'static str),
    #[error("timed out after {0:?} waiting for {1}")]
    Timeout(Duration, &'static str),
    #[error("{0}")]
    Extension(String),
    #[error("upload: {0}")]
    Upload(String),
    #[error("download: {0}")]
    Download(String),
    #[error("handoff: {0}")]
    Handoff(String),
    /// The person controls the tab in their own browser; see page/control.rs.
    #[error("human_in_control: {0}")]
    HumanInControl(String),
    #[error("screenshot: {0}")]
    Screenshot(String),
    #[error("viewport: {0}")]
    Viewport(String),
    #[error("drag: {0}")]
    Drag(String),
    #[error("paste: {0}")]
    Paste(String),
    #[error("a dialog waits for an answer ({0}); answer it with a dialog step: accept or dismiss")]
    DialogOpen(String),
    #[error("{0} only works as a step of a plan")]
    PlanOnly(&'static str),
    #[error("repeat run {run}, step {step}: {error}")]
    InRepeat {
        run: usize,
        step: usize,
        error: Box<Error>,
    },
    /// `at` says what failed: "step 2", "opening it" or "going back".
    #[error("each item {item} ({label:?}), {at}: {error}")]
    InEach {
        item: usize,
        label: String,
        at: String,
        error: Box<Error>,
    },
    /// An `each` step that cannot run as written.
    #[error("each: {0}")]
    Each(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

impl Error {
    /// True when the link to the browser failed under the call, so a new
    /// link may make it work; see `okyra_cdp::Error::is_link_failure`.
    pub fn is_link_failure(&self) -> bool {
        matches!(self, Self::Cdp(err) if err.is_link_failure())
    }
}
