---
status: draft
created: 2026-11-20
---

# Desktop apps: plan (task D1, draft)

## Verdict

Possible, with known limits. macOS exposes every app's interface through the
Accessibility API (AX). okyra can read that tree, act on it and wait on its
events, the same way it does with the DOM today. Native Cocoa and SwiftUI apps
work well. Electron apps work after one switch. Apps that draw their own pixels
(games, canvas editors) need the vision path. Nothing here needs a private API.

## What was checked on this Mac (2026-11-20, macOS 26.6.2)

| Check | Result |
| --- | --- |
| Swift spike: `AXIsProcessTrusted()` from Terminal | `false` |
| Same spike: read Finder's `AXWindows` | error `-25211` (`kAXErrorAPIDisabled`): no permission yet |
| Rust bindings: `objc2-application-services 0.3.2` | has `AXUIElement` feature, `AXUIElementCopyAttributeValue`, `AXUIElementPerformAction`, `AXObserverCreate`, `AXIsProcessTrustedWithOptions` (read in the crate source) |

So the first real blocker is the permission, not the API. Everything else
below is read in docs and code only, not proved yet. Fragment 1 proves it.

## The four okyra costs, on the desktop

1. Model turns: a desktop plan runs many steps in one call, like browser plans.
2. Tokens: the AX tree as the same compact snapshot lines (`button "Save" @a7`).
3. Process start: the existing daemon holds AX handles; the CLI stays thin.
4. Waiting: `AXObserver` notifications push "app settled", no sleeps.

## How it fits the current code

```mermaid
flowchart LR
  CLI[okyra CLI / MCP] -->|line JSON| D[daemon]
  D --> S[okyra-engine Session: browser pages]
  D --> A[okyra-desktop AppSession: app pages]
  A --> W[AX worker thread: CFRunLoop + AXObserver]
  W -->|AXUIElement IPC| APP1[Mail]
  W --> APP2[Notes]
  A --> E[CGEvent input: keys, mouse]
  A --> V[ScreenCaptureKit: screenshot for vision]
```

- New crate `crates/okyra-desktop`, macOS only behind `cfg(target_os = "macos")`.
  On Linux it builds a stub that answers "desktop needs macOS", so the
  `linux` CI stays green.
- The daemon gets one new request, `Request::App { app, page, action }`.
  The browser `Action` enum stays as it is. Desktop gets its own
  `AppAction` enum, because `goto`, `evaluate`, `network` and `console` mean
  nothing in a native app (an action that cannot honour its contract does not
  belong in the shared type).
- Shared, not copied: the target parser (`@ref`, `role "name"`, `x,y`) and the
  snapshot line format. Agents reuse what they already know.

## The AX layer, in Rust

- Bindings: `objc2-application-services` (AX), `objc2-core-foundation` (CF
  types), `objc2-core-graphics` (CGEvent, CGWindowList), `objc2-app-kit`
  (NSWorkspace, NSRunningApplication), `objc2-screen-capture-kit` (screens),
  `objc2-vision` 0.3.2 (on device OCR).
- One safe wrapper type `AxElement` owns a retained `AXUIElementRef` and
  releases it on drop. All `unsafe` lives in one module, `ax/ffi.rs`, each
  block with a `// SAFETY:` line. The rest of the crate is safe Rust.
- AX calls are blocking IPC into the target app. A hung app blocks the caller
  up to the messaging timeout. So: one dedicated OS thread runs a `CFRunLoop`
  and owns every AX handle. Tokio talks to it through a channel
  (`tokio::sync::mpsc` in, `oneshot` out). AX handles never cross threads, so
  no `unsafe impl Send` is needed.
- `AXUIElementSetMessagingTimeout` at 1.5 s per app, so one frozen app fails
  fast with a typed error instead of freezing the daemon.
- Refs: `@a<n>` (a for app) map to elements in a table on the worker. A ref
  dies when the element sends `kAXUIElementDestroyedNotification`.

## Actions (first set)

