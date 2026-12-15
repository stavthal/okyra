//! okyra command line. Every command except `daemon` is a thin client: it
//! sends one request to the daemon, which holds the browser session.

mod client;
mod daemon;
mod mcp;
mod protocol;
mod setup;
mod skill;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};
use okyra_desktop::AppAction;
use okyra_engine::{
    Action, DialogAnswer, Plan, Profile, Ready, SessionOptions, StatusState, UploadVia, is_url,
};
use serde_json::Value;

use client::{Client, Route};
use protocol::{DEFAULT_PAGE, Request, env_agent, env_group, socket_path};

#[derive(Parser)]
#[command(name = "okyra", version, about = "Fast browser control for AI agents")]
struct Cli {
    /// Page label. Pages open on first use and stay open between calls.
    #[arg(long, short, global = true, default_value = DEFAULT_PAGE)]
    page: String,
    /// Tab group for the tabs this call opens or uses, in your own browser
    /// through the okyra extension. Defaults to OKYRA_GROUP, else one group
    /// per agent (OKYRA_AGENT, or the Claude Code or Hermes session).
    #[arg(long, global = true)]
    group: Option<String>,
    /// Print results as one line of JSON, for scripts. Without it page
    /// results print as plain text.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the daemon in the foreground. Clients start it on their own.
    Daemon {
        /// Show the browser window.
        #[arg(long)]
        headful: bool,
        /// Chromium based browser binary. Defaults to OKYRA_CHROME or a known install.
        #[arg(long)]
        chrome: Option<PathBuf>,
        /// Attach to a running browser instead: brave, chrome, edge, chromium,
        /// a user data folder or a ws:// URL. Defaults to OKYRA_CONNECT.
        #[arg(long)]
        connect: Option<String>,
        /// When attached, the browser profile to open tabs in: its folder
        /// (Profile 3) or its name (Work). Defaults to OKYRA_PROFILE.
        #[arg(long)]
        profile: Option<String>,
        /// Exit after this many idle seconds. Defaults to OKYRA_IDLE_SECS,
        /// else 1800, or a day when attached, since each new attach asks
        /// the user to allow it again.
        #[arg(long)]
        idle_secs: Option<u64>,
        /// Seconds each browser call waits for its reply. Defaults to
        /// OKYRA_CALL_TIMEOUT, else 30.
        #[arg(long)]
        call_timeout: Option<u64>,
        /// Keep the launched browser's profile in this folder, so cookies
        /// and logins survive a daemon restart. Defaults to
        /// OKYRA_USER_DATA_DIR, else a throwaway profile.
        #[arg(long)]
        user_data_dir: Option<PathBuf>,
    },
    /// Serve MCP over stdio for AI agents: `claude mcp add okyra -- okyra mcp`.
    Mcp,
    /// Drive a native Mac app through Accessibility:
    /// `okyra app Mail snapshot`. Needs the Accessibility permission.
    App {
        /// The app's name as the Dock shows it, or its bundle id.
        name: String,
        #[command(subcommand)]
        command: AppCommand,
    },
    /// Check what desktop control needs: the helper app and its
    /// Accessibility grant. --fix shows the macOS prompt and opens the
    /// settings pane; you flip the switch.
    Doctor {
        #[arg(long)]
        fix: bool,
    },
    /// Turn desktop control off for every agent on this Mac, or back on.
    /// Off stops every desktop action at once; browser control goes on.
    Desktop { state: OnOff },
    /// Add okyra to an agent in one step: its MCP server, through the
    /// agent's own CLI, and the skill. `okyra setup hermes`.
    Setup {
        agent: setup::Agent,
        /// Browser to drive, as OKYRA_CONNECT: extension, brave, chrome.
        /// Defaults to OKYRA_CONNECT in this shell, else okyra's own browser.
        #[arg(long)]
        connect: Option<String>,
        /// Browser profile to open tabs in, as OKYRA_PROFILE. Defaults to
        /// OKYRA_PROFILE in this shell.
        #[arg(long)]
        profile: Option<String>,
        /// Print the commands and change nothing.
        #[arg(long)]
        print: bool,
        /// Replace an okyra entry and a skill that are already there.
        #[arg(long)]
        force: bool,
    },
    /// Install or print the agent skill that teaches an agent to use okyra.
    Skill {
        #[command(subcommand)]
        command: SkillCommand,
    },
    /// Print the token the okyra extension needs (OKYRA_CONNECT=extension),
    /// making it on first use: `okyra extension-token | pbcopy`.
    ExtensionToken,
    /// Check the daemon answers and, once a browser is linked, that the
    /// browser does too. Fails when the link is dead. Does not start the browser.
    Ping,
    /// Daemon pid, uptime, agents, and the browser link: ok, dead or idle.
    /// With a state,
    /// shows the person in the page's tab what okyra does (extension mode):
    /// `okyra status waiting "Click Create"`, `okyra status idle`.
    Status {
        /// working, waiting or idle. Waiting stays until the next action.
        state: Option<StatusState>,
        /// The task while working, or what the person should do while waiting.
        message: Option<String>,
    },
    /// Browser name and protocol version. Starts the browser if needed.
    Version,
    /// Stop the daemon. An attached browser and its tabs stay open, and the
    /// next daemon takes the tabs back; a browser okyra started is closed.
    /// Refused while other agents have pages or calls running.
    Stop {
        /// Stop even when other agents are working.
        #[arg(long)]
        force: bool,
    },
    /// List your pages with their address and title. After a restart it
    /// takes back the tabs you had.
    #[command(visible_alias = "tabs")]
    Pages,
    /// Close a page, or with --all every page of yours.
    Close {
        #[arg(long)]
        all: bool,
    },
    /// Open a URL and wait for it to load.
    Goto {
        url: String,
        /// What the page blocks from now on: full (nothing), fast (ads,
        /// trackers, media, fonts) or reader (fast plus images and
        /// stylesheets). Default: the page's current one, at first OKYRA_FILTER
        /// or full.
        #[arg(long)]
        profile: Option<Profile>,
        /// When to return: load (load event, then settled) or dom (the DOM
        /// stopped changing). Default OKYRA_READY, else load.
        #[arg(long)]
        ready: Option<Ready>,
        /// With --ready dom: how long the DOM must not change. Default 300.
        #[arg(long)]
        quiet_ms: Option<u64>,
        /// With --ready dom: the cap on the whole wait. Default 8000.
        #[arg(long)]
        timeout_ms: Option<u64>,
    },
    /// Click an element: a snapshot ref, role and name, x,y point, or CSS selector.
    Click {
        target: String,
        /// Double click, as to open a file or select a word.
        #[arg(long)]
        double: bool,
        /// Right click, as to open a context menu.
        #[arg(long)]
        right: bool,
    },
    /// Drag one element onto another: cards, sortable rows, files to a folder.
    /// Targets take the same forms as click.
    Drag { from: String, to: String },
    /// Paste into a field or editor as Cmd+V would. --html pastes formatted
    /// content, such as a table into a rich editor, with plain text beside it.
    Paste {
        target: String,
        /// Plain text to paste. Made from --html when left out.
        #[arg(required_unless_present = "html")]
        text: Option<String>,
        #[arg(long)]
        html: Option<String>,
    },
    /// Replace the text in a field.
    Type { target: String, text: String },
    /// Attach files to a file input, its label or a box holding it, or drop
    /// them on a drop zone. A file may be an http(s) URL.
    Upload {
        target: String,
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Drop the files on the target, like dragging them in.
        #[arg(long, conflicts_with = "paste")]
        drop: bool,
        /// Paste the files into the target, like Cmd+V in a chat box.
        #[arg(long)]
        paste: bool,
    },
    /// Move the mouse over an element and print the text that appeared, such as a tooltip.
    Hover { target: String },
    /// Click an element that downloads a file; prints the saved path.
    Download {
        target: String,
        /// Folder to keep the file in. Default ~/Downloads.
        #[arg(long)]
        to: Option<PathBuf>,
        /// Give up after this many milliseconds. Default 60000.
        #[arg(long)]
        timeout_ms: Option<u64>,
    },
    /// Hand the page to the person for a sign in, 2FA or a CAPTCHA: shows
    /// the message with a Done button and waits until they click it, the
    /// address matches --until-url, or --until is on the page.
    Handoff {
        message: String,
        /// Finished once the address holds this, or matches it with * as a wildcard.
        #[arg(long)]
        until_url: Option<String>,
        /// Finished once this target is on the page, such as 'text "Welcome"'.
        #[arg(long)]
        until: Option<String>,
        /// Give up after this many milliseconds. Default 300000.
        #[arg(long)]
        timeout_ms: Option<u64>,
    },
    /// Answer the alert, confirm, prompt or leave page dialog an action
    /// opened. With none open, answers a dialog the next action opens.
    Dialog {
        /// accept (OK) or dismiss (Cancel).
        answer: DialogAnswer,
        /// Text to type into a prompt.
        #[arg(long)]
        text: Option<String>,
    },
    /// Pick a dropdown option by value or visible text.
    Select { target: String, value: String },
    /// Press a key: Enter, Tab, Escape, arrows, or one character.
    Press { key: String },
    /// Scroll the window by pixels, or an element into view with --to.
    Scroll {
        #[arg(default_value_t = 0.0, allow_negative_numbers = true)]
        dy: f64,
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        dx: f64,
        #[arg(long)]
        to: Option<String>,
    },
    /// Print the visible text of an element.
    Text { target: String },
    /// Print the page's main content as clean text: the article without
    /// menus, banners and footers, else the visible text.
    Read {
        /// Longest text printed. Default 20000.
        #[arg(long)]
        max_chars: Option<usize>,
    },
    /// Go back to the previous page, as the browser's Back button.
    Back,
    /// Print every match as JSON: table rows as cell arrays, list items as text.
    Extract {
        target: String,
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Run a plan: a JSON file (or - for stdin) with many steps, one call.
    Run { plan: PathBuf },
    /// Run JavaScript in the page and print the result.
    Eval { expression: String },
    /// Save a PNG screenshot and print its path. Image pixels are CSS
    /// pixels, so a point on it (420,260) works as a target. Give a target
    /// (as for click) to capture one element, then the path if you want
    /// one; a lone argument ending in .png or starting with / or ./ is the path.
    Screenshot {
        #[arg(num_args = 0..=2, value_names = ["TARGET", "PATH"])]
        args: Vec<String>,
        /// Draw each visible element's ref on the image and list the refs.
        #[arg(long)]
        annotate: bool,
        /// The whole page, not only what is on screen.
        #[arg(long)]
        full: bool,
    },
    /// Emulate a screen size, a phone and dark mode on the page until
    /// `viewport reset`: `viewport 390x844 --mobile --dark`. --mobile alone
    /// is a 390x844 phone. It stays across navigations.
    Viewport {
        /// WIDTHxHEIGHT in CSS pixels, or reset.
        size: Option<String>,
        /// Touch, a phone user agent and phone layout.
        #[arg(long)]
        mobile: bool,
        /// prefers-color-scheme: dark.
        #[arg(long)]
        dark: bool,
    },
    /// Wait until no requests run and the DOM is quiet, or sleep --ms.
    Wait {
        #[arg(long)]
        ms: Option<u64>,
        #[arg(long)]
        quiet_ms: Option<u64>,
        #[arg(long)]
        timeout_ms: Option<u64>,
    },
    /// Print what the page logged since the last call. The first call turns
    /// console capture on for the page; until then it stays off.
    Console {
        /// Only errors: console.error, uncaught errors, failed loads.
        #[arg(long)]
        errors: bool,
    },
    /// Print the requests since the last call: #id, method, status, type, size, URL.
    Network {
        /// Only requests whose URL contains this.
        #[arg(long)]
        url: Option<String>,
        /// Print the response body of request #ID instead.
        #[arg(long, value_name = "ID")]
        body: Option<u64>,
    },
    /// Text outline of the page; refs like @e7 work as click and type
    /// targets, and so does the bare number: `okyra click 7`.
    Snapshot {
        /// Only interactive elements: the compact view.
        #[arg(long, short, visible_alias = "compact")]
        interactive: bool,
        #[arg(long)]
        max_lines: Option<usize>,
    },
}

#[derive(Subcommand)]
enum SkillCommand {
    /// Write SKILL.md to ~/.claude/skills/okyra, or $CLAUDE_CONFIG_DIR/skills/okyra.
    Install {
        /// Folder to write SKILL.md into, for other agents or a project.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Replace a SKILL.md that differs from this version's.
        #[arg(long)]
        force: bool,
    },
    /// Print SKILL.md, for agents without a skills folder.
    Print,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum OnOff {
    On,
    Off,
}

fn desktop_switch(state: OnOff) -> ExitCode {
    let on = matches!(state, OnOff::On);
    match okyra_desktop::set_on(on) {
        Ok(_) if on => {
            println!("desktop control is on");
            ExitCode::SUCCESS
        }
        Ok(path) => {
            println!(
                "desktop control is off ({}); okyra desktop on turns it back on",
                path.display()
            );
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err.to_string()),
    }
}

#[derive(Subcommand)]
enum AppCommand {
    /// The focused window as compact lines with @a refs.
    Snapshot {
        /// Only controls, no text lines.
        #[arg(long, short)]
        interactive: bool,
        #[arg(long)]
        max_lines: Option<usize>,
    },
    /// Press a button, row or menu item: @a7, 'button "Send"' or x,y.
    Click { target: String },
    /// Replace the text in a field.
    Type { target: String, text: String },
    /// Press a key with modifiers: Enter, cmd+s, cmd+shift+z.
    Press { key: String },
    /// Choose a menu bar command by its titles: 'File > Export as PDF…'.
    Menu { path: String },
    /// Start the app, or bring it forward, and wait for its window.
    Open,
    /// Wait until the app stops changing.
    Wait {
        /// Quiet time that counts as settled. Default 300.
        #[arg(long)]
        quiet_ms: Option<u64>,
        /// Give up after this long. Default 5000.
        #[arg(long)]
        timeout_ms: Option<u64>,
    },
}

impl AppCommand {
    fn action(self) -> AppAction {
        match self {
            AppCommand::Snapshot {
                interactive,
                max_lines,
            } => AppAction::Snapshot {
                interactive,
                max_lines,
            },
            AppCommand::Click { target } => AppAction::Click { target },
            AppCommand::Type { target, text } => AppAction::Type { target, text },
            AppCommand::Press { key } => AppAction::Press { key },
            AppCommand::Menu { path } => AppAction::Menu { path },
            AppCommand::Open => AppAction::Open,
            AppCommand::Wait {
                quiet_ms,
                timeout_ms,
            } => AppAction::Wait {
                quiet_ms,
                timeout_ms,
            },
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let socket = socket_path();
    let group = cli
        .group
        .clone()
        .filter(|g| !g.is_empty())
        .or_else(env_group);

    let output = Output::for_command(&cli.command, cli.json);
    let request = match cli.command {
        Command::Daemon {
            headful,
            chrome,
            connect,
            profile,
            idle_secs,
            call_timeout,
            user_data_dir,
        } => {
            let connect = connect
                .or_else(|| std::env::var("OKYRA_CONNECT").ok())
                .filter(|c| !c.is_empty());
            let profile = profile
                .or_else(|| std::env::var("OKYRA_PROFILE").ok())
                .filter(|p| !p.is_empty());
            let idle_secs = idle_secs
                .or_else(|| env_parse::<IdleSecs>("OKYRA_IDLE_SECS").map(|s| s.0))
                .unwrap_or(if connect.is_some() { 86_400 } else { 1800 });
            let options = SessionOptions {
                executable: chrome,
                headful,
                connect,
                registry: None,
                call_timeout: call_timeout
                    .or_else(env_call_timeout)
                    .filter(|secs| *secs > 0)
                    .map(Duration::from_secs),
                profile,
                filter: env_parse("OKYRA_FILTER").unwrap_or_default(),
                ready: env_parse("OKYRA_READY").unwrap_or_default(),
                filter_dir: filter_dir(),
                user_data_dir: user_data_dir.or_else(|| {
                    std::env::var_os("OKYRA_USER_DATA_DIR")
                        .filter(|d| !d.is_empty())
                        .map(PathBuf::from)
                }),
            };
            return match daemon::run(&socket, options, Duration::from_secs(idle_secs)).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => fail(&err.to_string()),
            };
        }
        Command::Mcp => {
            return match mcp::run(&socket).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => fail(&err.to_string()),
            };
        }
        Command::Skill { command } => return skill_command(command),
        Command::Setup {
            agent,
            connect,
            profile,
            print,
            force,
        } => return setup_command(agent, connect, profile, print, force),
        Command::Doctor { fix } => return doctor_command(&socket, fix).await,
        Command::App { name, command } => Request::App {
            app: name,
            steps: vec![command.action()],
            apps: okyra_desktop::allow_from_env(),
        },
        Command::Desktop { state } => return desktop_switch(state),
        Command::ExtensionToken => return extension_token(),
        Command::Ping => Request::Ping,
        Command::Status { state: None, .. } => Request::Status,
        Command::Status {
            state: Some(state),
            message,
        } => act(cli.page, Action::Status { state, message }),
        Command::Version => Request::Version,
        Command::Stop { force } => Request::Shutdown { force },
        Command::Pages => Request::Pages,
        Command::Close { all } => Request::Close {
            page: cli.page,
            all,
        },
        Command::Goto {
            url,
            profile,
            ready,
            quiet_ms,
            timeout_ms,
        } => act(
            cli.page,
            Action::Goto {
                url,
                profile,
                ready,
                quiet_ms,
                timeout_ms,
            },
        ),
        Command::Click {
            target,
            double,
            right,
        } => act(
            cli.page,
            Action::Click {
                target,
                double,
                right,
            },
        ),
        Command::Drag { from, to } => act(cli.page, Action::Drag { from, to }),
        Command::Paste { target, text, html } => {
            act(cli.page, Action::Paste { target, text, html })
        }
        Command::Type { target, text } => act(cli.page, Action::Type { target, text }),
        Command::Select { target, value } => act(cli.page, Action::Select { target, value }),
        Command::Upload {
            target,
            files,
            drop,
            paste,
        } => {
            let via = match (drop, paste) {
                (true, _) => UploadVia::Drop,
                (_, true) => UploadVia::Paste,
                _ => UploadVia::Auto,
            };
            // The daemon may run in another folder, so relative paths
            // resolve here. URLs pass through for the daemon to download.
            let files = files
                .into_iter()
                .map(|f| {
                    if is_url(&f) {
                        Ok(f)
                    } else {
                        std::path::absolute(f)
                    }
                })
                .collect();
            match files {
                Ok(files) => act(cli.page, Action::Upload { target, files, via }),
                Err(err) => return fail(&err.to_string()),
            }
        }
        Command::Hover { target } => act(cli.page, Action::Hover { target }),
        Command::Download {
            target,
            to,
            timeout_ms,
        } => match to.map(std::path::absolute).transpose() {
            Ok(to) => act(
                cli.page,
                Action::Download {
                    target,
                    to,
                    timeout_ms,
                },
            ),
            Err(err) => return fail(&err.to_string()),
        },
        Command::Handoff {
            message,
            until_url,
            until,
            timeout_ms,
        } => act(
            cli.page,
            Action::Handoff {
                message,
                until_url,
                until,
                timeout_ms,
            },
        ),
        Command::Dialog { answer, text } => act(cli.page, Action::Dialog { answer, text }),
        Command::Press { key } => act(cli.page, Action::Press { key }),
        Command::Scroll { dy, dx, to } => act(cli.page, Action::Scroll { target: to, dx, dy }),
        Command::Eval { expression } => act(cli.page, Action::Evaluate { expression }),
        Command::Text { target } => act(cli.page, Action::Text { target }),
        Command::Read { max_chars } => act(cli.page, Action::Read { max_chars }),
        Command::Back => act(cli.page, Action::Back),
        Command::Extract { target, limit } => act(cli.page, Action::Extract { target, limit }),
        Command::Run { plan } => match read_plan(&plan) {
            Ok(mut plan) => {
                plan.page.get_or_insert(cli.page);
                Request::Plan(plan)
            }
            Err(err) => return fail(&err),
        },
        Command::Screenshot {
            args,
            annotate,
            full,
        } => {
            let (target, path) = screenshot_args(args);
            act(
                cli.page,
                Action::Screenshot {
                    path,
                    annotate,
                    full,
                    target,
                },
            )
        }
        Command::Viewport { size, mobile, dark } => match viewport_size(size.as_deref()) {
            Ok(None) if mobile || dark => {
                return fail("viewport reset takes no --mobile or --dark");
            }
            Ok(None) => act(cli.page, viewport(None, false, false)),
            Ok(Some(size)) => act(cli.page, viewport(size, mobile, dark)),
            Err(err) => return fail(&err),
        },
        Command::Wait {
            ms,
            quiet_ms,
            timeout_ms,
        } => act(
            cli.page,
            Action::Wait {
                ms,
                quiet_ms,
                timeout_ms,
            },
        ),
        Command::Console { errors } => act(cli.page, Action::Console { errors }),
        Command::Network { url, body } => act(cli.page, Action::Network { url, body }),
        Command::Snapshot {
            interactive,
            max_lines,
        } => act(
            cli.page,
            Action::Snapshot {
                interactive,
                max_lines,
            },
        ),
    };

