use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Step;
use crate::filter::Profile;

/// When `goto` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ready {
    /// After the load event, once requests and the DOM are quiet.
    #[default]
    Load,
    /// Once the DOM stops changing, whatever the network still does.
    Dom,
}

impl std::str::FromStr for Ready {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "load" => Ok(Ready::Load),
            "dom" => Ok(Ready::Dom),
            other => Err(format!("unknown ready mode {other:?}: use load or dom")),
        }
    }
}

impl Action {
    /// A plain `goto`, with every option left to the page and session.
    pub fn goto(url: impl Into<String>) -> Self {
        Action::Goto {
            url: url.into(),
            profile: None,
            ready: None,
            quiet_ms: None,
            timeout_ms: None,
        }
    }
}

/// One thing to do on a page. The CLI, the daemon, plans and MCP all speak
/// this type, so a new action is added here once.
///
/// `target` is a snapshot ref such as `@e7`, a role and name written like a
/// snapshot line (`button "Next"`), a viewport point in CSS pixels read off a
/// screenshot (`420,260`), or a CSS selector. A role and name works
/// before any snapshot, so a plan can reach elements that appear later.
/// Inside an `each` that clicks its items, `@item` is the current item.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    /// Opens `url`. `profile` sets what the page blocks from now on (see
    /// `Profile`); none keeps the page's current one. `ready` picks when
    /// the call returns: `load` (the load event, then settled) or `dom` (no
    /// DOM change for `quiet_ms`, default 300, ignoring the network, capped
    /// at `timeout_ms`, default 8000).
    Goto {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<Profile>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ready: Option<Ready>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quiet_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
    /// `double` sends a double click (two presses, `dblclick`), `right`
    /// the right button (`contextmenu`).
    Click {
        target: String,
        #[serde(default, skip_serializing_if = "is_false")]
        double: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        right: bool,
    },
    /// Drags `from` and drops it on `to`. A source with HTML5 drag and
    /// drop (`draggable`) gets dragstart, dragenter, dragover, drop and
    /// dragend with one shared DataTransfer; anything else gets a real mouse
    /// press, moves and release, as sortable lists and canvas widgets want.
    Drag { from: String, to: String },
    /// Pastes into the target as Cmd+V would: a paste event carrying
    /// `html` (text/html) and `text` (text/plain, from the html when not
    /// given). A rich editor builds tables and lists from the html. When no
    /// handler takes the paste, the html goes into a rich text field as it
    /// is, or the text into a plain one.
    Paste {
        target: String,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        html: Option<String>,
    },
    /// Clicks the target, replaces its text with `text`. Date and time
    /// inputs get the value set directly.
    Type { target: String, text: String },
    /// Picks the option of a `<select>` whose value or visible text is `value`.
    Select { target: String, value: String },
    /// Sets the files of a file input: the target itself, the input its
    /// label points at, or the first file input inside it. Works on hidden
    /// inputs behind a styled button. A target with no input gets the files
    /// dropped on it, as on a drop zone. `via` forces a drop or a paste. A
    /// file may be an http(s) URL, downloaded first. Use absolute paths.
    Upload {
        target: String,
        #[serde(alias = "file", alias = "path")]
        files: Vec<PathBuf>,
        #[serde(default)]
        via: UploadVia,
    },
    /// Moves the mouse over the target and returns the text that appeared
    /// or changed (a tooltip, a popover, the target's description), or null.
    Hover { target: String },
    /// Clicks the target and waits for the download it starts. Returns the
    /// saved file's path, name, size and URL. `to` is the folder to keep it
    /// in, default `~/Downloads`; `timeout_ms` caps the wait, default 60 s.
    Download {
        target: String,
        #[serde(default)]
        to: Option<PathBuf>,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// A named key (`Enter`, `Tab`, `Escape`, arrows) or one character.
    Press { key: String },
    /// Scrolls the target into view, or the window by `dx`, `dy` pixels.
    Scroll {
        #[serde(default)]
        target: Option<String>,
        #[serde(default)]
        dx: f64,
        #[serde(default)]
        dy: f64,
    },
    Evaluate {
        /// Agents also call it `script` or `js`.
        #[serde(alias = "script", alias = "js")]
        expression: String,
    },
    /// Visible text of the target, trimmed. The cheap way to read a value.
    Text { target: String },
    /// The page's main content as clean text (Reader View style): title
    /// and paragraphs without menus, banners and footers. A page with no
    /// article gives its visible text. Cut at `max_chars`, default 20000.
    Read {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_chars: Option<usize>,
    },
    /// The browser's Back button, then waits for the earlier page.
    Back,
    /// Text of every element the target matches, as a JSON array: a table
    /// gives one array of cell texts per row, a list one string per item,
    /// anything else one string per match. Reads a whole list in one step
    /// instead of a snapshot line per cell.
    Extract {
        target: String,
        /// Most items returned, default 200.
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Plans only. Each run does `steps`, then clicks `next` if given. Stops
    /// when `until` holds (checked before each run), when `next` is
    /// disabled or gone, when a run leaves the page text unchanged, or after
    /// `max` runs (default 20). Named steps inside collect one result per
    /// run, so reading every page of a table, pressing "Load more" until it
    /// goes, or scrolling a feed to its end is one step, not one model turn
    /// per page.
    Repeat {
        #[serde(default)]
        steps: Vec<Step>,
        #[serde(default)]
        next: Option<String>,
        #[serde(default)]
        until: Option<Until>,
        #[serde(default)]
        max: Option<usize>,
    },
    /// Plans only. Visits every element the target matches and runs `steps`
    /// on each, so opening each search result to read a field is one step,
    /// not one model turn per result. A target that matches one list, table
    /// or other container visits the links in it, one per row or item.
    /// Returns one object per item: its `item` text, its `url` when it is a
    /// link, and the result of every named step. Use `repeat` for pagers.
    Each {
        target: String,
        #[serde(default)]
        steps: Vec<Step>,
        #[serde(default)]
        open: EachOpen,
        /// Clicked after each item's steps in `click` mode, such as
        /// `button "Close"`. Without it, a click that changed the address is
        /// undone with the browser's Back.
        #[serde(default)]
        back: Option<String>,
        /// Checked after each item's steps; stops the visits when it holds.
        #[serde(default)]
        until: Option<Until>,
        /// Most items visited, default 20.
        #[serde(default)]
        max: Option<usize>,
    },
    /// Saves a PNG of the viewport and returns its path, never the image
    /// bytes. One image pixel is one CSS pixel, so a point read off the
    /// image (`420,260`) works as a target. With `annotate`, every visible
    /// interactive element gets a box and its ref drawn on the image, and the
    /// result lists those refs with role, name and centre point, so one look
    /// gives both the picture and targets for the next steps.
    ///
    /// `full` captures the whole page and `target` one element, clipped to
    /// its box. Their pixels are CSS pixels too, and the result's `origin`
    /// is the viewport point of the image's top left corner, so the target
    /// for image point x,y is origin.x + x, origin.y + y while the page
    /// does not scroll.
    Screenshot {
        #[serde(default)]
        path: Option<PathBuf>,
        #[serde(default)]
        annotate: bool,
        #[serde(default)]
        full: bool,
        #[serde(default)]
        target: Option<String>,
    },
    /// Emulates a screen `width` by `height` CSS pixels; `mobile` adds
    /// touch, a phone user agent and phone layout (390 by 844 when no size
    /// is given), `dark` sets `prefers-color-scheme: dark`. Each call
    /// replaces the last, so one with no fields resets the page to normal.
    /// It stays on the page across navigations until then, or until okyra
    /// lets go of the tab.
    Viewport {
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        mobile: bool,
        #[serde(default)]
        dark: bool,
    },
    /// Waits until no requests are running and the DOM has not changed for
    /// `quiet_ms`. Fails after `timeout_ms`. With `ms`, just sleeps that long.
    Wait {
        #[serde(default)]
        ms: Option<u64>,
        #[serde(default)]
        quiet_ms: Option<u64>,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// Text outline of the page with refs for interactive elements.
    Snapshot {
        /// Only interactive elements, no headings or text.
        #[serde(default)]
        interactive: bool,
        #[serde(default)]
        max_lines: Option<usize>,
    },
    /// What the page logged since the last `console` call, one line each:
    /// console calls, uncaught errors and the browser's own errors, such as
    /// a failed load. The first call turns console capture on for this page
    /// and still lists what was logged before; until then it stays off, to
    /// keep okyra's footprint in the page small. `errors` keeps only errors.
    Console {
        #[serde(default)]
        errors: bool,
    },
    /// Requests the page made since the last `network` call, one line each:
    /// `#3 POST 500 fetch 61 B <url>`, newest 50. `url` keeps those whose URL
    /// contains it. `body` returns the response body of request `#body`
    /// instead.
    Network {
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        body: Option<u64>,
    },
    /// Shows the person what okyra is doing in the page's tab, through the
    /// okyra extension (`OKYRA_CONNECT=extension`): `waiting` with a
    /// message such as "Click Create" when they must act, which stays until
    /// the next action; `working` with a task name; `idle` to clear it.
    /// Every other action shows `working` on its own. Elsewhere it does
    /// nothing, and never opens a page.
    Status {
        state: StatusState,
        #[serde(default)]
        message: Option<String>,
    },
    /// Hands the page to the person for what okyra never does itself: a
    /// sign in, 2FA, a CAPTCHA. Shows `message` in the tab with a Done
    /// button (in the okyra extension also on its toolbar button) and waits
    /// until the person clicks Done, the address matches `until_url` (a
    /// part of it, or a pattern with `*`), or `until` (a target) is on the
    /// page. Fails after `timeout_ms`, default 5 minutes. One step instead
    /// of a model turn per look while the person works.
    Handoff {
        message: String,
        #[serde(default)]
        until_url: Option<String>,
        #[serde(default)]
        until: Option<String>,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// Answers the JavaScript dialog (`alert`, `confirm`, `prompt`,
    /// `beforeunload`) an action opened, and returns any dialog the answer
    /// opened next. `text` is typed into a prompt. With no dialog open, the
    /// answer waits for a dialog the next action that changes the page (a
    /// click, a type, a goto) opens, so a plan can give it before the click.
    /// An answer that action did not use is dropped.
    Dialog {
        answer: DialogAnswer,
        #[serde(default)]
        text: Option<String>,
    },
}

/// How a `dialog` step answers: OK, or Cancel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogAnswer {
    Accept,
    Dismiss,
}

impl DialogAnswer {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::Dismiss => "dismiss",
        }
    }
}

impl std::str::FromStr for DialogAnswer {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "accept" => Ok(Self::Accept),
            "dismiss" => Ok(Self::Dismiss),
            _ => Err(format!("{text:?} is not accept or dismiss")),
        }
    }
}

