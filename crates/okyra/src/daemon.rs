//! The long lived process that owns the browser session.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use okyra_desktop::Desktop;
use okyra_engine::{Link, Session, SessionOptions};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::watch;

use crate::protocol::{Call, DEFAULT_PAGE, Request, Response};

/// How long a new daemon waits for an old one that is still exiting.
const LOCK_WAIT: Duration = Duration::from_secs(3);

/// How long an agent may make no call before its tabs close.
const TAB_IDLE: Duration = Duration::from_secs(30 * 60);

/// `OKYRA_TAB_IDLE_SECS`, else 30 minutes; 0 keeps tabs until closed.
fn tab_idle() -> Option<Duration> {
    let secs = std::env::var("OKYRA_TAB_IDLE_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(TAB_IDLE, Duration::from_secs);
    (!secs.is_zero()).then_some(secs)
}

const DEAD_LINK: &str = "the daemon answers, but the browser did not; the link is dead and \
                         the next call reattaches on its own";

struct State {
    session: Session,
    /// The AX worker for native apps. Its thread starts with the daemon and
    /// holds every AX handle, so refs live as long as the daemon.
    desktop: Desktop,
    /// The running browser this daemon attaches to, if any; agents check it
    /// to reuse the daemon instead of restarting it.
    connect: Option<String>,
    /// The browser profile tabs open in, so agents can check it is theirs.
    profile: Option<String>,
    started: Instant,
    /// Requests being served right now, across every client.
    in_flight: AtomicUsize,
    /// Milliseconds since `started` at the last request's start or end,
    /// for the idle exit.
    last_activity: AtomicU64,
    shutdown: watch::Sender<bool>,
}

impl State {
    fn touch(&self) {
        let now = self.started.elapsed().as_millis() as u64;
        self.last_activity.store(now, Ordering::Relaxed);
    }

    /// Zero while a call runs: a handoff may wait longer than the idle time.
    fn idle_for(&self) -> Duration {
        if self.in_flight.load(Ordering::SeqCst) > 0 {
            return Duration::ZERO;
        }
        let last = Duration::from_millis(self.last_activity.load(Ordering::Relaxed));
        self.started.elapsed().saturating_sub(last)
    }
}

pub async fn run(
    socket: &Path,
    mut options: SessionOptions,
    idle_timeout: Duration,
) -> std::io::Result<()> {
    // Held for the daemon's whole life: two clients that both found no
    // daemon start two, and only one may take the socket and the browser.
    let _lock = take_lock(socket).await?;
    // Nothing answered, so any file left there is stale.
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket)?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;

    // An attached browser outlives the daemon, and so do its tabs: keep
    // them on disk so the next daemon takes them back.
    if options.connect.is_some() {
        options.registry = Some(socket.with_extension("tabs.json"));
    }
    let (shutdown, mut stopping) = watch::channel(false);
    let state = Arc::new(State {
        connect: options.connect.clone(),
        profile: options.profile.clone(),
        in_flight: AtomicUsize::new(0),
        session: Session::new(options),
        desktop: Desktop::start(),
        started: Instant::now(),
        last_activity: AtomicU64::new(0),
        shutdown,
    });

    if let Some(idle) = tab_idle() {
        tokio::spawn(close_idle_tabs(Arc::downgrade(&state), idle));
    }
    let mut sigterm = signal(SignalKind::terminate())?;
    let mut sigint = signal(SignalKind::interrupt())?;
    let mut idle_check = tokio::time::interval(Duration::from_secs(5));

    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                tokio::spawn(serve(stream, state.clone()));
            }
            _ = idle_check.tick() => {
                if state.idle_for() >= idle_timeout {
                    break;
                }
            }
            _ = stopping.changed() => break,
            _ = sigterm.recv() => break,
            _ = sigint.recv() => break,
        }
    }

    let _ = std::fs::remove_file(socket);
    state.session.shutdown().await;
    // Dropping the state drops the session. That kills a browser okyra
    // started; an attached browser keeps running with all its tabs.
    Ok(())
}

/// Closes the tabs of agents that went quiet, until the daemon ends. It
/// holds the state weakly so the browser still goes with the daemon.
async fn close_idle_tabs(state: std::sync::Weak<State>, idle: Duration) {
    let mut tick =
        tokio::time::interval((idle / 4).clamp(Duration::from_secs(1), Duration::from_secs(30)));
    loop {
        tick.tick().await;
        let Some(state) = state.upgrade() else {
            return;
        };
        for (agent, page) in state.session.close_idle(idle).await {
            let agent = agent.unwrap_or_default();
            eprintln!(
                "okyra: closed page {page} of agent {agent}, idle {}s",
                idle.as_secs()
            );
        }
    }
}

