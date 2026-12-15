<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/exports/readme-logo-dark.svg">
    <img alt="okyra" src="brand/exports/readme-logo-light.svg" width="252" height="66">
  </picture>
</h1>

Fast browser control for AI agents, in Rust. Drives any Chromium based browser
over the Chrome DevTools Protocol, with a persistent session, compact
snapshots, settle aware actions and multi step plans in one call.

## Install

Build from source with a recent stable Rust:

```
git clone https://github.com/stavthal/okyra
cd okyra
cargo build --release   # binary at target/release/okyra
```

Needs a Chromium based browser (Chrome, Chromium, Brave or Edge). Set
`OKYRA_CHROME` to use a specific binary.

### Use your own browser

okyra can drive the browser you already run, signed in as you, instead of
starting its own. Turn on remote debugging at `chrome://inspect/#remote-debugging`
(`brave://inspect` in Brave), then:

```
export OKYRA_CONNECT=brave   # or chrome, edge, chromium, a data folder, a ws:// URL
okyra goto https://example.com
```

okyra opens its own tabs behind yours and never touches yours. In attach or
extension mode okyra never closes your browser: `okyra stop` ends only the
daemon and its link to the browser, and the browser and every tab, okyra's
included, stay open. Only a browser okyra started itself (no `OKYRA_CONNECT`)
is closed by `okyra stop`. A tab behind yours is hidden, so the
browser would stop drawing it. okyra turns on focus emulation in each of its
tabs, so the page stays visible and keeps rendering.

Attaching needs the okyra extension. Load `extension/` once (`brave://extensions`,
Developer mode, Load unpacked) in the one profile okyra should use. CDP would
open each new tab in the profile used last, maybe your work profile, so okyra
asks the extension to open its tabs instead. They open in that profile, in a
collapsed tab group called "Okyra". CDP has no tab group commands either, so
each tab's first URL starts with `about:blank#okyra` and the extension groups
it. After updating okyra, press reload on the extension's card.

### Attach without prompts (extension mode)

Over the debugging port, Brave asks "Allow remote debugging?" on every new
attach, and okyra attaches again after every daemon restart. In extension
mode the okyra extension drives the browser through `chrome.debugger`
instead: no debugging port, no prompt. okyra listens on 127.0.0.1 only
(port 47823), and both ends prove they know a shared token before anything
runs, so web pages and other programs cannot use it. The extension lists,
attaches to, moves and closes only the tabs okyra opened, never yours.

The cost it cuts is waiting: no human Allow prompt blocks the first call.

Set it up once:

1. Reload the extension: `brave://extensions`, the okyra card, the reload
   arrow. It now asks to use the page debugger. Remote debugging at
   `brave://inspect` can stay off.
2. Copy the token: `okyra extension-token | pbcopy`. The first run makes it
   and keeps it in `~/.config/okyra/extension-token`.
3. On the okyra card, open Details, then Extension options. Paste the token
   and press Save. The status says "Connected" once okyra runs.
4. Switch okyra over, for example in `~/.zshrc`, and restart a running
   daemon once:

```
export OKYRA_CONNECT=extension   # or extension:<port>, with the same port in the options
okyra stop
okyra goto https://example.com
```

Instead of the Allow prompt, Brave shows a yellow bar while okyra has tabs
attached: "okyra started debugging this browser". That bar is expected.
Pressing Cancel on it lets go of okyra's tabs: a call waiting on one fails
at once, and the next call on that page takes the same tab back. When okyra
stops, the extension lets its tabs go too, so the bar goes away and the tabs
stay open.

#### Several agents on one browser

Every agent shares one daemon, and each keeps its own pages. A call names
its agent with `OKYRA_AGENT`, else the Claude Code session it runs in
(`CLAUDE_CODE_SESSION_ID`); calls that name none share one space. Two agents
that both use page `p1` get two tabs, and `pages` and `close` see only the
caller's own.

When attached, the daemon writes which tab each agent's page is in to
`okyra.tabs.json` next to its socket. A new daemon (after a crash, `stop` or
an install) takes those tabs back by id on the next call, so no agent loses
its tabs. Only one daemon runs per socket; one started while another holds
`okyra.lock` exits at once.

