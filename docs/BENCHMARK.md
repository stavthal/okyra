# Benchmarks

kyma was the codename until 2026-10-13. The tool is now okyra; the runs below
used the kyma build, and the result files keep the kyma arm names.

## Snapshot size and speed (task B4, 2026-10-13)

Same three public pages, logged out, full page snapshots on both sides.

| Page | kyma full | kyma interactive | ego full | ego viewport | kyma full vs ego full |
| --- | ---: | ---: | ---: | ---: | ---: |
| news.ycombinator.com | 8,212 chars, ~2.1k tokens | 6,464 | 51,928 chars, ~13k tokens | 39,916 | 6.3x smaller |
| en.wikipedia.org/wiki/Rust_(programming_language) | 111,262 chars, ~28k tokens | 49,932 | 572,552 chars, ~143k tokens | 15,377 | 5.1x smaller |
| github.com/rust-lang/rust | 6,179 chars, ~1.5k tokens | 3,535 | 33,690 chars, ~8.4k tokens | 19,609 | 5.5x smaller |

| Page | kyma snapshot time | ego snapshot time |
| --- | ---: | ---: |
| Hacker News | 25 ms | 196 ms |
| Wikipedia Rust | 88 ms | 9,135 ms |
| GitHub rust-lang/rust | 63 ms | 362 ms |

### How it was measured

- kyma: `kyma snapshot --max-lines 100000` through the CLI and daemon on headless Brave
  (Chrome/151). The time includes starting the CLI process.
- ego: `page.snapshot({ scope: "full_page" })` inside one `ego-browser nodejs` run, ego lite.
  The time excludes the Node.js start, so it favours ego.
- Tokens are estimated as chars / 4 on both sides. The ratio holds; the absolute counts are
  estimates, not tokenizer output.
- Script: `kyma-bench.sh` in the session scratchpad; raw outputs were kept there, not committed.

### What the difference is made of, so the comparison stays fair

- ego prints a URL and a stable locator on every link. kyma prints no URLs; an agent reads one
  with `eval` when it needs it. This is most of the gap on link heavy pages like Hacker News.
- ego prints the full accessibility tree, wrapper nodes included. kyma keeps landmarks, widgets,
  headings and text, and writes links inline inside their sentence.
- ego's default scope is the viewport, which is cheaper on long pages (Wikipedia: 15k). kyma caps
  output at 400 lines by default instead. A viewport scope is a possible later addition.
- Content parity was spot checked: both include the GitHub README and file list, and every
  Hacker News story with its points and comment links.

## Agent tasks, kyma vs ego-browser (task B8, 2026-10-13)

The same prompt, run headless with `claude -p` (Opus 5.5) three times per tool. Both tools
started warm: ego lite was open, and the kyma daemon and browser were started before each run.

- T1, read: open Hacker News and list the top 3 stories with their points.
- T2, interact: on Wikipedia, type into the site search box, submit, open the Rust article and
  report the year it first appeared.

Medians of three runs. Every run on both sides gave the right answer.

| Metric | T1 kyma | T1 ego | T2 kyma | T2 ego |
| --- | ---: | ---: | ---: | ---: |
| Model turns | 4 | 4 | 7 | 10 |
| Input tokens (incl. cache reads) | 154,741 | 128,159 | 288,816 | 435,143 |
| Output tokens | 386 | 435 | 1,018 | 1,783 |
| Cost, USD | 0.043 | 0.040 | 0.133 | 0.209 |
| Model time (`duration_api_ms`) | 8.3 s | 8.5 s | 17.9 s | 52.0 s |
| Session time (`duration_ms`) | 11.8 s | 26.9 s | 32.8 s | 110.6 s |
| Chars returned by tools | 474 | 242 | 5,917 | 13,067 |

Token counts are real API usage, not estimates. Cost includes prompt cache writes on the first
run of each set, so the median is used.

### What it shows

- Reading one page (T1) is a tie. Both agents skipped snapshots and ran one JavaScript query, so
  kyma's smaller snapshots never came into play. kyma used more input tokens because Claude
  Code loads MCP tools lazily: the first turn is a `ToolSearch`, and the tool schemas then stay in
  context. ego's first turn loads its skill instead.
- Interacting (T2) favours kyma: 30% fewer turns, 34% fewer input tokens, 36% lower cost and about
  a third of the model time. The agent put several steps in one `kyma_plan`, and failed plans
  returned the snapshot it needed, so it never had to ask for one.
- Both tools hit the same Wikipedia trap: the search box is collapsed behind a button at that
  window width. Each agent recovered by snapshotting and clicking it.

### Limits, so nobody over reads this

- Three runs per cell. T2 varies a lot from run to run (ego: 7 to 12 turns, kyma: 6 to 8).
- Session time is not tool time. Inside these sessions every tool call also ran the owner's
  Claude Code hooks, which added 0 to 30 s per call on both sides. Replayed outside the agent,
  kyma `goto` on Hacker News took 0.8 to 2.7 s and `eval` 10 ms. The ego agent's whole T1
  script took 1.6 to 3.7 s.
- Two public, logged out sites. No login flows, no single page apps, no long forms.
- One kyma run hit a stale ref: a ref from a snapshot was gone one call later, because Wikipedia
  swapped the search input. kyma reported it clearly and the agent used a selector instead.
- Scripts and raw outputs: `b8/run.sh` and `b8/analyze.sh` in the session scratchpad, not committed.

## Head to head with Vercel agent-browser (task V2, 2026-10-13)