/// How `upload` hands files to the page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UploadVia {
    /// A file input when there is one, else the file picker of a button,
    /// else a drop on the target.
    #[default]
    Auto,
    /// Drops the files on the target, like dragging them in from Finder.
    Drop,
    /// Pastes the files into the target, like Cmd+V of a copied file: chat
    /// boxes and editors that take pasted images.
    Paste,
}

impl Action {
    /// A plain left click on `target`.
    pub fn click(target: impl Into<String>) -> Self {
        Self::Click {
            target: target.into(),
            double: false,
            right: false,
        }
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

/// True for an http or https URL, which `upload` downloads before use.
pub fn is_url(file: &Path) -> bool {
    let file = file.to_string_lossy();
    file.starts_with("https://") || file.starts_with("http://")
}

/// An address as a person types it: `news.ycombinator.com` or
/// `localhost:8080/x` gets `https://` or `http://`. Anything with a scheme
/// (`https:`, `file:`, `about:`, `data:`) is left as it is.
pub fn with_scheme(url: &str) -> String {
    let url = url.trim();
    let host = url.split(['/', '?', '#']).next().unwrap_or_default();
    let has_scheme = url.contains("://")
        || [
            "about:",
            "data:",
            "file:",
            "javascript:",
            "blob:",
            "chrome:",
        ]
        .iter()
        .any(|s| url.starts_with(s));
    let local =
        host == "localhost" || host.starts_with("localhost:") || host.starts_with("127.0.0.1");
    if has_scheme {
        url.to_owned()
    } else if local {
        format!("http://{url}")
    } else if host.contains('.') && !host.contains(' ') {
        format!("https://{url}")
    } else {
        url.to_owned()
    }
}

/// What the status overlay shows in a tab okyra drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusState {
    /// An orange border, a pill naming the task, a dot at each click.
    Working,
    /// A pulsing blue border and a pill with the message for the person.
    Waiting,
    /// No overlay.
    Idle,
}

impl StatusState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Idle => "idle",
        }
    }
}

