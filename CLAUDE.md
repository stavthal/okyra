# okyra

A browser control layer for AI agents, written in Rust. It drives Chromium
through the Chrome DevTools Protocol (CDP). It is not a Chromium fork. The
name is from ὠκύς (okys, swift), picked by the owner on 2026-10-13 (task N2).
It was called kyma until then, so older docs and benchmark files say kyma.

## Why it exists

ego-browser starts a new Node.js process for every call and makes the agent
take one model turn per step. okyra attacks the real costs, in this order:

1. Model turns: one call runs a whole plan (fill, click, wait, extract).
2. Tokens: compact accessibility snapshots instead of page dumps.
3. Process start: a persistent daemon holds the CDP session; the CLI is thin.
4. Waiting: push "page settled" events instead of polling and sleeps.

Rust alone only fixes item 3. Every feature must say which cost it cuts.

## Layout

| Path | Job |
| --- | --- |
| `crates/okyra-cdp` | CDP client: one WebSocket, replies matched to commands by id |
| `crates/okyra-engine` | Session, pages and actions, shared by every front end |
| `crates/okyra` | CLI, daemon (`okyra daemon`), MCP server (`okyra mcp`) and the line JSON protocol |
| `brand/` | Logo directions and brand sheet (N5) |
| `docs/` | Decisions, benchmarks |
| `bench/` | Agent benchmark harness: `bench/run.sh <arm> <task> <n>`, then `bench/report.py` |

## Commands

- Build: `cargo build`
- Test: `cargo test`
- Lint: `cargo clippy --all-targets -- -D warnings`
- Format: `cargo fmt --check`
- All three, as the push gate runs them: `scripts/check.sh`
- Put this checkout on this Mac: `scripts/install-local.sh`

## Workflow: one person, no PRs

Stavros works alone here (2026-11-06). There are no pull requests. The agent
commits and pushes to `main` itself; he watches and gives ideas.

1. Small work goes on `main` in this checkout. Work that runs beside other
   agents goes in its own worktree: `git worktree add ../okyra-<topic> -b <topic> origin/main`.
2. Before a push: `scripts/check.sh` green, and for a feature the benchmark
   steps below. Report what changed with a real example and the numbers.
3. Commit with a short subject line, no attribution trailer.
4. A worktree branch lands with `git rebase origin/main`, then
   `git push origin <topic>:main`. Delete the worktree and branch after.
5. Push to `main`: `git push origin main`. The pre-push hook runs
   `scripts/check.sh` (`.githooks/pre-push`; enable once per clone with
   `git config core.hooksPath .githooks`). Skip it only for docs only pushes,
   with `--no-verify`.
6. After a push, run `scripts/install-local.sh` so the daemon agents use is
   the new build. It keeps the old binary as `~/.local/share/okyra/okyra-previous`.
   Other agents drive Brave through it, so install only from `main`, never
   from a branch that lacks work already installed.
7. The `linux` workflow runs on every push. A red run is fixed next, on `main`.

Never commit another session's uncommitted changes in the main checkout
without reading them; they may be half done.

## Public repo

This checkout is `stavthal/okyra-private`, the working repo. The public,
Apache 2.0 copy is `stavthal/okyra`, checked out at `../okyra-public`.

- Work, commit and push here as above. Never work in `../okyra-public`.
- To publish: `scripts/publish-public.sh "<message>"`. It copies HEAD
  without the paths in `.publicignore` (business docs, sales data), runs
  gitleaks and commits in `../okyra-public`. It never pushes.
- Pushing the public commit needs the owner's yes, like anything public.
- New private files (pricing, sales, customer data) go in `.publicignore`
  in the same commit that adds them.

## Benchmarks: run them on every feature

The agent benchmark proves each feature cuts turns, tokens or time. A
feature is not done until it has been measured here.

| What | Where |
| --- | --- |
| Runner, one headless Claude Code run | `bench/run.sh <arm> <task> <n>` |
| Task list (t1 to t17) and arms | top of `bench/run.sh` |
| Right answer per task | `correct()` in `bench/report.py` |
| Local task pages | `bench/fixtures/` |
| Summary table | `bench/report.py bench/out` |
| Raw results per round | `bench/results/<date>-<round>/` |
| Written results | `docs/SAVINGS.md` (per round), `docs/BENCHMARK.md` (snapshot size and speed) |

Steps for each feature:

1. `cargo build --release`, then serve the fixtures: `python3 -m http.server 8765 -d bench/fixtures`.
2. If the feature has no task yet, add one first: a fixture page, a line in `bench/run.sh`, a check in `bench/report.py`.
3. Run the feature's task 3 times on the `skill` arm, and on `abcli` when a comparison matters.
4. Run the regression set once on `skill`: t1 to t9.
5. `BENCH_OUT=bench/results/<date>-<feature> bench/run.sh ...` keeps the round. Report with `bench/report.py bench/results/<date>-<feature>`.
6. Add a short section to `docs/SAVINGS.md`: what changed, which cost it cuts, the table, caveats.

The runs use the real `claude` CLI and cost money: 0.12 to 0.18 USD per run on Opus (2026-11-06 round).
They use their own socket (`okyra-bench.sock`), so they never touch the daemon on the user's Brave.

## Agents

| Area | Agent |
| --- | --- |
| Design and plans | Plan |
| CDP WebSocket transport, reconnects, message flow | websocket-expert |
| Hard bugs and slow paths | mattpocock-skills:diagnosing-bugs skill |
| Health check of the codebase | codebase-auditor |

## Rules

- No dash as punctuation in any prose, comments or commit messages.
- Nothing public, paid or irreversible without the owner's yes on the exact
  content.
- Commit and push to `main` yourself when the gate is green (see Workflow).
  Tags, releases to customers and anything public still need the owner's yes.