fn already_running(socket: &Path) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::AddrInUse,
        format!("a okyra daemon is already running on {}", socket.display()),
    )
}

/// Takes the daemon lock next to the socket. A daemon that answers wins at
/// once; one that holds the lock without answering is starting or exiting,
/// so this waits a little for it.
async fn take_lock(socket: &Path) -> std::io::Result<std::fs::File> {
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(socket.with_extension("lock"))?;
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        if UnixStream::connect(socket).await.is_ok() {
            return Err(already_running(socket));
        }
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(std::fs::TryLockError::WouldBlock) => return Err(already_running(socket)),
            Err(std::fs::TryLockError::Error(err)) => return Err(err),
        }
    }
}

/// Counts a request as running until it is dropped.
struct InFlight<'a>(&'a AtomicUsize);

impl<'a> InFlight<'a> {
    fn start(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count)
    }
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

async fn serve(stream: UnixStream, state: Arc<State>) {
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    // A line that came in while a call ran; clients wait for each reply, so
    // this is only a guard.
    let mut early: Option<String> = None;
    loop {
        let line = match early.take() {
            Some(line) => line,
            None => match lines.next_line().await {
                Ok(Some(line)) => line,
                _ => break,
            },
        };
        state.touch();
        let response = match serde_json::from_str::<Call>(&line) {
            Ok(call) => {
                let _running = InFlight::start(&state.in_flight);
                let session = &state.session;
                let agent = call.agent.clone();
                let work = session.as_agent(agent, handle(&state, call));
                tokio::pin!(work);
                // A client that hangs up (a killed agent command) ends its
                // call, so a handoff does not wait hours for nobody.
                let result = loop {
                    tokio::select! {
                        result = &mut work => break Some(result),
                        next = lines.next_line(), if early.is_none() => match next {
                            Ok(Some(line)) => early = Some(line),
                            _ => break None,
                        },
                    }
                };
                let Some(result) = result else { break };
                Response::from_result(result)
            }
            Err(err) => Response::from_result(Err(format!("bad request: {err}"))),
        };
        state.touch();
        let mut out = serde_json::to_vec(&response).expect("response serializes");
        out.push(b'\n');
        if write.write_all(&out).await.is_err() {
            break;
        }
    }
}

/// Serves one call, inside `Session::as_agent` for the caller's agent.
async fn handle(state: &State, call: Call) -> Result<Value, String> {
    let agent = call.agent;
    match call.request {
        // Both make a real round trip to the browser once one is linked, so
        // a dead socket shows here instead of in the next agent call.
        Request::Ping => match state.session.health().await {
            Link::Dead => Err(DEAD_LINK.to_owned()),
            Link::Idle | Link::Ok(_) => Ok(json!("pong")),
        },
        Request::Status => {
            let link = state.session.health().await;
            let agents: Vec<Value> = state
                .session
                .owners()
                .await
                .into_iter()
                .map(|(agent, pages)| json!({ "agent": agent, "pages": pages }))
                .collect();
            Ok(json!({
                "pid": std::process::id(),
                "version": env!("CARGO_PKG_VERSION"),
                "uptime_ms": state.started.elapsed().as_millis() as u64,
                "browser_started": state.session.browser_started(),
                "connect": state.connect,
                "link": link.as_str(),
                "link_ms": match link {
                    Link::Ok(took) => Some(took.as_millis() as u64),
                    Link::Idle | Link::Dead => None,
                },
                "repairs": state.session.repairs(),
                "profile": state.profile,
                "filter": state.session.filter_lists().describe(),
                "you": agent,
                "agents": agents,
                // Not counting this status call.
                "calls_running": state.in_flight.load(Ordering::SeqCst).saturating_sub(1),
            }))
        }
        Request::Version => state.session.version().await.map_err(|e| e.to_string()),
        Request::Shutdown { force } => {
            if !force && let Some(reason) = stop_blocker(state, agent.as_deref()).await {
                return Err(reason);
            }
            let _ = state.shutdown.send(true);
            Ok(json!("stopping"))
        }
        Request::Pages => state
            .session
            .pages()
            .await
            .map(|pages| json!(pages))
            .map_err(|e| e.to_string()),
        Request::Close { all: true, .. } => state
            .session
            .close_all()
            .await
            .map(|closed| json!({ "closed": closed }))
            .map_err(|e| e.to_string()),
        Request::Close { page, .. } => state
            .session
            .close(&page)
            .await
            .map(|()| Value::Null)
            .map_err(|e| e.to_string()),
        Request::Plan(plan) => {
            let result = state.session.run_plan(&plan, DEFAULT_PAGE).await;
            Ok(serde_json::to_value(result).expect("plan result serializes"))
        }
        Request::Act {
            page,
            group,
            action,
        } => state
            .session
            .in_group(group, state.session.run(&page, &action))
            .await
            .map_err(|e| e.to_string()),
        Request::App { app, steps, apps } => state
            .desktop
            .run_steps(&app, steps, apps)
            .await
            .map(Value::from),
        Request::Doctor { fix } => {
            let mut facts = doctor(fix);
            let others = state.in_flight.load(Ordering::SeqCst).saturating_sub(1);
            let restart = restart_after_doctor(
                facts["in_helper"] == true,
                facts["accessibility"] == true,
                others,
            );
            if restart {
                let _ = state.shutdown.send(true);
            }
            facts["restarting"] = json!(restart);
            Ok(facts)
        }
    }
}