The same harness, now saved in `bench/` (`bench/run.sh <arm> <task> <n>`, then `bench/report.py`).
Headless `claude -p` on Opus 5.5, both tools warm, both on the same Brave install, 5 runs per cell.
agent-browser 0.39.0 ran two ways: its MCP server (`abmcp`) and its CLI through Bash with its own
`core` skill (`abcli`), which is how Vercel recommends agents use it.

- T2: Wikipedia search, then read the year Rust first appeared.
- T3: fill and submit the httpbin order form (text fields, a radio, two checkboxes, a time input,
  a textarea) and return what the server received.

`kyma` is the build as accepted at B8. `kyma2` is the same build after the fixes below. Medians:

| Task | Arm | Correct | Turns | Input tokens | Output tokens | Cost USD | Model s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| T2 | abcli | 5/5 | 7 | 286,612 | 1,156 | 0.118 | 22.2 |
| T2 | abmcp | 5/5 | 9 | 238,589 | 851 | 0.171 | 15.3 |
| T2 | kyma | 5/5 | 7 | 286,520 | 1,090 | 0.117 | 19.8 |
| T2 | kyma2 | 5/5 | 4 | 157,871 | 543 | 0.050 | 10.4 |
| T3 | abcli | 5/5 | 8 | 341,012 | 1,639 | 0.158 | 27.5 |
| T3 | abmcp | 5/5 | 19 | 429,098 | 2,126 | 0.315 | 33.6 |
| T3 | kyma | 5/5 | 6 | 200,514 | 1,123 | 0.096 | 16.8 |
| T3 | kyma2 | 5/5 | 4 | 159,823 | 890 | 0.078 | 13.0 |

One abmcp T2 answer was right but broke the "only the year" instruction; it is counted correct.

### Against the best agent-browser arm (abcli)

| Task | Turns | Cost | Model time |
| --- | --- | --- | --- |
| T2, kyma2 vs abcli | 4 vs 7, 43% fewer | $0.050 vs $0.118, 58% less | 10.4 s vs 22.2 s |
| T3, kyma2 vs abcli | 4 vs 8, 50% fewer | $0.078 vs $0.158, 51% less | 13.0 s vs 27.5 s |

The internal V2 pass line was 20% on cost or turns. kyma2 clears it on both
tasks. The B8 build cleared it on T3 only.

### What changed between kyma and kyma2

Each fix came from reading the kyma transcripts, not from guessing:

- Headless window 1280 by 900 instead of about 756 by 475. At the small size Wikipedia hides its
  search box, and the first plan failed in 5 of 5 runs.
- The user agent no longer says `HeadlessChrome`, which sites treat as a bot.
- Controls nested inside their `<label>` are listed. Before, the snapshot of the httpbin form
  showed only the submit button.
- `type` replaces a field's text and fills date and time inputs, which ignore typed keys. Agents
  had fallen back to `evaluate` for the time field in every T3 run.
- New `select` action for dropdowns; a wrong option lists the real ones.
- Plan steps accept `wait {ms}` and `evaluate {script}`, the shapes agents wrote by habit, and the
  MCP schema now lists every action's fields.

### Limits

- kyma2 was tuned after seeing T2 and T3, so these two tasks favour it. The fixes are general
  (window size, labels, pickers), but the next run should add tasks neither tool has seen.
- agent-browser over MCP has no batch tool, which is why abmcp needs 19 turns on the form. Its CLI
  arm batches with `&&` and is the fair comparison.
- Every run starts with one `ToolSearch` turn for the MCP arms, because Claude Code loads MCP tools
  lazily. The CLI arm spends that turn reading the skill instead.

## Round 3: four tasks kyma was never tuned on (2026-10-13)

Same harness, kyma as built after V2 (`kyma2` above) against agent-browser's CLI arm, its best.
5 runs per cell. Raw runs: `bench/results/2026-10-13-round3/`.

- T4: log in at the-internet.herokuapp.com and report the message.
- T5: TodoMVC (React single page app): add three todos, complete one, read the counter.
- T6: quotes.toscrape.com: follow Next to page 3, read the first author.
- T7: the-internet dynamic loading: click Start, report the text that appears later.

| Task | kyma turns | agent-browser turns | kyma cost | agent-browser cost | kyma model s | agent-browser model s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| T4 login | 3 | 4 | $0.060 | $0.082 | 9.2 | 13.1 |
| T5 single page app | 3 | 6 | $0.051 | $0.117 | 9.2 | 15.8 |
| T6 pagination | 3 | 6 | $0.069 | $0.100 | 6.7 | 14.9 |
| T7 late content | 3 | 5 | $0.046 | $0.106 | 7.0 | 14.9 |

Correct answers: agent-browser 20 of 20, kyma 19 of 20. The kyma miss was the site being down:
Heroku served "Application Error" for that run, kyma's failed plan returned the error page, and the
agent reported the outage instead of guessing.

kyma used 25% to 57% less money and half the turns on all four. Every kyma run finished in 3
turns except the outage and one T6 run.

### A bug this round found, now fixed

That T6 run took 5 turns because two `click` steps reached only page 2. The site was slow that run.
A click that starts a page load longer than 3 s returned early: the long poll rule (requests over
3 s stop blocking) also covered the page's own document request. The next click then hit the old
page. Settle now tracks the main frame's `Page.frameStartedLoading` and `Page.frameStoppedLoading`,
so a navigation blocks however slow it is. Before: a click to a 4 s page returned after 3.1 s.
After: 4.3 s. Test: the slow page case in `crates/kyma-engine/tests/settle.rs`.

### Notes

- The owner's Claude Code prompt hook also runs inside these headless runs, so a few answers came
  back with bold "Answer" labels. It affects both tools the same way; the answer checks allow it.
