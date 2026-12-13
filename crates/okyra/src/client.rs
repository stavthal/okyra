//! Talks to the daemon, starting it when nothing is listening.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

use crate::protocol::{Call, Request, Response, log_path};

const START_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Client {
    lines: Lines<BufReader<OwnedReadHalf>>,
    write: OwnedWriteHalf,
}

/// Where a call goes. Desktop steps go to the daemon inside
/// `Okyra Helper.app` when it is installed: macOS gives the Accessibility
/// grant to that signed app, which keeps it across rebuilds, while the
/// main daemon borrows the grant of whatever started it (a terminal, the
/// `claude` binary, whose path changes on every update).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Main(PathBuf),
    Helper { socket: PathBuf, app: PathBuf },
}

impl Route {
    pub fn for_request(main: &Path, request: &Request) -> Self {
        Self::pick(main, request, helper_app())
    }

    fn pick(main: &Path, request: &Request, helper: Option<PathBuf>) -> Self {
        match (request, helper) {
            (Request::App { .. } | Request::Doctor { .. }, Some(app)) => Route::Helper {
                socket: helper_socket(main),
                app,
            },
            _ => Route::Main(main.to_path_buf()),
        }
    }

    pub fn socket(&self) -> &Path {
        match self {
            Route::Main(socket) | Route::Helper { socket, .. } => socket,
        }
    }
}

/// `okyra.sock` becomes `okyra-helper.sock`, beside it.
fn helper_socket(main: &Path) -> PathBuf {
    let stem = main
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "okyra".into());
    main.with_file_name(format!("{stem}-helper.sock"))
}

/// The installed helper app: `OKYRA_HELPER`, else
/// `~/Applications/Okyra Helper.app`. `OKYRA_HELPER=` (empty) turns it off.
pub fn helper_app() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let path = match std::env::var_os("OKYRA_HELPER") {
        Some(v) if v.is_empty() => return None,
        Some(v) => PathBuf::from(v),
        None => PathBuf::from(std::env::var_os("HOME")?).join("Applications/Okyra Helper.app"),
    };
    path.join("Contents/MacOS/okyra-helper")
        .is_file()
        .then_some(path)
}

impl Client {
    /// Connects where the route says, starting that daemon if none runs.
    pub async fn connect_route(route: &Route) -> std::io::Result<Self> {
        match route {
            Route::Main(socket) => Self::connect_or_start(socket).await,
            Route::Helper { socket, app } => {
                if let Ok(stream) = UnixStream::connect(socket).await {
                    return Ok(Self::new(stream));
                }
                spawn_helper(app, socket)?;
                Self::wait_for(socket).await
            }
        }
    }

    /// Connects, starting a daemon first if none is running.
    pub async fn connect_or_start(socket: &Path) -> std::io::Result<Self> {
        if let Ok(stream) = UnixStream::connect(socket).await {
            return Ok(Self::new(stream));
        }
        spawn_daemon()?;
        Self::wait_for(socket).await
    }

    async fn wait_for(socket: &Path) -> std::io::Result<Self> {
        let deadline = Instant::now() + START_TIMEOUT;
        loop {
            match UnixStream::connect(socket).await {
                Ok(stream) => return Ok(Self::new(stream)),
                Err(err) if Instant::now() >= deadline => {
                    return Err(std::io::Error::new(
                        err.kind(),
                        format!(
                            "daemon did not start, see {}",
                            socket.with_extension("log").display()
                        ),
                    ));
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        }
    }

    /// Connects only if a daemon is already running.
    pub async fn connect(socket: &Path) -> std::io::Result<Self> {
        UnixStream::connect(socket).await.map(Self::new)
    }

    fn new(stream: UnixStream) -> Self {
        let (read, write) = stream.into_split();
        Self {
            lines: BufReader::new(read).lines(),
            write,
        }
    }

    pub async fn send(&mut self, call: &Call) -> std::io::Result<Response> {
        let mut out = serde_json::to_vec(call)?;
        out.push(b'\n');
        self.write.write_all(&out).await?;
        let line = self.lines.next_line().await?.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "daemon closed the connection",
            )
        })?;
        Ok(serde_json::from_str(&line)?)
    }
}

/// Starts the helper's daemon through LaunchServices (`open`), so macOS
/// treats the helper app as its own responsible process and checks the
/// helper's grant, not the grant of whoever called okyra.
fn spawn_helper(app: &Path, socket: &Path) -> std::io::Result<()> {
    let log = socket.with_extension("log");
    let status = std::process::Command::new("/usr/bin/open")
        .arg("-n")
        .arg("-g")
        .arg("-j")
        .arg("--stderr")
        .arg(&log)
        .arg("--env")
        .arg(format!("OKYRA_SOCKET={}", socket.display()))
        .arg("-a")
        .arg(app)
        .args(["--args", "daemon"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "could not start {}",
            app.display()
        )))
    }
}

/// Starts `okyra daemon` detached in its own process group, so it outlives
/// this CLI call and a Ctrl+C in the terminal does not reach it.
fn spawn_daemon() -> std::io::Result<()> {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path())?;
    let mut daemon = std::process::Command::new(std::env::current_exe()?);
    daemon.arg("daemon");
    // Agents start the daemon on their own; this lets a person watch it.
    if std::env::var_os("OKYRA_HEADFUL").is_some_and(|v| v == "1") {
        daemon.arg("--headful");
    }
    daemon
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .process_group(0)
        .spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_steps_go_to_the_helper_when_it_is_installed() {
        let main = Path::new("/tmp/okyra.sock");
        let app = Request::App {
            app: "Mail".into(),
            steps: vec![],
            apps: None,
        };
        let helper = Some(PathBuf::from("/Users/a/Applications/Okyra Helper.app"));
        assert_eq!(
            Route::pick(main, &app, helper.clone()),
            Route::Helper {
                socket: PathBuf::from("/tmp/okyra-helper.sock"),
                app: helper.clone().unwrap(),
            }
        );
        assert_eq!(
            Route::pick(main, &Request::Doctor { fix: false }, helper.clone()).socket(),
            Path::new("/tmp/okyra-helper.sock")
        );
        // Browser calls stay on the main daemon, which has the browser.
        assert_eq!(
            Route::pick(main, &Request::Pages, helper),
            Route::Main(main.into())
        );
        // No helper: everything goes to the main daemon.
        assert_eq!(Route::pick(main, &app, None), Route::Main(main.into()));
    }

    #[test]
    fn a_bench_socket_gets_its_own_helper_socket() {
        assert_eq!(
            helper_socket(Path::new("/tmp/okyra-bench.sock")),
            PathBuf::from("/tmp/okyra-bench-helper.sock")
        );
    }
}