| Action | AX way | Fallback |
| --- | --- | --- |
| `snapshot {interactive, max_lines}` | walk `AXChildren` of the focused window, depth and line caps | none |
| `click {target}` | `AXPress` | CGEvent click at the element's frame centre |
| `type {target, text}` | set `AXFocused`, then set `AXValue` | CGEvent key events (Unicode string events) |
| `press {key}` | CGEvent with modifiers (`cmd+s`) | none |
| `menu {path}` | walk `AXMenuBar` by title: `File > Export…` | none |
| `select {target, value}` | `AXPress` the popup, then the item | none |
| `text {target}` / `extract {target}` | `AXValue`, `AXTitle`, `AXRows` of a table | none |
| `scroll {target}` | `AXScrollToVisible` | CGEvent scroll wheel |
| `wait {quiet_ms}` | AXObserver quiet window | none |
| `ocr {window}` | Vision `VNRecognizeTextRequest` on a window capture: text lines with boxes, `text "Send" @v3` | none |
| `screenshot {annotate}` | ScreenCaptureKit window capture, numbered boxes from `AXFrame` or OCR | none |
| `open {app}` / `windows` / `focus {window}` | NSWorkspace, `AXWindows`, `AXRaise` | none |

The menu action is the most reliable lever on the Mac: almost every native
command lives in the menu bar with a stable title.

## Seeing the app: cheapest step first

The model gets text whenever it can. An image is the last resort.

1. AX tree: `button "Send" @a7`. No image, fewest tokens.
2. On device OCR when the tree is empty or thin (likely Viber). Apple's
   Vision framework reads text from a ScreenCaptureKit capture, on this Mac,
   for free. Each word comes with its box, so okyra turns it into
   `text "Send" @v3`, and `click @v3` hits the box centre with CGEvent.
3. Numbered screenshot: okyra draws a numbered box on each element found by
   AX or OCR, and the model answers "click 7", not raw `x,y`.

`snapshot` picks the step on its own: it falls to OCR when the AX tree has
fewer than a few named elements, and says which step it used. Refs `@v<n>`
die on the next capture, since pixels carry no identity.

Not proved yet: OCR speed and accuracy on WhatsApp and Viber. Bench task t21
runs the same Viber task three ways (tree, OCR, screenshot) and compares
tokens, time and success.

## Permissions: the hard part, solved once

macOS grants Accessibility per code identity. Today `~/.local/bin/okyra` is
an unsigned copy, and every rebuild changes its hash, so the grant would drop
on every `scripts/install-local.sh`.

Plan:

1. Ship the AX side as a small signed app bundle, `Okyra Helper.app`, with a
   stable bundle id (`net.sthlabs.okyra.helper`) and a stable signature
   (Developer ID, or a local self signed certificate during the build phase).
   The grant then survives rebuilds.
2. Start it as a login item with `SMAppService` so it is its own responsible
   process. A CLI started from Terminal would otherwise borrow Terminal's grant.
3. `okyra app doctor` checks `AXIsProcessTrustedWithOptions`, the Screen
   Recording grant, and opens the right System Settings pane when one is
   missing. The person flips the switch; okyra never does.

Permissions needed: Accessibility (read and act), Screen Recording (only for
screenshots and window titles). No Input Monitoring: okyra posts events, it
does not listen to keys.

## Safety rules (built in, not optional)

AX can drive every app, including password managers and System Settings.

- Allowlist per agent: an agent names the apps it may touch
  (`--apps Mail,Notes`). Anything else is refused.
- Hard denylist that no flag lifts: Keychain Access, 1Password, Bitwarden,
  System Settings Privacy and Security panes, Terminal, iTerm, okyra Helper.
- Secure text fields (`AXSecureTextField`) are never typed into. The
  snapshot marks them `(password)`, as the browser does.
- Handoff: `handoff {message}` shows a small floating panel with a Done
  button, for sign ins and anything irreversible.
- Kill switch: a global shortcut and a menu bar item stop every desktop
  action at once.
- Control: if the person moves the mouse or types in the app okyra is
  driving, okyra pauses, as the extension does for tabs today.

## What will not work, said plainly

