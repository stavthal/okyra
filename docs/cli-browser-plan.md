# CLI browser and request filtering: plan

**Date:** 2026-12-11 · **Branch:** `feat/cli-browser` · **Status:** Phase 0 done, waiting for the owner's go

Tags: [verified] means read in the code on 2026-12-11. [proposed] means new design in this file.

## Short version

Most of the asked CLI browser already exists. okyra already has a shared
library crate, a warm daemon on a Unix socket, a thin CLI that starts the
daemon on first use, and snapshot refs that stay stable. The real new work is
request filtering, a DOM stable ready mode, a `read` command, and a few CLI
aliases. Phase 3 is not needed. Phases 4 and 5 shrink to small gaps.

## Current architecture [verified]

| Crate | Job |
| --- | --- |
| `okyra-cdp` | Raw CDP client: one WebSocket (`tokio-tungstenite` 0.30), replies matched by id. Launches Chromium (`launch.rs`) or attaches to a running browser, or relays through the okyra extension (`relay.rs`). No CDP library such as chromiumoxide. |
| `okyra-core` | The hexagon port (`Surface` trait). No CDP, no runtime. |
| `okyra-engine` | `Session`, `Page`, `Action`, `Plan`, settle logic, snapshot JS. Used by every front end. This is already the "core" library. |
| `okyra-desktop` | Native Mac apps through Accessibility. |
| `okyra` | One binary: CLI (`clap` 4), `okyra daemon`, `okyra mcp`, line JSON protocol (`protocol.rs`). |

Flow of one CLI call:

```
okyra goto <url>
   │ client.rs: connect to ~/.../okyra.sock, spawn `okyra daemon` if absent
   ▼
daemon.rs  ── one JSON line ──►  Session::run(page, Action::Goto)
   │                                   │ okyra-engine/page.rs
   │                                   ▼
   │                              okyra-cdp ── WebSocket ──► Chromium
   ◄── one JSON line (result) ─────────┘
```

The MCP server (`mcp.rs`, 30 tools such as `okyra_goto`, `okyra_snapshot`,
`okyra_network`, `okyra_handoff`) speaks to the same daemon over the same
socket. So CLI and MCP already share one core.

Facts that shape the plan:

- **No request interception exists.** No `Fetch.*` or `Network.setBlockedURLs` anywhere. The Network domain is on for settling and for `okyra_network` (`logs.rs`).
- **Settling** (`settle.rs`): counts in flight requests plus a MutationObserver binding. `goto` waits for 500 ms quiet (`LOAD_QUIET`, `page.rs:24`) with a 10 s cap (`SETTLE_TIMEOUT`). Requests over 3 s stop blocking. It already waits on network and DOM together, not on network idle alone.
- **Refs** (`snapshot.js`): `role "name" @e12`. An element keeps its ref across snapshots (`WeakMap` in `window.__okyra`).
- **Daemon** (`daemon.rs`): idle exit after 1800 s by default, `--idle-secs` sets it. Auto start in `client.rs:180` (`spawn_daemon`).
- **Profile** (`launch.rs:115`): a launched browser gets a throwaway `okyra-profile-*` temp dir. Cookies live as long as the daemon, then go. Attach and extension modes use the person's real browser, so cookies persist there.
- **Existing commands** cover `goto`, `snapshot`, `click`, `type`, `scroll`, `pages` (tabs), `status`, `stop`, `text`, `extract`. `back` exists only inside `Plan` follow steps (`page.rs:1542`), not as a command. No `read`.
- **Benchmarks** today are agent benchmarks (`bench/run.sh`, real `claude` runs). There is no page load benchmark.

## Chosen crates

| Need | Choice | Version | Why |
| --- | --- | --- | --- |
| Ad and tracker matching | `adblock` (Brave) | 0.13.7, updated 2026-12-10, 412k recent downloads | The engine inside Brave. Parses EasyList and EasyPrivacy, matches by URL, source URL and request type. Serializes a compiled engine, so a warm start skips parsing. |
| List download | `ureq` [proposed] | check at Phase 2 | Small blocking HTTP client with rustls. Runs on `spawn_blocking` once a week. No `reqwest` or hyper stack in the tree today. |
| CLI | `clap` | 4.6.10 | Already used. Nothing to add. |
| Main content | `dom_smoothie` | 0.20.0, MIT, updated 2026-11-21, 862k recent downloads | A Rust port of Mozilla Readability.js. Takes the page HTML (`DOM.getOuterHTML` or `document.documentElement.outerHTML`), returns title and clean text. Plain unit tests on saved HTML. Rejected: `readability` 0.3.0 (old arc90 port), `readability-rust` 0.1.0 (new, little use), `readable-readability` 0.4.0 (quiet repo). |
| Socket protocol | keep the existing line JSON | none | It is JSON over a Unix socket already, with tests (`crates/okyra/tests/daemon.rs`). `jsonrpsee` 0.26.2 has no Unix socket server and would add a large tree. Switching the envelope to JSON-RPC 2.0 changes nothing for speed and breaks the MCP server and installed CLIs. |