impl std::str::FromStr for StatusState {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "working" => Ok(Self::Working),
            "waiting" => Ok(Self::Waiting),
            "idle" => Ok(Self::Idle),
            _ => Err(format!("{text:?} is not working, waiting or idle")),
        }
    }
}

impl Action {
    /// True when running the action twice does no harm: it only reads or
    /// navigates. A click, typing or a script may already have taken effect
    /// (a form submit), so after a link repair those are never run again.
    pub fn is_safe_to_repeat(&self) -> bool {
        matches!(
            self,
            Action::Goto { .. }
                | Action::Hover { .. }
                | Action::Scroll { .. }
                | Action::Text { .. }
                | Action::Read { .. }
                | Action::Extract { .. }
                | Action::Screenshot { .. }
                | Action::Wait { .. }
                | Action::Snapshot { .. }
        )
    }

    /// The action's name, as agents write it.
    pub fn name(&self) -> &'static str {
        match self {
            Action::Goto { .. } => "goto",
            Action::Click { .. } => "click",
            Action::Drag { .. } => "drag",
            Action::Paste { .. } => "paste",
            Action::Type { .. } => "type",
            Action::Select { .. } => "select",
            Action::Upload { .. } => "upload",
            Action::Hover { .. } => "hover",
            Action::Download { .. } => "download",
            Action::Press { .. } => "press",
            Action::Scroll { .. } => "scroll",
            Action::Evaluate { .. } => "evaluate",
            Action::Text { .. } => "text",
            Action::Read { .. } => "read",
            Action::Back => "back",
            Action::Extract { .. } => "extract",
            Action::Repeat { .. } => "repeat",
            Action::Each { .. } => "each",
            Action::Screenshot { .. } => "screenshot",
            Action::Viewport { .. } => "viewport",
            Action::Wait { .. } => "wait",
            Action::Snapshot { .. } => "snapshot",
            Action::Console { .. } => "console",
            Action::Network { .. } => "network",
            Action::Status { .. } => "status",
            Action::Handoff { .. } => "handoff",
            Action::Dialog { .. } => "dialog",
        }
    }
}

