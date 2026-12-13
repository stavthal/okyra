use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

use crate::relay::{self, Relay, RelayLimits};
use crate::{Connection, Error, Result};

/// Checked in order when `OKYRA_CHROME` is not set. Any Chromium build speaks CDP.
#[cfg(target_os = "macos")]
const CANDIDATES: &[&str] = &[
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
];

/// Debian and Ubuntu packages, Google's own packages, snap, Brave and Edge.
#[cfg(not(target_os = "macos"))]
const CANDIDATES: &[&str] = &[
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
    "/usr/bin/google-chrome",
    "/usr/bin/google-chrome-stable",
    "/opt/google/chrome/chrome",
    "/snap/bin/chromium",
    "/usr/bin/brave-browser",
    "/usr/bin/microsoft-edge",
];

/// A first start on a cold machine (fresh CI runner, new install) can take
/// over 20 s. A browser that crashes closes stderr and fails at once, so the
/// long wait only applies to one that is slow, not to one that is broken.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
const EXIT_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a browser with a kept profile gets to shut down cleanly.
const KEPT_EXIT_TIMEOUT: Duration = Duration::from_secs(5);
/// An attach waits while the browser asks the user to allow it; give them
/// time to click, then say so instead of hanging.
const ATTACH_TIMEOUT: Duration = Duration::from_secs(120);

pub fn find_chromium() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("OKYRA_CHROME") {
        return Some(PathBuf::from(path));
    }
    CANDIDATES.iter().map(PathBuf::from).find(|p| p.exists())
}

#[derive(Debug, Clone)]
pub struct LaunchOptions {
    pub executable: Option<PathBuf>,
    pub headless: bool,
    /// A running browser to attach to instead of starting one: `brave`,
    /// `chrome`, `edge`, `chromium`, a user data folder, a `ws://` URL, or
    /// `extension[:port]` for the okyra extension's relay.
    /// The CLI fills it from `OKYRA_CONNECT`; the library never reads the
    /// environment, so tests and library callers cannot attach by accident.
    pub connect: Option<String>,
    /// How long each CDP call waits for its reply; None for the default,
    /// [`crate::DEFAULT_CALL_TIMEOUT`].
    pub call_timeout: Option<Duration>,
    /// A profile folder that outlives the browser, so cookies and logins
    /// survive a restart. None starts each browser with a throwaway profile.
    pub user_data_dir: Option<PathBuf>,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            executable: None,
            headless: true,
            connect: None,
            call_timeout: None,
            user_data_dir: None,
        }
    }
}

/// A browser process okyra started, plus its CDP connection.
///
/// Either a browser okyra started with a throwaway profile, so it never
/// touches the user's own browser data, or the user's running browser it
/// attached to. Dropping a started one kills it and deletes the profile; an
/// attached one keeps running.
pub struct Browser {
    pub connection: Connection,
    pub ws_url: String,
    child: Option<Child>,
    _profile: Option<TempDir>,
    /// The profile is kept, so the browser gets to shut down and write its
    /// cookies before it is killed.
    keeps_profile: bool,
    /// `close` asked the browser to quit; dropping waits for it to finish.
    closing: std::sync::atomic::AtomicBool,
    _relay: Option<Relay>,
}

impl Browser {
    /// True for a browser okyra attached to rather than started.
    pub fn is_attached(&self) -> bool {
        self.child.is_none()
    }