| Case | Why | What okyra does |
| --- | --- | --- |
| Games, canvas tools (Figma canvas, Blender viewport) | no AX tree for drawn pixels | vision: screenshot plus `x,y` click |
| Electron apps (Slack, VS Code, Discord) | tree is empty until asked | set `AXManualAccessibility = true` on the app once; then it works |
| Java Swing and some cross platform toolkits | weak or missing AX | vision fallback |
| Password and secure input fields | secure event input blocks synthetic keys | refused by design |
| Apps in another Space or minimised | some actions need the window on screen | `focus` raises it first; reported if it cannot |
| Background clicks | most apps need focus for real clicks | `AXPress` works in background; CGEvent clicks bring the app forward |
| Linux and Windows | different APIs (AT-SPI, UI Automation) | out of scope; the crate shape leaves room |

## Install in Claude Desktop, Cowork and Claude Code (draft 2026-11-21)

Goal: a person installs one thing per client, and desktop control works on
the first call. okyra sits beside built in computer use. It does not
replace it.

```mermaid
flowchart LR
  CD[Claude Desktop / Cowork] -->|stdio| M[okyra mcp: thin, no AX calls]
  CC[Claude Code] -->|stdio| M
  M -->|unix socket| H[Okyra Helper.app: owns Accessibility and Screen Recording]
  H -->|AX + CGEvent| APPS[Mail, Notes, WhatsApp]
  H -->|CDP| B[Brave]
```

### The permission trap

A stdio MCP server runs as a child of the app that starts it. macOS gives
the Accessibility grant to the responsible process, so the grant would land
on Claude.app or on the terminal (Ghostty, Terminal), not on okyra. Then
every other app started from that terminal would inherit the power too.

Rule: `okyra mcp` never calls AX, CGEvent or ScreenCaptureKit itself. It
forwards requests to `Okyra Helper.app` (commit 8), which is its own
responsible process and holds both grants. Read in Apple docs only, not
proved; spike S1 below proves it.

### One install per client

| Client | Install | Licence key |
| --- | --- | --- |
| Claude Desktop and Cowork | `.mcpb` desktop extension, double click. Bundles the `okyra` binary and installs the helper on first run | the extension's sensitive `user_config` field, kept in Keychain, never typed in chat |
| Claude Code | a plugin with the MCP server and `SKILL.md` together | `okyra license set` in the terminal |
| Claude Code, by hand | `claude mcp add okyra -- okyra mcp` | same |

The `.mcpb` and the plugin both need the notarized binary (task D1).
Without it Gatekeeper blocks the bundled binary on any other Mac. Until D1,
installs happen only on this Mac.

### Setup that checks itself

- MCP tool `okyra_doctor` and CLI `okyra app doctor` report: helper running,
  Accessibility granted, Screen Recording granted, licence valid, extension
  connected. Each failure names the System Settings pane and opens it. The
  person flips the switch; okyra never does.
- The first `okyra_app_*` call runs the doctor on its own and returns its
  report instead of a bare error, so the agent can tell the person what to do.

### Tool contract beside computer use

- Desktop tools are named `okyra_app_*`, so they never clash with
  `mcp__computer-use__*`.
- Each description says when to pick it: apps with a text interface (AX
  tree or OCR). Canvas tools, games and drawn pixels stay with computer use.
- The skill says the same: try `okyra_app_snapshot` first, fall back to
  computer use when okyra reports an empty tree and OCR finds nothing.

### The speed claim must be measured

Built in computer use already has `app_ax_find` and `app_batch` (seen in a
Claude Code session tool list, 2026-11-21). So okyra's edge must come from
the whole compact tree in one snapshot, plans that end in `extract`, AXObserver
settle instead of sleeps, and browser plus desktop in one daemon. Bench tasks
t18 to t21 run three arms: `skill` (okyra), `cu` (built in computer use),
`shot` (screenshots only). Report turns, tokens, seconds and success. No
speed claim goes on the landing before this table exists.

### Spike results (2026-11-21, Claude Desktop with Claude Code 2.1.330)