`okyra stop` refuses while another call runs or another agent has pages
open, and names them. `okyra status` shows the profile, every agent and its
pages, and how many calls run. `okyra stop --force` stops anyway; the tabs
still come back, but calls in flight fail.

The daemon outlives the extension. A call waits up to 35 s for the extension
to connect, then fails with a message saying so. A call in flight fails as
soon as the extension disconnects or misses its keepalive for 45 s. The
extension reconnects on its own, and the daemon takes it back without a
restart and without a click. When a page's tab is closed or the browser
restarted, the next call on it says so and the one after opens a new tab.

### Request filtering and when goto returns

`goto --profile` sets what a page blocks, until another profile is named:
`full` blocks nothing (the default), `fast` blocks ads, trackers, media and
fonts, and `reader` also blocks images and stylesheets. Ads and trackers come
from EasyList and EasyPrivacy, matched by Brave's adblock engine. The lists
download on first use to `~/.local/share/okyra/filters` and refresh weekly in
the background; until they are there only resource types are blocked.
`goto --ready dom` returns once the DOM has not changed for 300 ms
(`--quiet-ms`), capped at 8 s (`--timeout-ms`), without waiting for slow
images and trackers. On five live sites that made `goto` 2 to 4 times
faster (docs/bench-filtered.md).

Daemon defaults: `OKYRA_FILTER=fast` for every new page, `OKYRA_READY=dom`,
`OKYRA_FILTER_DIR=<folder>` or `off`, `OKYRA_IDLE_SECS=<seconds>` before an
idle daemon exits, and `OKYRA_USER_DATA_DIR=<folder>` to keep the launched
browser's profile, so logins survive a daemon restart.

### When the link to the browser dies

okyra repairs a dead browser link on its own, in every mode:

- Every CDP call has a deadline, 30 s by default (`OKYRA_CALL_TIMEOUT=<seconds>`
  or `okyra daemon --call-timeout <seconds>`), so a dead socket fails a call
  instead of hanging it.
- `okyra ping` and `okyra status` ask the browser for its version, with a 2 s
  deadline. `status` reports `link`: `ok`, `dead` or `idle` (no browser yet).
  `ping` fails when the link is dead.
- When a call fails because the socket closed or nobody answered, the daemon
  drops the dead link, attaches again (or starts a new browser), takes its
  tabs back by target id, and runs the call once more. A call that only ran
  out of time while the browser still answers (a tab stuck on a dialog) is
  not run again.
- If a page's tab did not survive (a browser okyra started, or the browser
  restarted), the call fails with "the tab of page p1 was lost": the page
  now has a blank tab, so run `goto` again.
- In extension mode the repair needs no click. With `OKYRA_CONNECT=brave` (or
  chrome, edge) the new attach shows the browser's Allow prompt again, and
  the daemon log says so; use extension mode for unattended runs.

A retried call may run twice in the page when the link died after the
browser got it. Clicks that submit a form are the case to watch.

#### Tab groups per task

Each call can name the tab group its tabs go in, one group per task:

```
okyra --group "Akova accounts" goto https://example.com
export OKYRA_GROUP="Invoices"   # for every call from this shell
echo '{ "group": "Invoices", "steps": [ ... ] }' | okyra run -
```

A plan's own `group` wins over `--group`, which wins over `OKYRA_GROUP`.
MCP tools take `group` too, and `okyra mcp` reads `OKYRA_GROUP`. A new tab
joins the group okyra made with that title in its window, never a group of
yours with the same title; a new group stays open and gets a color fixed by
its title. A later call that names another group moves
the page's tab there. With no name, tabs go to the folded "Okyra" group as
before. Named groups need extension mode; over the debugging port every tab
goes to "Okyra".

#### See what okyra is doing (status overlay)

In extension mode each tab okyra drives shows what okyra is doing, like the
border Claude in Chrome draws:

- Working: a thin orange border, a pill at the bottom right ("okyra is
  working: Invoices", the task or the tab group), and a dot that glides to
  each point okyra clicks or types at. Every action that changes the page
  (goto, click, drag, type, paste, select, upload, press, scroll, hover) shows it while
  it runs, and it goes 5 s after the last one ends. Reads such as snapshot,
  text or eval show nothing.
- Waiting for you: a pulsing blue border and a pill with what to do. It
  stays until okyra's next page change on the tab, or `okyra status idle`.
- Idle or done: nothing. The overlay also goes when okyra lets go of the
  tab (`okyra stop`, Cancel on the debugging bar) or closes it.

An agent says when it needs you, for the page `-p` names (default `p1`):

```
okyra status waiting "Click Create"
okyra status working "Booking flights"   # names the task; holds 60 s between calls
okyra status idle
```

A plan step does the same (`{ "action": "status", "state": "waiting",
"message": "Click Create" }`), and so does the MCP tool `okyra_status`. It
never opens a page. Outside extension mode it does nothing and says so.

The overlay never takes a click (a handoff's Done button aside), sits above the page (modal dialogs and
fullscreen too, through the top layer) in a closed shadow root that page CSS cannot reach, stays out of okyra's snapshots and text
reads, and keeps still when the system asks for reduced motion. It does show
in screenshots. The extension draws it with `chrome.scripting`, so it asks
for access to all sites. For a chime when okyra starts waiting, tick "Chime
when okyra waits for you" in the extension's options; it is off by default.

The cost it cuts is waiting: you see at a glance when okyra needs you,
instead of finding out a model turn later.

#### Take over a tab yourself

Click, type or scroll in a tab okyra drives and okyra pauses there: the
border turns green, the pill says "You have control, okyra paused", and the
toolbar button says Back. okyra's next action on that tab waits (up to
`OKYRA_HUMAN_WAIT_MS`, default 15 s, set on the daemon), then fails with
`human_in_control` instead of fighting you for the mouse. Reads still work:
a snapshot starts with `control human`, and `okyra status` returns
`{"control": "human", "idle_ms": .., "back_in_ms": ..}`. okyra gets the
tab back when you stop for 8 seconds (the extension's options change it),
click Give back, or click Done on a handoff.

okyra's own input reaches the page as trusted events too, so the extension
counts input as yours only outside the moments okyra sends some (a CDP
input command, plus half a second). Needs extension 0.6.0.

The cost it cuts is stuck runs: an agent that fought you would undo your
work and then redo its own.

#### Hand off to you (sign ins, 2FA, CAPTCHAs)

okyra never solves a sign in, a 2FA code or a CAPTCHA. An agent hands the
page to you and waits in one call:

```
okyra handoff "Sign in, then click Done" --until-url '*/account*'
okyra handoff "Pass the check, then click Done" --until 'button "Sign out"' --timeout-ms 120000
```

The tab shows the message with a Done button, and the extension's toolbar
button says Done too. The wait ends when you click either, when the
address matches `--until-url` (a part of it, or a pattern with `*`), or when
`--until` (any target) is on the page, and prints how it ended:
`{"by": "url", "url": "...", "waited_ms": 8400}`. It fails after 5 minutes
by default. A plan step (`{"action": "handoff", "message": "...",
"until_url": "..."}`) and the MCP tool `okyra_handoff` do the same. In
okyra's own browser, with no extension, the page gets the same message and
Done button in an overlay of its own, outside snapshots and extracts; run
the daemon with `OKYRA_HEADFUL=1` so you see it. The Done button needs
extension 0.5.1.

The cost it cuts is model turns and stuck runs: one step waits for you,
instead of an agent polling the page turn after turn or trying the check.

#### What chrome.debugger cannot do

- Attach to `brave://` or `chrome://` pages, other extensions, or the Web
  Store. A page that goes there drops out of okyra's control.
- Open `data:` URLs: they fail with `net::ERR_ABORTED`. Serve the page over
  http, or use a `file://` path.
- `download` needs extension 0.5.0 (the `downloads` permission). Your own
  download settings stay; okyra only listens, so it may pick up a download you
  start yourself in the same seconds.
- `viewport` changes the size, touch and colours of your real tab, so it is
  only for okyra's run: extension 0.5.2 undoes it before it lets go of the
  tab (`okyra stop`, another okyra connecting), and Chrome drops it on
  Cancel too.
- `file://` pages and uploads to file inputs need "Allow access to file URLs" on the
  extension's Details page, which is on for an unpacked extension. Turn it
  on if they fail.
- Drive two profiles at once. While one profile's extension is connected,
  okyra turns the other away.

While okyra is not running, the extension tries to connect every 2 s, so its
service worker console lists refused connections. They are harmless.

### Linux and containers

The Linux binaries are static (musl), so they run on any x86_64 or aarch64
Linux with no glibc requirement. okyra finds Chromium at `/usr/bin/chromium`,
`/usr/bin/chromium-browser`, `/usr/bin/google-chrome` and the other usual
paths. On Debian: `apt-get install chromium`.

Inside a container, Chromium usually cannot start its sandbox: Docker blocks
the namespaces it needs, and Chromium refuses to run as root with it on.
okyra then fails with a message that names the fix. If the container is your
isolation boundary, turn the sandbox off:

```
export OKYRA_NO_SANDBOX=1
okyra version
```

Set it before the first call, since the daemon starts the browser once and
keeps it (run `okyra stop` to restart with new settings). Keep the sandbox on
outside containers, especially when browsing pages you do not trust. The
daemon socket is `$XDG_RUNTIME_DIR/okyra.sock`, else `/tmp/okyra-<uid>.sock`.

## Use with an agent (MCP)

`okyra mcp` is an MCP server over stdio, so any agent that speaks MCP can
use it. One command adds it to an agent and installs the skill where that
agent reads skills:

```
okyra setup hermes      # Hermes Agent
okyra setup claude      # Claude Code
okyra setup codex       # Codex CLI
okyra setup json        # prints mcpServers JSON for every other agent
```

Each call runs the agent's own CLI, so it writes the config the agent
expects. Options:

- `--connect extension` drives your signed in browser (see "Attach without
  prompts"). Without it, the value of `OKYRA_CONNECT` in your shell is used,
  else okyra starts its own browser.
- `--profile Work` opens tabs in that browser profile (`OKYRA_PROFILE`).
- `--print` shows the commands and changes nothing.
- `--force` replaces an okyra entry and a skill that are already there.

Hermes and Codex get `OKYRA_AGENT` set to their name, so their pages stay
apart from other agents' pages on the same daemon. Claude Code gets none,
so each Claude Code session stays its own agent. The entry points at the okyra
binary that ran `setup`, by full path, so agents started from a GUI find it
too.

### Hermes Agent

```
okyra setup hermes --connect extension
hermes mcp test okyra       # Connected, Tools discovered: 29
```

This runs `hermes config set mcp_servers.okyra` with the whole entry,
including `timeout: 7200`, since `okyra_handoff` waits for you and a short
call timeout would cut it off. The skill goes to `~/.hermes/skills/okyra`,
and `hermes skills list` shows it as `okyra`. An okyra entry that is already there is kept;
add `--force` to replace it. For a Hermes profile, point `HERMES_HOME` at
its folder first:

```
HERMES_HOME=~/.hermes/profiles/work okyra setup hermes
```

By hand, under `mcp_servers:` in `~/.hermes/config.yaml`:

```yaml
mcp_servers:
  okyra:
    command: okyra
    args: [mcp]
    env:
      OKYRA_AGENT: hermes
      OKYRA_CONNECT: extension
    timeout: 7200
    enabled: true
```

### Claude Code

`okyra setup claude` runs
`claude mcp add --scope user okyra -- <okyra> mcp`
and installs the skill to `~/.claude/skills/okyra`. The short form still
works: `claude mcp add okyra -- okyra mcp`. For Claude Desktop and Cowork,
see below.

### Codex

`okyra setup codex` runs `codex mcp add okyra --env OKYRA_AGENT=codex -- <okyra> mcp`
and installs the skill to `~/.agents/skills/okyra`. By hand, in
`~/.codex/config.toml`:

```toml
[mcp_servers.okyra]
command = "okyra"
args = ["mcp"]
env = { OKYRA_AGENT = "codex", OKYRA_CONNECT = "extension" }
tool_timeout_sec = 600
```

The longer `tool_timeout_sec` gives `okyra_handoff` time to wait for you.

### Cursor, Windsurf, Cline, Gemini CLI and others

Most agents take the `mcpServers` JSON shape. `okyra setup json` prints it:

```json
{
  "mcpServers": {
    "okyra": {
      "command": "/Users/you/.local/bin/okyra",
      "args": ["mcp"],
      "env": { "OKYRA_AGENT": "cursor" }
    }
  }
}
```

Put it in the agent's MCP file: `~/.cursor/mcp.json` (Cursor),
`~/.codeium/windsurf/mcp_config.json` (Windsurf), `~/.gemini/settings.json`
(Gemini CLI). `okyra setup json` prints an empty `env`; add `OKYRA_AGENT`
with the agent's name, as above, to keep its pages apart. OpenCode uses its
own shape, in `opencode.json`:

```json
{ "mcp": { "okyra": { "type": "local", "command": ["okyra", "mcp"],
                      "environment": { "OKYRA_AGENT": "opencode" } } } }
```

For an agent with a skills folder, add the skill:
`okyra skill install --dir <its skills folder>/okyra`. For one without,
`okyra skill print` gives the text to paste into its rules.

Tools: `okyra_goto`, `okyra_snapshot`, `okyra_click`, `okyra_drag`, `okyra_type`, `okyra_paste`, `okyra_select`,
`okyra_upload`, `okyra_hover`, `okyra_press`, `okyra_scroll`, `okyra_text`, `okyra_extract`,
`okyra_eval`, `okyra_console`, `okyra_network`, `okyra_screenshot`, `okyra_viewport`, `okyra_dialog`,
`okyra_plan`, `okyra_status`, `okyra_handoff`, `okyra_pages`, `okyra_close`,
`okyra_app` (native Mac apps), `okyra_doctor` (desktop setup check).

### Claude Desktop and Cowork

`okyra-<version>.mcpb` is a Claude Desktop extension with the okyra binary
inside, so nothing else needs installing. Double click it, or drag it onto
Settings, Extensions, and press Install. Its tools then reach chats and
Cowork tasks. The Browser setting picks the browser: empty starts okyra's
own window, `extension` drives your signed in browser through the okyra
extension. Cowork may still pick its built in browser tools; ask for okyra
by name, or turn the others off. Build it with `scripts/build-mcpb.sh`.

## Mac apps (macOS)

okyra drives native apps (Mail, Notes, Finder, TextEdit, WhatsApp) through
the Accessibility API: the window comes back as text lines with refs, and
actions wait until the app settles, as in the browser.

```
okyra app TextEdit open
okyra app TextEdit snapshot -i     # button "Save" @a7, textbox "" @a3 …
okyra app TextEdit type @a3 "Hello"
okyra app TextEdit menu "File > Save…"
okyra app TextEdit press cmd+s
okyra doctor                       # is the helper installed, is Accessibility on
okyra desktop off                  # stop all desktop control at once
```

macOS gives the Accessibility permission to `Okyra Helper.app`
(`~/Applications`, built by `scripts/install-local.sh`), so it survives
rebuilds. Make its signing certificate once with
`scripts/make-signing-cert.sh`, then turn on Okyra Helper in System
Settings, Privacy and Security, Accessibility (`okyra doctor --fix` opens
the pane). okyra never drives password managers, Keychain Access, System
Settings or terminals, and never types into password fields.
`OKYRA_APPS=Mail,Notes` limits an agent to those apps. The plan and its
open steps are in `docs/DESKTOP-PLAN.md`.

## Agent skill

`SKILL.md` teaches an agent to use okyra well: refs, plans, `each`,
`repeat`, `hover` and settle, so a task takes one call instead of many. It
works through the shell or the MCP server, and ships in every tarball.

```
okyra skill install                                  # ~/.claude/skills/okyra/SKILL.md
okyra skill install --dir .claude/skills/okyra       # a project, or another agent's skills folder
okyra skill print                                    # stdout, for agents without a skills folder
```

`install` leaves a changed `SKILL.md` alone unless you add `--force`.

## Use from the shell

```
okyra goto https://news.ycombinator.com
okyra snapshot              # outline with refs like @e14
okyra click @e14
okyra click --double @e14          # or --right for a context menu
okyra drag @e20 @e31               # a kanban card into a column, a row in a sortable list
okyra type @e3 "ana@example.com"   # replaces the field's text; fills date and time inputs too
okyra select @e5 "Deep pan"        # dropdown option by value or visible text
okyra upload "#cv" cv.pdf          # attach files to a file input, its label, or a box holding it
okyra upload "#zone" https://x.com/a.pdf  # drop zones work too; a URL is downloaded first
okyra upload --paste @e9 shot.png  # paste into a chat box or editor that takes images
okyra download "button \"Download PDF\"" --to ~/invoices   # click it; prints the saved path
okyra hover "rect.bar"             # mouse over it; prints the tooltip text that appeared
okyra viewport 390x844 --mobile --dark   # a phone in dark mode, until `okyra viewport reset`
okyra screenshot --full            # the whole page; `okyra screenshot "#chart"` one element
okyra paste @e9 --html "<table>...</table>"   # a formatted table into a rich editor, plain text beside it
okyra text .title
okyra goto https://news.ycombinator.com --profile fast --ready dom   # block ads and trackers, return once content stops changing
okyra click 14                     # a bare number is the ref @e14
okyra read                         # the article as clean text, without menus and footers
okyra back                         # the browser's Back button
okyra --json tabs                  # any command as one line of JSON; page results are plain text otherwise
okyra dialog accept --text "Ana"   # answer the alert, confirm or prompt an action returned
okyra console --errors             # what the page logged since the last call; turns capture on
okyra network --url api            # requests since the last call: #id, method, status, type, size, URL
okyra network --body 3             # the response body of request #3
okyra run plan.json         # many steps, one call; - reads stdin
okyra status waiting "Click Create"   # extension mode: ask the person to act
okyra handoff "Sign in, then click Done" --until-url '*/account*'   # wait for the person
okyra stop
```

A plan:

```json
{ "steps": [
  { "action": "goto", "url": "https://example.com/login" },
  { "action": "type", "target": "#email", "text": "ana@example.com" },
  { "action": "click", "target": "button[type=submit]" },
  { "action": "text", "target": ".balance", "name": "balance" }
] }
```

JavaScript dialogs (`alert`, `confirm`, `prompt`, leave page) never freeze a
page. An action that opens one stops there and returns it as
`dialog {type, message}`; `okyra dialog accept` or `okyra dialog dismiss`
answers it, with `--text` for a prompt. Given before the click, as a plan
step `{ "action": "dialog", "answer": "accept" }`, the answer waits and
answers a dialog the next action opens the moment it opens; the click's result lists it
under `answered`.

## How it works

```
agent ──MCP──> okyra mcp ─┐
shell ──────> okyra ... ──┴─unix socket─> okyra daemon ──CDP──> Chromium
```

The daemon starts on first use, keeps the browser and named pages (`p1`,
`--page p2`) alive between calls, and exits after 30 idle minutes. Without
`OKYRA_CONNECT` it starts its own browser with a throwaway profile, never
your own; with it, it attaches to your browser and never closes it.
`OKYRA_HEADFUL=1` shows the window.

### Clean footprint

okyra changes as little as it can in the pages it drives. It does not turn
on the Runtime domain by default, and it runs its own scripts (snapshots,
clicks, extracts) in an isolated world. That world shares the page's DOM but
not its JavaScript, so a page that replaces `Array.prototype.map`, `JSON`,
`querySelector` or `setTimeout` cannot break okyra, and okyra keeps its
state out of the page's globals. One exception: after a navigation okyra
adds its settle binding (`__okyraMutated`) to the page's documents again,
and each document takes it off `window` at its next change. `eval` still runs in the page's own world, so the
page's globals are there. `console` needs the Runtime domain, so it is off
until the first `console` call on a page and stays on for that page after.
`network` adds nothing: the Network domain is on anyway for settling.

See `docs/BENCHMARK.md` for numbers against ego-browser and Vercel
agent-browser, and `bench/` to rerun them.

## Contributing and support

Bug reports and pull requests are welcome, see [CONTRIBUTING.md](CONTRIBUTING.md).
Security problems go through [SECURITY.md](SECURITY.md), not public issues.
If okyra saves you time or money, you can [sponsor its development](https://github.com/sponsors/stavthal).

## Licence

[Apache License 2.0](LICENSE), free for any use, personal or business. The
`okyra-cdp` crate is MIT OR Apache-2.0. Third party licences are in
[THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES).