    /// Asks a browser okyra started with a kept profile to quit the normal
    /// way (`Browser.close`), which writes its cookie store; a signal can
    /// end it before the last logins are saved. Waits for the socket to
    /// close, then dropping waits for the process. Others are left to drop.
    pub async fn close(&self) {
        if self.child.is_none() || !self.keeps_profile {
            return;
        }
        self.closing
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = self
            .connection
            .call("Browser.close", serde_json::json!({}))
            .await;
        let deadline = std::time::Instant::now() + KEPT_EXIT_TIMEOUT;
        while self.connection.is_alive() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    pub async fn launch(options: LaunchOptions) -> Result<Self> {
        let deadline = options.call_timeout.unwrap_or(crate::DEFAULT_CALL_TIMEOUT);
        let mut browser = Self::start(options).await?;
        browser.connection = browser.connection.clone().with_deadline(deadline);
        Ok(browser)
    }

    async fn start(options: LaunchOptions) -> Result<Self> {
        let connect = options.connect.filter(|c| !c.is_empty());
        if let Some(target) = connect {
            if let Some(port) = relay::port(&target)? {
                return Self::through_extension(port).await;
            }
            return Self::attach(&target).await;
        }
        let executable = options
            .executable
            .or_else(find_chromium)
            .ok_or(Error::NoChromium)?;
        let (profile, kept) = match options.user_data_dir {
            Some(dir) => {
                std::fs::create_dir_all(&dir).map_err(Error::Launch)?;
                (None, Some(dir))
            }
            None => {
                let temp = tempfile::Builder::new()
                    .prefix("okyra-profile-")
                    .tempdir()
                    .map_err(Error::Launch)?;
                (Some(temp), None)
            }
        };
        let dir = kept
            .as_deref()
            .or(profile.as_ref().map(TempDir::path))
            .expect("one profile folder");

        let mut child = spawn(&executable, dir, options.headless)?;
        let stderr = child.stderr.take().ok_or(Error::NoDevToolsUrl)?;
        let ws_url = tokio::time::timeout(STARTUP_TIMEOUT, devtools_url(stderr))
            .await
            .map_err(|_| Error::Timeout(STARTUP_TIMEOUT))??;
        let connection = Connection::connect(&ws_url).await?;

        Ok(Self {
            connection,
            ws_url,
            child: Some(child),
            keeps_profile: kept.is_some(),
            closing: Default::default(),
            _profile: profile,
            _relay: None,
        })
    }

    /// Connects to a browser the user already runs, signed in as they are.
    /// It must allow remote debugging (chrome://inspect/#remote-debugging),
    /// which writes the address to `DevToolsActivePort` in its data folder.
    async fn attach(target: &str) -> Result<Self> {
        let ws_url = if target.starts_with("ws://") {
            target.to_owned()
        } else {
            active_port_url(&user_data_dir(target))?
        };
        let connection = tokio::time::timeout(ATTACH_TIMEOUT, Connection::connect(&ws_url))
            .await
            .map_err(|_| Error::NotAllowed(ATTACH_TIMEOUT))??;
        Ok(Self {
            connection,
            ws_url,
            child: None,
            keeps_profile: false,
            closing: Default::default(),
            _profile: None,
            _relay: None,
        })
    }

    /// Lets the okyra extension in the user's browser connect and relay CDP
    /// through `chrome.debugger`, so the browser needs no debugging port and
    /// asks nothing. Returns at once; calls wait for the extension.
    async fn through_extension(port: u16) -> Result<Self> {
        let token = relay::token_path()
            .and_then(|path| relay::load_or_create_token(&path))
            .map_err(Error::Token)?;
        let relay = Relay::listen(port, token, RelayLimits::default()).await?;
        Ok(Self {
            connection: relay.connection.clone(),
            ws_url: format!("ws://{}", relay.addr),
            child: None,
            keeps_profile: false,
            closing: Default::default(),
            _profile: None,
            _relay: Some(relay),
        })
    }
}

/// The data folder of a browser by short name, or the target as a path.
fn user_data_dir(target: &str) -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let known = if cfg!(target_os = "macos") {
        match target {
            "brave" => Some("Library/Application Support/BraveSoftware/Brave-Browser"),
            "chrome" => Some("Library/Application Support/Google/Chrome"),
            "edge" => Some("Library/Application Support/Microsoft Edge"),
            "chromium" => Some("Library/Application Support/Chromium"),
            _ => None,
        }
    } else {
        match target {
            "brave" => Some(".config/BraveSoftware/Brave-Browser"),
            "chrome" => Some(".config/google-chrome"),
            "edge" => Some(".config/microsoft-edge"),
            "chromium" => Some(".config/chromium"),
            _ => None,
        }
    };
    known.map_or_else(|| PathBuf::from(target), |dir| home.join(dir))
}

/// `DevToolsActivePort` holds the port on line one and the browser's
/// WebSocket path on line two. It is rewritten on every browser start.
fn active_port_url(dir: &Path) -> Result<String> {
    let file = dir.join("DevToolsActivePort");
    let text = std::fs::read_to_string(&file).map_err(|_| Error::NotDebuggable(file.clone()))?;
    let mut lines = text.lines();
    match (lines.next(), lines.next()) {
        (Some(port), Some(path)) if !port.trim().is_empty() => {
            Ok(format!("ws://127.0.0.1:{}{}", port.trim(), path.trim()))
        }
        _ => Err(Error::NotDebuggable(file)),
    }
}