Method: the process tree (`ps -axo pid,ppid,comm`), the macOS call
`responsibility_get_pid_responsible_for_pid` (it names the process that
TCC, the permission system, charges for a grant), and Claude Desktop's logs
in `~/Library/Logs/Claude/`.

S2, who gets the grant. Proved for the processes below.

| Process | Started by | Responsible process |
| --- | --- | --- |
| `mcp-grafana` (a desktop extension) | Claude.app through `Contents/Helpers/disclaimer` | itself |
| `claude` (a Claude Code session in the app) | Claude.app through `disclaimer` | itself |
| `rea-agents mcp` (an MCP server of that session) | `claude` | `claude` |
| `okyra` daemon (pid 1546 that day) | a shell | `osascript` |

What it means:

- A desktop extension is its own responsible process. Claude Desktop
  disclaims it. So a `.mcpb` that runs the okyra binary would get its own
  grant, not Claude.app's.
- An MCP server under Claude Code borrows the grant of the `claude` binary.
  That binary lives at a path with its version in it
  (`claude-code/2.1.330/...`), so a grant there drops on every Claude Code
  update. Under a terminal it borrows the terminal's grant.
- The daemon's grant follows whatever shell started it first.
- So the helper split stays: `Okyra Helper.app` holds the grant, every
  front end forwards to it. It is the only design that works the same in
  all three clients.

S1, does Cowork reach host MCP servers. Strong evidence, not proved end
to end.

- Cowork runs as `LocalAgentModeSessions` in the app, with its tools in a
  VM (`coworkd.log`, `cowork_vm_*.log`). Those VM logs never mention MCP.
- The app's `main.log` shows `[localMcpBridge] announcing <server>: N
  tool(s)` for every installed desktop extension (Control Chrome, Figma,
  Grafana MCP Server) and plugin. Those servers run on the host Mac (seen in
  `ps`), so the bridge carries their tools to sessions that do not run them.
- `claude_desktop_config.json` had no `mcpServers` that day, so it is not
  checked whether hand configured servers are bridged too. Only extensions
  and plugins were seen.
- Inference: a `.mcpb` desktop extension is the path into Cowork, and its
  binary runs on the host, where AX works. Not proved until an okyra
  extension answers a call from a Cowork task.

Still to prove: install a test `.mcpb` that runs `okyra mcp` and call
`okyra_status` from a Cowork task. That needs the person to start the
Cowork task in the app.

## Build status (2026-11-22)

Built and tested with fakes and the real daemon, not yet against a live
app: this session's shell has no Accessibility grant.

| Commit | State |
| --- | --- |
| 4 snapshot, 5 click type press menu open | done, unit tests on a fake AX tree |
| 6 AXObserver settle, `wait` | done; the quiet rule is tested, the observer only live |
| 7 `Request::App`, MCP `okyra_app` (many steps in one call) | done, MCP to daemon test |
| 8 helper app, `okyra doctor` | done; launch blocked here, see below |
| 9 denylist, `OKYRA_APPS`, `okyra desktop off` | done; handoff panel and global shortcut not yet |
| 10 OCR and numbered screenshots | not started: needs the Screen Recording grant to test |
| 11 Electron switch | done (`AXManualAccessibility`) |
| 12 docs | README, SKILL.md, this section; SAVINGS.md waits for the bench |
| 13 `okyra_doctor` | done |
| 14 Claude Code plugin | `plugin/`, see its README |
| 15 `.mcpb` | waits for D1 (notarized binary) |

Bench tasks t18 to t21 are not run: every one needs the live grant.

What changed from the plan, and why:

- No `SMAppService`. The client starts the helper's daemon with
  `open -n -g -j -a "Okyra Helper.app" --args daemon`. LaunchServices then
  makes the helper its own responsible process, which is all the grant
  needs. A login item adds nothing until the helper has to run at login.
- The helper runs its own daemon on `okyra-helper.sock`; only desktop
  steps and `doctor` go there. The browser daemon stays as it was, so
  agents that drive Brave are not touched.
- Signing: an Apple issued certificate does not work for a local build.
  One "Apple Development" identity was revoked by Apple while the keychain
  still listed it as valid (AMFI killed the binary, exit 137, error
  -2147409652). The other ran into Gatekeeper ("Code did not match any
  currently allowed policy"), which wants notarization. So the owner
  decision stands: `scripts/make-signing-cert.sh` makes a self signed
  "Okyra Local Signing" identity, and `scripts/build-helper.sh` uses it.
- Gatekeeper also holds any app bundle written by a process it does not
  count as a developer tool: files this agent session writes carry
  `com.apple.provenance` from the Claude app. So the helper must be built
  by `scripts/install-local.sh` from the owner's own terminal. The build
  script runs the signed binary once and refuses to install one that
  macOS will not start.

## Plan in commits

Each one compiles and passes `scripts/check.sh` alone.

0. Spike S1 and S2 (no commit, findings written into this file).
1. `okyra-desktop` crate skeleton: Linux stub, macOS module, typed errors. Wired into the workspace.
2. AX FFI wrapper: `AxElement`, attribute reads, safe drop. Unit tests on the
   pure parts (role mapping, line format). One `#[ignore]` live test against
   TextEdit, run by hand with the grant.