    let request = request.with_group(group);
    // Stopping a daemon that is not running should not start one.
    let connected = match request {
        Request::Shutdown { .. } => match Client::connect(&socket).await {
            Ok(client) => Ok(client),
            Err(_) => {
                println!("not running");
                return ExitCode::SUCCESS;
            }
        },
        _ => Client::connect_route(&Route::for_request(&socket, &request)).await,
    };
    let response = match connected {
        Ok(mut client) => client.send(&request.by(env_agent())).await,
        Err(err) => Err(err),
    };

    match response {
        Ok(response) if response.ok => {
            let result = response.result.unwrap_or(Value::Null);
            output.print(&result);
            // A plan that stopped on a failed step is a failed command.
            if result["ok"] == false {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Ok(response) => fail(&response.error.unwrap_or_default()),
        Err(err) => fail(&err.to_string()),
    }
}

fn skill_command(command: SkillCommand) -> ExitCode {
    match command {
        SkillCommand::Print => {
            print!("{}", skill::SKILL);
            ExitCode::SUCCESS
        }
        SkillCommand::Install { dir, force } => {
            let Some(dir) = dir.or_else(skill::default_dir) else {
                return fail("HOME is not set; pass --dir");
            };
            match skill::install(&dir, force) {
                Ok(skill::Installed::Written(path)) => {
                    println!("installed to {}", path.display());
                    ExitCode::SUCCESS
                }
                Ok(skill::Installed::UpToDate(path)) => {
                    println!("up to date: {}", path.display());
                    ExitCode::SUCCESS
                }
                Err(err) => fail(&err),
            }
        }
    }
}

fn setup_command(
    agent: setup::Agent,
    connect: Option<String>,
    profile: Option<String>,
    print: bool,
    force: bool,
) -> ExitCode {
    let command = match std::env::current_exe() {
        Ok(path) => path.display().to_string(),
        Err(err) => return fail(&format!("cannot find the okyra binary: {err}")),
    };
    let from_env = |key: &str| std::env::var(key).ok();
    let server = setup::Server::new(
        command,
        agent,
        connect.or_else(|| from_env("OKYRA_CONNECT")),
        profile.or_else(|| from_env("OKYRA_PROFILE")),
    );
    let Some(add) = setup::add_command(agent, &server) else {
        println!(
            "{}",
            serde_json::to_string_pretty(&server.mcp_servers_json()).unwrap_or_default()
        );
        eprintln!(
            "Put this in your agent's MCP config. Skill: okyra skill install --dir <its skills folder>"
        );
        return ExitCode::SUCCESS;
    };
    let remove = setup::remove_command(agent).filter(|_| force);
    let skill_dir = setup::skill_dir(agent, from_env);

    if print {
        for cmd in remove.iter().chain([&add]) {
            println!("{}", setup::shell_line(cmd));
        }
        if let Some(dir) = &skill_dir {
            println!("okyra skill install --dir {}", dir.display());
        }
        return ExitCode::SUCCESS;
    }

    let exists = agent == setup::Agent::Hermes
        && !force
        && run_quiet(&setup::hermes_exists_command()).unwrap_or(false);
    if exists {
        println!("Hermes already has an okyra MCP entry; kept it. --force replaces it.");
    } else {
        if let Some(cmd) = &remove {
            let _ = run_quiet(cmd);
        }
        match std::process::Command::new(&add[0]).args(&add[1..]).status() {
            Ok(status) if status.success() => println!("added the okyra MCP server to {}", add[0]),
            Ok(_) => {
                return fail(&format!(
                    "{} failed; command: {}",
                    add[0],
                    setup::shell_line(&add)
                ));
            }
            Err(err) => {
                return fail(&format!(
                    "cannot run {} ({err}); run it yourself: {}",
                    add[0],
                    setup::shell_line(&add)
                ));
            }
        }
    }

    let Some(dir) = skill_dir else {
        return fail("HOME is not set; install the skill with okyra skill install --dir");
    };
    match skill::install(&dir, force) {
        Ok(skill::Installed::Written(path)) => println!("skill installed to {}", path.display()),
        Ok(skill::Installed::UpToDate(path)) => println!("skill up to date: {}", path.display()),
        Err(err) => return fail(&err),
    }
    ExitCode::SUCCESS
}

/// Runs a command with its output hidden. Some(true) when it succeeded,
/// None when it could not start.
fn run_quiet(cmd: &[String]) -> Option<bool> {
    std::process::Command::new(&cmd[0])
        .args(&cmd[1..])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()
        .map(|s| s.success())
}

fn extension_token() -> ExitCode {
    use okyra_engine::cdp::relay;
    match relay::token_path().and_then(|path| relay::load_or_create_token(&path)) {
        Ok(token) => {
            println!("{token}");
            ExitCode::SUCCESS
        }
        Err(err) => fail(&format!("extension token: {err}")),
    }
}

fn read_plan(path: &Path) -> Result<Plan, String> {
    let text = read_input(path)?;
    serde_json::from_str(&text).map_err(|e| format!("bad plan: {e}"))
}

/// A file's text, or stdin for `-`.
fn read_input(path: &Path) -> Result<String, String> {
    if path == Path::new("-") {
        std::io::read_to_string(std::io::stdin())
    } else {
        std::fs::read_to_string(path)
    }
    .map_err(|e| format!("{}: {e}", path.display()))
}

/// `screenshot [target] [path]`: a lone argument is the path when it ends
/// in .png or starts like a file path (`/`, `./`, `../`), which no target
/// does; otherwise it is the target.
fn screenshot_args(mut args: Vec<String>) -> (Option<String>, Option<PathBuf>) {
    let is_path = |a: &str| {
        a.to_ascii_lowercase().ends_with(".png")
            || ["/", "./", "../"].iter().any(|start| a.starts_with(start))
    };
    let path = match args.len() {
        2 => args.pop(),
        1 if is_path(&args[0]) => args.pop(),
        _ => None,
    };
    (args.pop(), path.map(PathBuf::from))
}

/// The size of `viewport`: Some(None) for none (`--mobile` alone), None
/// for `reset`.
fn viewport_size(size: Option<&str>) -> Result<Option<Option<(u32, u32)>>, String> {
    let Some(size) = size else {
        return Ok(Some(None));
    };
    if size == "reset" {
        return Ok(None);
    }
    let parsed = size
        .split_once(['x', 'X'])
        .and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)));
    match parsed {
        Some((w, h)) if w > 0 && h > 0 => Ok(Some(Some((w, h)))),
        _ => Err(format!(
            "{size:?} is not a size; give WIDTHxHEIGHT such as 390x844, or reset"
        )),
    }
}

fn viewport(size: Option<(u32, u32)>, mobile: bool, dark: bool) -> Action {
    Action::Viewport {
        width: size.map(|(w, _)| w),
        height: size.map(|(_, h)| h),
        mobile,
        dark,
    }
}

fn act(page: String, action: Action) -> Request {
    Request::Act {
        page,
        group: None,
        action,
    }
}

/// Strings print bare so shell scripts can use them; everything else as JSON.
/// How a command prints its result.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Output {
    /// `--json`: one line of JSON, whatever the command.
    Json,
    /// Results that are data (a plan's report, extracted rows, a script's
    /// value) print as JSON, as the agent skill documents them.
    Data,
    /// Page results print as plain lines: `title: Hacker News`.
    Plain,
}