/// How an `each` step opens an item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EachOpen {
    /// `page` when every item is a link, else `click`.
    #[default]
    Auto,
    /// Follows each link in a second page and closes it after, so the list
    /// page stays as it was, search results and all.
    #[serde(alias = "tab", alias = "new", alias = "new_page")]
    Page,
    /// Follows each link in the list's own page, then goes back to the list
    /// address at the end.
    #[serde(alias = "follow", alias = "same_page")]
    Same,
    /// Clicks each item in place, for rows that open a panel or a dialog,
    /// or links run by script.
    Click,
}

/// When a `repeat` or `each` stops. Any field that holds stops it; targets are written
/// as in actions.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Until {
    /// The target is missing or hidden.
    #[serde(default)]
    pub gone: Option<String>,
    /// The target is disabled, missing or hidden: a Next button on the last page.
    #[serde(default)]
    pub disabled: Option<String>,
    /// The target is on the page and visible.
    #[serde(default)]
    pub visible: Option<String>,
    /// The page text contains this.
    #[serde(default)]
    pub text: Option<String>,
}

#[cfg(test)]
mod tests {
    #[test]
    fn bare_hosts_get_a_scheme() {
        use super::with_scheme;
        assert_eq!(
            with_scheme("news.ycombinator.com"),
            "https://news.ycombinator.com"
        );
        assert_eq!(
            with_scheme("en.wikipedia.org/wiki/Rust"),
            "https://en.wikipedia.org/wiki/Rust"
        );
        assert_eq!(
            with_scheme("localhost:8765/a.html"),
            "http://localhost:8765/a.html"
        );
        assert_eq!(with_scheme("127.0.0.1:9000"), "http://127.0.0.1:9000");
        for kept in [
            "https://x.dev/",
            "http://a.b",
            "about:blank",
            "data:text/html,<p>",
            "file:///tmp/a.html",
        ] {
            assert_eq!(with_scheme(kept), kept);
        }
        assert_eq!(with_scheme("not a url"), "not a url");
    }

    use super::*;

    #[test]
    fn a_status_step_reads_from_a_plan() {
        let step: crate::Step = serde_json::from_str(
            r#"{ "action": "status", "state": "waiting", "message": "Click Create" }"#,
        )
        .unwrap();
        assert!(matches!(
            step.action,
            Action::Status { state: StatusState::Waiting, message: Some(ref m) } if m == "Click Create"
        ));
        let idle: Action =
            serde_json::from_str(r#"{ "action": "status", "state": "idle" }"#).unwrap();
        assert!(matches!(
            idle,
            Action::Status {
                state: StatusState::Idle,
                message: None
            }
        ));
        assert!(
            serde_json::from_str::<Action>(r#"{ "action": "status", "state": "busy" }"#).is_err()
        );
    }

    #[test]
    fn a_handoff_step_reads_from_a_plan() {
        let step: crate::Step = serde_json::from_str(
            r#"{ "action": "handoff", "message": "Sign in", "until_url": "*/account*" }"#,
        )
        .unwrap();
        assert!(matches!(
            step.action,
            Action::Handoff { ref message, until_url: Some(ref url), until: None, timeout_ms: None }
                if message == "Sign in" && url == "*/account*"
        ));
    }

    #[test]
    fn a_dialog_step_reads_from_a_plan() {
        let step: crate::Step =
            serde_json::from_str(r#"{ "action": "dialog", "answer": "accept", "text": "Ana" }"#)
                .unwrap();
        assert!(matches!(
            step.action,
            Action::Dialog { answer: DialogAnswer::Accept, text: Some(ref t) } if t == "Ana"
        ));
        assert!(
            serde_json::from_str::<Action>(r#"{ "action": "dialog", "answer": "ok" }"#).is_err()
        );
        assert_eq!("dismiss".parse::<DialogAnswer>(), Ok(DialogAnswer::Dismiss));
    }

    #[test]
    fn states_parse_from_the_command_line() {
        for state in [
            StatusState::Working,
            StatusState::Waiting,
            StatusState::Idle,
        ] {
            assert_eq!(state.as_str().parse::<StatusState>(), Ok(state));
        }
        assert!("Working".parse::<StatusState>().is_err());
    }
}