/// The desktop facts of this daemon's own process: the grant is checked
/// for this process, so the answer is only true for the daemon that runs
/// the AX worker.
fn doctor(fix: bool) -> Value {
    let exe = std::env::current_exe().ok();
    let in_helper = exe
        .as_ref()
        .is_some_and(|p| p.to_string_lossy().contains(".app/Contents/MacOS/"));
    let mut trusted = okyra_desktop::is_trusted();
    let mut opened_settings = false;
    if fix && !trusted && okyra_desktop::ensure_supported().is_ok() {
        trusted = okyra_desktop::ask_for_trust();
        opened_settings = std::process::Command::new("/usr/bin/open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .status()
            .is_ok_and(|s| s.success());
    }
    json!({
        "desktop_supported": okyra_desktop::ensure_supported().is_ok(),
        "accessibility": trusted,
        "process": exe.map(|p| p.display().to_string()),
        "in_helper": in_helper,
        "pid": std::process::id(),
        "opened_settings": opened_settings,
    })
}

/// A running process can keep its first `AXIsProcessTrusted` answer, so a
/// helper started before the switch was flipped says off. An untrusted
/// helper can do no desktop work, so it exits after doctor answers and the
/// next call starts a fresh one. It stays up while other calls run.
fn restart_after_doctor(in_helper: bool, trusted: bool, others_running: usize) -> bool {
    in_helper && !trusted && others_running == 0
}

/// Why `okyra stop` would break someone else's work, if it would: another
/// call is running, or pages of another agent (or of callers that name no
/// agent) are open. A forced stop still keeps attached tabs on disk.
async fn stop_blocker(state: &State, agent: Option<&str>) -> Option<String> {
    let running = state.in_flight.load(Ordering::SeqCst).saturating_sub(1);
    let others: Vec<String> = state
        .session
        .owners()
        .await
        .into_iter()
        .filter(|(owner, _)| agent.is_none() || owner.as_deref() != agent)
        .map(|(owner, pages)| {
            let pages = pages.into_iter().collect::<Vec<_>>().join(", ");
            match owner {
                Some(owner) => format!("agent {owner}: {pages}"),
                None => format!("no agent: {pages}"),
            }
        })
        .collect();
    if running == 0 && others.is_empty() {
        return None;
    }
    let mut busy = Vec::new();
    if running > 0 {
        busy.push(format!("{running} other call(s) running"));
    }
    if !others.is_empty() {
        busy.push(format!("pages open for {}", others.join("; ")));
    }
    Some(format!(
        "not stopping: this daemon serves other work ({}). Stopping breaks their calls. \
         Close your own pages with `okyra close`; a new okyra build needs no stop, the \
         next daemon start uses it. Use `okyra stop --force` only when nobody else works",
        busy.join("; ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_untrusted_helper_restarts_after_doctor_when_idle() {
        assert!(restart_after_doctor(true, false, 0));
        // Trusted, not the helper, or busy with another call: stay up.
        assert!(!restart_after_doctor(true, true, 0));
        assert!(!restart_after_doctor(false, false, 0));
        assert!(!restart_after_doctor(true, false, 1));
    }
}