impl Output {
    fn for_command(command: &Command, json: bool) -> Self {
        match command {
            _ if json => Output::Json,
            Command::Run { .. } | Command::Extract { .. } | Command::Eval { .. } => Output::Data,
            _ => Output::Plain,
        }
    }

    fn print(self, value: &Value) {
        if value.is_null() {
            return;
        }
        let text = match (self, value) {
            (Output::Json, _) => value.to_string(),
            (_, Value::String(s)) => s.trim_end().to_owned(),
            (Output::Data, _) => serde_json::to_string_pretty(value).expect("value serializes"),
            (Output::Plain, _) => plain(value),
        };
        println!("{text}");
    }
}

/// A result as plain lines: an object as `key: value` lines, a list as one
/// line per item. Nested values stay compact JSON on their line.
fn plain(value: &Value) -> String {
    let scalar = |v: &Value| match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    match value {
        Value::Object(fields) => fields
            .iter()
            .filter(|(_, v)| !v.is_null())
            .map(|(k, v)| format!("{k}: {}", scalar(v)))
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Array(items) if items.is_empty() => "(none)".to_owned(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::Object(fields) => fields
                    .values()
                    .filter(|v| !v.is_null())
                    .map(scalar)
                    .collect::<Vec<_>>()
                    .join("  "),
                other => scalar(other),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        other => scalar(other),
    }
}

/// Asks the daemon that runs the AX worker about its own grant, and says
/// in plain lines what is missing and how to fix it.
async fn doctor_command(socket: &Path, fix: bool) -> ExitCode {
    let request = Request::Doctor { fix };
    let route = Route::for_request(socket, &request);
    let answer = match Client::connect_route(&route).await {
        Ok(mut client) => client.send(&request.by(env_agent())).await,
        Err(err) => Err(err),
    };
    let facts = match answer {
        Ok(r) if r.ok => r.result.unwrap_or(Value::Null),
        Ok(r) => return fail(&r.error.unwrap_or_default()),
        Err(err) => return fail(&err.to_string()),
    };
    let (lines, ok) = doctor_lines(&facts, client::helper_app().as_deref(), fix);
    for line in lines {
        println!("{line}");
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn doctor_lines(facts: &Value, helper: Option<&Path>, fix: bool) -> (Vec<String>, bool) {
    let mut lines = Vec::new();
    if facts["desktop_supported"] != true {
        lines.push("desktop: needs macOS; browser control works as usual".to_owned());
        return (lines, true);
    }
    match helper {
        Some(app) => lines.push(format!("helper: {}", app.display())),
        None => lines.push(
            "helper: not installed, so the grant goes to whatever starts okyra and drops on \
             updates; run scripts/install-local.sh"
                .to_owned(),
        ),
    }
    let process = facts["process"].as_str().unwrap_or("okyra");
    let trusted = facts["accessibility"] == true;
    if trusted {
        lines.push("accessibility: on".to_owned());
    } else {
        let who = if facts["in_helper"] == true {
            "Okyra Helper"
        } else {
            process
        };
        lines.push(format!(
            "accessibility: off; turn on {who} in System Settings, Privacy and Security, Accessibility"
        ));
        if facts["opened_settings"] == true {
            lines.push("opened that pane; run okyra doctor again after the switch".to_owned());
        } else if !fix {
            lines.push("okyra doctor --fix opens the pane for you".to_owned());
        }
        if facts["restarting"] == true {
            lines.push(
                "the helper restarts now, so the next okyra doctor reads the switch fresh"
                    .to_owned(),
            );
        }
    }
    (lines, trusted)
}

fn fail(message: &str) -> ExitCode {
    eprintln!("okyra: {message}");
    ExitCode::FAILURE
}

/// `OKYRA_CALL_TIMEOUT` in seconds. A bad value keeps the default and says
/// so in the daemon log, since failing would leave every client waiting.
/// Seconds, as OKYRA_IDLE_SECS writes them.
struct IdleSecs(u64);

impl std::str::FromStr for IdleSecs {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        s.trim()
            .parse()
            .map(IdleSecs)
            .map_err(|_| format!("{s:?} is not a number of seconds"))
    }
}

/// A setting from the environment, or None with a note when it is wrong.
fn env_parse<T: std::str::FromStr<Err = String>>(name: &str) -> Option<T> {
    let text = std::env::var(name).ok().filter(|t| !t.is_empty())?;
    text.parse()
        .map_err(|err| eprintln!("okyra: ignored {name}: {err}"))
        .ok()
}

/// Where the ad and tracker lists are cached: OKYRA_FILTER_DIR, `off` for
/// no lists, else ~/.local/share/okyra/filters.
fn filter_dir() -> Option<PathBuf> {
    match std::env::var("OKYRA_FILTER_DIR") {
        Ok(dir) if dir == "off" => None,
        Ok(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        _ => std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(".local/share/okyra/filters")),
    }
}

fn env_call_timeout() -> Option<u64> {
    let text = std::env::var("OKYRA_CALL_TIMEOUT").ok()?;
    let secs = text.trim().parse().ok();
    if secs.is_none() {
        eprintln!("okyra: ignored OKYRA_CALL_TIMEOUT {text:?}; write seconds, such as 30");
    }
    secs
}

#[cfg(test)]
mod tests {
    #[test]
    fn plain_output_reads_as_lines() {
        let goto = serde_json::json!({ "settled": true, "title": "Hacker News", "url": "https://news.ycombinator.com/", "blocked": null });
        assert_eq!(
            super::plain(&goto),
            "settled: true\ntitle: Hacker News\nurl: https://news.ycombinator.com/"
        );
        let pages = serde_json::json!([
            { "page": "p1", "title": "One", "url": "https://a.example/" },
            { "page": "p2", "title": "Two", "url": "https://b.example/" }
        ]);
        assert_eq!(
            super::plain(&pages),
            "p1  One  https://a.example/\np2  Two  https://b.example/"
        );
        assert_eq!(super::plain(&serde_json::json!([])), "(none)");
        let nested = serde_json::json!({ "filter": { "loaded": true } });
        assert_eq!(super::plain(&nested), "filter: {\"loaded\":true}");
    }

    use super::*;

    #[test]
    fn doctor_says_what_to_switch_on() {
        let off = serde_json::json!({
            "desktop_supported": true, "accessibility": false,
            "process": "/Users/a/Applications/Okyra Helper.app/Contents/MacOS/okyra-helper",
            "in_helper": true, "opened_settings": false, "restarting": true,
        });
        let helper = Path::new("/Users/a/Applications/Okyra Helper.app");
        let (lines, ok) = doctor_lines(&off, Some(helper), false);
        assert!(!ok);
        assert_eq!(
            lines,
            [
                "helper: /Users/a/Applications/Okyra Helper.app",
                "accessibility: off; turn on Okyra Helper in System Settings, Privacy and Security, Accessibility",
                "okyra doctor --fix opens the pane for you",
                "the helper restarts now, so the next okyra doctor reads the switch fresh",
            ]
        );
        let on = serde_json::json!({ "desktop_supported": true, "accessibility": true });
        let (lines, ok) = doctor_lines(&on, None, false);
        assert!(ok);
        assert!(lines[0].starts_with("helper: not installed"), "{lines:?}");
        assert_eq!(lines[1], "accessibility: on");
    }

    #[test]
    fn screenshot_takes_a_target_a_path_or_both() {
        let args = |a: &[&str]| screenshot_args(a.iter().map(|s| s.to_string()).collect());
        assert_eq!(args(&[]), (None, None));
        assert_eq!(args(&["shot.PNG"]), (None, Some("shot.PNG".into())));
        assert_eq!(args(&["#chart"]), (Some("#chart".into()), None));
        assert_eq!(args(&["/tmp/shot"]), (None, Some("/tmp/shot".into())));
        assert_eq!(args(&[".title"]), (Some(".title".into()), None));
        assert_eq!(
            args(&["button \"Go\"", "/tmp/go.png"]),
            (Some("button \"Go\"".into()), Some("/tmp/go.png".into()))
        );
    }

    #[test]
    fn viewport_sizes_parse() {
        assert_eq!(viewport_size(Some("390x844")), Ok(Some(Some((390, 844)))));
        assert_eq!(viewport_size(Some("1280X720")), Ok(Some(Some((1280, 720)))));
        assert_eq!(viewport_size(None), Ok(Some(None)));
        assert_eq!(viewport_size(Some("reset")), Ok(None));
        for bad in ["390", "0x844", "phone", "390x"] {
            assert!(viewport_size(Some(bad)).is_err(), "{bad}");
        }
    }
}