impl Drop for Browser {
    /// Kills the browser and waits for it to exit before the profile is
    /// deleted; deleting first races the dying browser, which on Linux
    /// writes the profile back.
    fn drop(&mut self) {
        let Some(child) = &mut self.child else {
            return;
        };
        let closing = self.closing.load(std::sync::atomic::Ordering::Relaxed);
        if self.keeps_profile && (closing || terminate(child)) {
            // A kept profile gets a clean shutdown, which writes the cookie
            // store; a kill could lose the last logins.
            let deadline = std::time::Instant::now() + KEPT_EXIT_TIMEOUT;
            while matches!(child.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
        }
        if child.start_kill().is_err() {
            return;
        }
        let deadline = std::time::Instant::now() + EXIT_TIMEOUT;
        while matches!(child.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Asks the browser to quit (SIGTERM), as closing its window would. True
/// when the signal was sent.
fn terminate(child: &Child) -> bool {
    let Some(pid) = child.id() else {
        return false;
    };
    std::process::Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status()
        .is_ok_and(|s| s.success())
}

fn spawn(executable: &Path, profile: &Path, headless: bool) -> Result<Child> {
    let mut cmd = Command::new(executable);
    cmd.arg("--remote-debugging-port=0")
        .arg(format!("--user-data-dir={}", profile.display()))
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-sync",
            "about:blank",
        ]);
    if no_sandbox() {
        // Containers usually block the namespaces the Chromium sandbox needs,
        // and Chromium refuses to run as root with the sandbox on. Opt in only.
        cmd.arg("--no-sandbox");
    }
    if cfg!(target_os = "linux") {
        // Docker gives /dev/shm 64 MB, which crashes tabs on heavy pages.
        cmd.arg("--disable-dev-shm-usage");
    }
    if headless {
        // The headless default is about 756 by 475, which gets the mobile or
        // collapsed layout on many sites. Agents should see the desktop one.
        cmd.args(["--headless=new", "--window-size=1280,900"]);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(Error::Launch)
}

/// `OKYRA_NO_SANDBOX=1` turns the Chromium sandbox off, for containers only.
fn no_sandbox() -> bool {
    std::env::var_os("OKYRA_NO_SANDBOX").is_some_and(|v| v == "1")
}

/// Chromium prints `DevTools listening on ws://...` to stderr once ready.
async fn devtools_url(stderr: tokio::process::ChildStderr) -> Result<String> {
    let mut lines = BufReader::new(stderr).lines();
    let mut sandbox_failed = false;
    let mut last_line = None;
    while let Some(line) = lines.next_line().await.map_err(Error::Launch)? {
        if let Some(url) = line.strip_prefix("DevTools listening on ") {
            let url = url.trim().to_owned();
            // Keep draining stderr so the browser never blocks on a full pipe.
            tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
            return Ok(url);
        }
        sandbox_failed |= line.contains("--no-sandbox") || line.contains("No usable sandbox");
        if !line.trim().is_empty() {
            last_line = Some(line);
        }
    }
    Err(match (sandbox_failed, last_line) {
        (true, _) => Error::NoSandbox,
        (false, Some(line)) => Error::Exited(line),
        (false, None) => Error::NoDevToolsUrl,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_port_file_gives_the_browser_websocket() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            active_port_url(dir.path()),
            Err(Error::NotDebuggable(_))
        ));
        std::fs::write(
            dir.path().join("DevToolsActivePort"),
            "9222\n/devtools/browser/abc\n",
        )
        .unwrap();
        assert_eq!(
            active_port_url(dir.path()).unwrap(),
            "ws://127.0.0.1:9222/devtools/browser/abc"
        );
    }

    #[test]
    fn short_names_map_to_data_folders_and_paths_pass_through() {
        assert!(user_data_dir("brave").ends_with("Brave-Browser"));
        assert_eq!(user_data_dir("/tmp/profile"), PathBuf::from("/tmp/profile"));
    }
}