## Design of the new parts [proposed]

**Filtering** lives in `okyra-engine`, two modules:

- `filter.rs`: pure logic, no CDP. `Profile { Full, Fast, Reader }`, a `Policy` (which resource types to block, whether adblock is on), and `decide(url, source_url, resource_type) -> Block | Allow`. Unit tests with fixed URLs.
- `intercept.rs`: per page. For `full` it does nothing, so a `full` page has zero new cost and current behaviour. Otherwise it calls `Fetch.enable` and answers each `Fetch.requestPaused` with `Fetch.failRequest` (`BlockedByClient`) or `Fetch.continueRequest`.
- Lists cache in `~/.local/share/okyra/filters/` (`easylist.txt`, `easyprivacy.txt`, a compiled `engine.dat`, a timestamp). Older than 7 days: refresh in the background, keep using the old engine. No network on first run: block by resource type only and say so in `status`.

**Profiles**

| Profile | Blocks |
| --- | --- |
| `full` | nothing (MCP default) |
| `fast` | ads, trackers, media, fonts |
| `reader` | `fast` plus images and stylesheets |

Set per page: `goto --profile fast`. A new optional `profile` field on `Action::Goto` with a serde default, so MCP calls and old clients work unchanged. Daemon default from `OKYRA_PROFILE`, else `full`.

**DOM stable ready mode**: an optional `ready` field on `goto`: `settled` (today's behaviour, the default) or `dom` (return after 300 ms with no DOM mutation, ignoring requests, 8 s cap). Both numbers configurable.

**read**: new `Action::Read`, returns title plus main text from `dom_smoothie`. Falls back to the page's visible text when Readability finds nothing.

## Risks

1. **Fetch costs a round trip per request.** Every paused request waits for okyra's answer. On a direct WebSocket that is well under 1 ms. Through the extension relay it is more. Mitigation: `full` never enables Fetch; Phase 2 measures the cost on each profile.
2. **Filtering the person's real Brave.** In extension mode okyra drives tabs in the owner's browser. Fetch is per target, so only okyra's own tabs are filtered. Still, the default stays `full`.
3. **Licence.** `adblock` is MPL-2.0. Using it unchanged as a dependency is allowed in a closed product; the notice must ship. The notices file needs a line (see commit `b6b53ed`). Owner should confirm.
4. **Live sites drift.** Request counts change between runs. Phase 1 runs each site 3 times and reports the median, with a headless launched Chromium, never the owner's Brave.
5. **Ref format.** The ask shows `[12] button "Sign in"` and `okyra click 1`. Today it is `button "Sign in" @e12`. Changing the line format changes every MCP snapshot and the agent benchmark numbers. See the question below.
6. **Blocking breaks pages.** Blocked stylesheets can hide content behind JS that waits for CSS; blocked scripts from tracker lists can break checkout flows. That is why `full` is the default and filtering is opt in.

## Phase plan, adjusted

| Phase | Work | Size |
| --- | --- | --- |
| 1 | `crates/okyra-engine/examples/loadbench.rs`: launches headless Chromium, loads 5 sites (BBC News, Hacker News, Wikipedia article, a recipe page, an Amazon product page) 3 times each. Records request count and bytes from `Network.loadingFinished` `encodedDataLength`, time to `DOMContentLoaded`, and time to okyra settled. Writes `docs/bench-baseline.md`. | small |
| 2 | `filter.rs`, `intercept.rs`, list cache, `--profile`, `ready: dom`. Tests: blocked vs allowed URLs, `full` sends no `Fetch.enable` (fake browser). Re-run loadbench per profile, write `docs/bench-filtered.md`. Run the agent regression set t1 to t9 on `skill` per CLAUDE.md. | medium, the main phase |
| 3 | Skip: `okyra-engine` is already the core library, and `okyra-core` already names the port crate. | none |
| 4 | Daemon exists. Gaps: opt in persistent profile dir (`OKYRA_PROFILE_DIR`) so logins survive a daemon restart; a round trip test that the daemon starts, answers, and exits on idle (extend `tests/daemon.rs`). | small |
| 5 | Add `read`, `back`, `tabs` (alias of `pages`), `goto --profile`, `snapshot --compact` (alias of `-i`), numeric refs (`click 12` means `e12`), and `--json` on every command. Tests for ref stability and the aliases. | small to medium |

End to end check: `okyra goto news.ycombinator.com && okyra snapshot --compact && okyra click 1 && okyra read`.

## Questions for the owner

1. Ref format: keep `@e12` in the output and accept `click 12` as well (no MCP change), or switch the CLI output to `[12] button "Sign in"` (CLI only)?
2. OK to add `adblock` (MPL-2.0), `dom_smoothie` (MIT) and `ureq` (MIT or Apache-2.0)?
3. OK to keep the line JSON protocol instead of JSON-RPC 2.0?