3. Worker thread with CFRunLoop and channel; messaging timeout; hung app test
   with a fake.
4. `snapshot` for a named app, CLI `okyra app <name> snapshot`. Bench task t18
   (TextEdit fixture document): tokens and time against a screenshot only run.
5. `click`, `type`, `press`, `menu`. Bench task t19: save a TextEdit file by menu.
6. AXObserver settle and `wait`. Bench: steps per task with and without settle.
7. Daemon request `Request::App` and MCP tool `app`. Daemon and MCP tests.
8. `Okyra Helper.app` bundle, signing script, `SMAppService`, `okyra app doctor`.
9. Safety: allowlist, denylist, secure field refusal, handoff panel, kill switch.
10. Vision path: ScreenCaptureKit capture, on device OCR with `@v` refs,
    numbered screenshot boxes, and the automatic fall from tree to OCR.
    Bench task t21.
11. Electron switch and a Slack or VS Code bench task.
12. Docs: `docs/SAVINGS.md` section, README, skill update.
13. `okyra_doctor` MCP tool and the first call self check.
14. Claude Code plugin: MCP server plus skill, tested with a fresh install.
15. `.mcpb` desktop extension with Keychain licence field, after D1.
    Tested in Claude Desktop and, if S1 allows, in Cowork.

Commits 1 to 6 prove the idea in about a week of work. 7 to 12 make it safe
to hand to other agents. 13 to 15 let other people install it.

## Owner decisions (2026-11-20)

1. Signing: a local self signed certificate until B8.
2. First target apps: Mail, Notes, Finder.
3. Licence: desktop control is in the same licence tier.
4. Also wanted: WhatsApp and Viber.

## WhatsApp and Viber

How each app is built, read from the bundles on this Mac (2026-11-20):

| App | Version | Toolkit | AX outlook |
| --- | --- | --- | --- |
| WhatsApp (`net.whatsapp.WhatsApp`) | 26.46.17 | Mac Catalyst: UIKit, SwiftUI, WebKit | good: Catalyst maps UIKit accessibility to AX (not proved yet) |
| Viber (`com.viber.osx`) | 29.5.0 | Qt 6.11, Qt Quick (QML), QtWebEngine | weak to medium: depends on the app's own Qt accessible names (not proved yet) |

Plan:

- WhatsApp: first desktop app after Mail, Notes, Finder. Bench task t20:
  open a named chat and read its last 5 messages.
- WhatsApp fallback: okyra already drives `web.whatsapp.com` in the browser.
- Viber: spike the AX tree first. If names are missing, use keyboard
  shortcuts plus the vision path. Viber has no web client to fall back on.
- Sending a message is an outward action. okyra asks the person to confirm
  each send, through `handoff`, unless the agent's allowlist says otherwise.
- No bulk or unsolicited messages. WhatsApp's terms ban automated bulk
  sending and can ban the account.
