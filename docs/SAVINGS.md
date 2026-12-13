# Savings versus Vercel agent-browser

**Date:** 2026-10-13 · **Status:** source of truth for the landing comparison and the savings calculator (task P1b). The landing page (W1, W2) uses numbers from this file only. If a number changes, change it here first.

Raw runs: `bench/results/2026-10-13-v2/` and `bench/results/2026-10-13-round3/`. Older files say kyma: okyra was renamed on 2026-10-13. In v2, okyra is the arm `kyma2` (the current build). In round 3, okyra is the arm `kyma`. Every number below is [computed] from those JSON files unless tagged otherwise.

## Headline

Across six browser tasks, 5 runs each, on Claude Opus 5.5 in Claude Code:

| Measure, average of the six task medians | okyra | agent-browser CLI | Difference |
| --- | ---: | ---: | ---: |
| Model turns per task | 3.3 | 6.0 | 44% fewer |
| Model cost per task (USD) | $0.059 | $0.114 | $0.054 less, 48% less |
| Model time per task | 9.3 s | 18.1 s | 8.8 s less, 49% less |
| Input tokens per task | 133,786 | 253,696 | 47% fewer |
| Output tokens per task | 508 | 919 | 45% fewer |
| Correct answers | 29 of 30 | 30 of 30 | the okyra miss was the test site being down, see Limits |

Cost saving per task on every task: $0.022 to $0.080, 26% to 58%.

## Method

| Item | Value |
| --- | --- |
| Dates | 2026-10-13 (both rounds) |
| Harness | Headless Claude Code, `claude -p --output-format json`, script `bench/run.sh`, summary `bench/report.py` |
| Model | `claude-opus-5-5`, standard speed, fast mode off (from `modelUsage` in each run) |
| Cost basis | `total_cost_usd` as Claude Code reports it, list price (`costBasis: "list"` in each run) |
| okyra build | the build after the V2 fixes (`kyma2` in v2, `kyma` in round 3), through its MCP server |
| agent-browser | 0.39.0, through its CLI in Bash with its own `core` skill (`abcli`), which is how Vercel recommends agents use it and was its best arm. Its MCP server (`abmcp`) ran in v2 only and was worse, see below |
| Browser | the same Brave install for both, both tools warm (daemon and browser up before each run) |
| Runs | 5 per tool per task. Medians reported, ranges kept below |
| Correctness | each answer checked by `correct()` in `bench/report.py` |
| Tasks | T2 Wikipedia search and read the infobox; T3 fill and submit the httpbin order form; T4 log in at the-internet.herokuapp.com; T5 TodoMVC React app, add three todos, complete one, read the counter; T6 quotes.toscrape.com, page to page 3, read the first author; T7 the-internet dynamic loading, read late content |
| Tuning | okyra was tuned after seeing T2 and T3. T4 to T7 were new to both tools |

Input tokens = `input_tokens + cache_creation_input_tokens + cache_read_input_tokens`. Model time = `duration_api_ms`.

## Per task, per tool (medians of 5)

| Task | Tool | Correct | Turns | Input tokens | Output tokens | Cost USD | Model s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| T2 search | okyra | 5/5 | 4 | 157,871 | 543 | 0.050 | 10.4 |
| T2 search | agent-browser CLI | 5/5 | 7 | 286,612 | 1,156 | 0.118 | 22.2 |
| T2 search | agent-browser MCP | 5/5 | 9 | 238,589 | 851 | 0.171 | 15.3 |
| T3 form | okyra | 5/5 | 4 | 159,823 | 890 | 0.078 | 13.0 |
| T3 form | agent-browser CLI | 5/5 | 8 | 341,012 | 1,639 | 0.158 | 27.5 |
| T3 form | agent-browser MCP | 5/5 | 19 | 429,098 | 2,126 | 0.315 | 33.6 |
| T4 login | okyra | 4/5 | 3 | 120,897 | 310 | 0.060 | 9.2 |
| T4 login | agent-browser CLI | 5/5 | 4 | 170,980 | 475 | 0.082 | 13.1 |
| T5 single page app | okyra | 5/5 | 3 | 121,328 | 531 | 0.051 | 9.2 |
| T5 single page app | agent-browser CLI | 5/5 | 6 | 257,069 | 743 | 0.117 | 15.8 |
| T6 pagination | okyra | 5/5 | 3 | 121,359 | 320 | 0.069 | 6.7 |
| T6 pagination | agent-browser CLI | 5/5 | 6 | 251,389 | 808 | 0.100 | 14.9 |
| T7 late content | okyra | 5/5 | 3 | 121,439 | 452 | 0.046 | 7.0 |
| T7 late content | agent-browser CLI | 5/5 | 5 | 215,111 | 694 | 0.106 | 14.9 |

## okyra saving per task, against the agent-browser CLI

| Task | Turns saved | Saving USD | Saving % | Model time saved |
| --- | ---: | ---: | ---: | ---: |
| T2 search | 3 (43%) | $0.068 | 58% | 11.8 s |
| T3 form | 4 (50%) | $0.080 | 51% | 14.5 s |
| T4 login | 1 (25%) | $0.022 | 26% | 3.9 s |
| T5 single page app | 3 (50%) | $0.066 | 56% | 6.7 s |
| T6 pagination | 3 (50%) | $0.031 | 31% | 8.2 s |
| T7 late content | 2 (40%) | $0.060 | 57% | 7.9 s |
| **Average** | **2.7 (44%)** | **$0.054** | **48%** | **8.8 s** |
| **Lowest (conservative)** | 1 | **$0.022** | 26% | 3.9 s |

Against the agent-browser MCP arm (T2 and T3 only) the saving is larger, $0.121 and $0.237 per task, because that arm has no batch tool. The landing page should compare against the CLI arm, which is the stronger and fairer opponent.

### Ranges, so nobody reads a median as a promise

Cost per run, all five runs, in order:

| Task | okyra | agent-browser CLI |
| --- | --- | --- |
| T2 | 0.245, 0.070, 0.047, 0.050, 0.044 | 0.339, 0.099, 0.150, 0.100, 0.118 |
| T3 | 0.271, 0.091, 0.062, 0.064, 0.078 | 0.156, 0.163, 0.193, 0.154, 0.158 |
| T4 | 0.263, 0.227, 0.060, 0.044, 0.039 | 0.292, 0.267, 0.078, 0.082, 0.082 |
| T5 | 0.257, 0.234, 0.045, 0.040, 0.051 | 0.320, 0.300, 0.108, 0.117, 0.085 |
| T6 | 0.255, 0.230, 0.031, 0.069, 0.041 | 0.304, 0.298, 0.100, 0.082, 0.099 |
| T7 | 0.253, 0.233, 0.046, 0.043, 0.043 | 0.307, 0.294, 0.080, 0.106, 0.047 |

The first one or two runs of most cells cost $0.23 to $0.34 for both tools. Those runs wrote 25,000 to 40,000 tokens into the prompt cache (`cache_creation_input_tokens`); later runs read it. A cold cache costs about the same extra for either tool, so it shrinks the percentage but not the dollar saving:

| Way of averaging | okyra | agent-browser CLI | Saving |
| --- | ---: | ---: | ---: |
| Average of the six task medians (mostly warm cache) | $0.059 | $0.114 | $0.054, 48% |
| Mean of all 30 runs (cold and warm) | $0.118 | $0.169 | $0.052, 31% |

So the dollar saving per task is steady at about $0.05, while the percentage is 31% to 48% depending on how often the cache is cold. Agent fleets that run many tasks back to back sit near the warm end [assumed].

## Calculator

```
monthly saving (USD) = tasks per month x (agent-browser cost per task minus okyra cost per task)
agent hours saved    = tasks per month x model seconds saved per task / 3600
```

Default inputs for the calculator:

| Input | Typical (default) | Conservative |
| --- | ---: | ---: |
| agent-browser cost per task | $0.114 | $0.082 (T4) |
| okyra cost per task | $0.059 | $0.060 (T4) |
| Saving per task | $0.054 | $0.022 |
| Model seconds saved per task | 8.8 s | 3.9 s |

Worked rows (saving per task $0.0545 typical, $0.0216 conservative; 8.82 s typical model time saved):

| Tasks per month | Saving per month, typical | Saving per month, conservative | Saving per year, typical | Agent hours saved per month (model time) |
| ---: | ---: | ---: | ---: | ---: |
| 1,000 | $55 | $22 | $654 | 2.5 |
| 10,000 | $545 | $216 | $6,542 | 24.5 |
| 100,000 | $5,451 | $2,165 | $65,418 | 245 |
| 1,000,000 | $54,515 | $21,648 | $654,180 | 2,451 |

"Agent hours" here means time the model spent generating, summed over tasks. It is not wall clock time and not human time.

### Optional: other harnesses and models

Most of the saving comes from fewer turns. In Claude Code every turn re-reads about 40,000 tokens of context (system prompt, tools, history): okyra's 3 turn tasks used about 121,000 input tokens, agent-browser's 6 turn tasks about 255,000. A harness with a much smaller context per turn, or a cheaper model, saves fewer dollars per turn. A rough estimate for another setup, not measured:

```
saving per task ≈ 2.7 turns saved x context tokens per turn x input price per token
```

Label any number from this line "estimate" on the page. Only the Claude Code and Opus 5.5 numbers above are measured.

## By model (task V4, 2026-10-14)

The six tasks above (T2 to T7) rerun on Sonnet 5.5 and Haiku 5.5, okyra against the agent-browser CLI arm. Raw runs: `bench/results/2026-10-14-v4-sonnet/` and `bench/results/2026-10-14-v4-haiku/`. The Opus 5.5 numbers above are unchanged and were not rerun.

### Method notes

| Item | Value |
| --- | --- |
| Models | `claude-sonnet-5-5` and `claude-haiku-5-5`, set with `BENCH_MODEL` (new in `bench/run.sh`; unset keeps the Opus default), confirmed from `modelUsage` in every run |
| Runs | **3 per tool per task per model** (not 5), to keep cost down. 36 runs per model |
| okyra build | release build of 2026-10-14 07:19, rebuilt from the current source before the runs |
| agent-browser | 0.39.0, the same version as above. It was no longer installed on this machine, so 0.39.0 was installed into a local scratch folder for the runs (not a global install) |
| Everything else | as in Method above: same harness, prompts, Brave install, warm tools, answer checks |
| Cost basis | `total_cost_usd` at list price. Token prices read back from the runs (USD per million, input / output / cache read / cache write): Sonnet 5.5 2 / 10 / 0.10 / 4; Haiku 5.5 0.10 / 0.50 / 0.01 / 0.20 |

**Why a second cost column.** With 3 runs, one cold prompt cache decides the median. A cold run writes about 29,000 tokens into the cache, which costs about $0.11 extra on Sonnet for either tool. On Sonnet those cold runs fell unevenly (okyra had the cold run as its median in T5, T6 and T7), so raw medians swing from +78% to -450% for reasons that have nothing to do with the tools. "Cache neutral cost" reprices each run's cache writes at the cache read price, which removes that noise and is closest to the mostly warm medians of the Opus table. Cache neutral cost is the number to quote; raw medians are kept for the record. [computed]

### Summary per model, average of the six task medians

| Model | Turns, okyra vs agent-browser | Input tokens | Cost per task, cache neutral | Saving, cache neutral | Per task range, cache neutral | Raw median cost | Correct |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Opus 5.5 (headline above, n=5) | 3.3 vs 6.0, 44% fewer | 47% fewer | $0.059 vs $0.114 (raw medians) | 48% | 26% to 58% | as left | 29/30 vs 30/30 |
| Sonnet 5.5 (n=3) | 4.2 vs 5.2, 19% fewer | 25% fewer | $0.0211 vs $0.0257 | **18%**, $0.0046 per task | -34% to 33% | $0.084 vs $0.070, okyra 20% dearer | 18/18 vs 18/18 |
| Haiku 5.5 (n=3) | 6.0 vs 8.8, 32% fewer | 44% fewer | $0.0030 vs $0.0054 | **44%**, $0.0024 per task | -4% to 69% | $0.0047 vs $0.0097, 51% | 18/18 vs 18/18 |

Mean of all runs, cache neutral: Sonnet $0.0222 vs $0.0260 (15%); Haiku $0.0030 vs $0.0054 (45%). Mean of all runs, raw: Sonnet $0.085 vs $0.082 (okyra 3% dearer); Haiku $0.0058 vs $0.0095 (39%).

### Sonnet 5.5, per task (medians of 3)

| Task | Turns okyra / ab | Cost raw okyra / ab | Cost cache neutral okyra / ab | Saving, cache neutral | Model s okyra / ab |
| --- | --- | --- | --- | ---: | --- |
| T2 search | 4 / 6 | 0.034 / 0.153 | 0.0218 / 0.0294 | 26% | 6.9 / 8.5 |
| T3 form | 5 / 6 | 0.037 / 0.045 | 0.0235 / 0.0328 | 28% | 7.3 / 11.4 |
| T4 login | 3 / 5 | 0.022 / 0.031 | 0.0162 / 0.0243 | 33% | 6.2 / 7.4 |
| T5 single page app | 7 / 5 | 0.153 / 0.034 | 0.0331 / 0.0247 | -34% | 9.5 / 11.2 |
| T6 pagination | 3 / 5 | 0.130 / 0.136 | 0.0159 / 0.0238 | 33% | 4.6 / 6.9 |
| T7 late content | 3 / 4 | 0.130 / 0.024 | 0.0158 / 0.0188 | 16% | 4.3 / 5.5 |

On T5 Sonnet took 7 turns with okyra in all three runs against 5 with agent-browser; that one task pulls the average under 20%. Without T5 the cache neutral saving would be 28%, but T5 is a fair task and stays in.

### Haiku 5.5, per task (medians of 3)

| Task | Turns okyra / ab | Cost raw okyra / ab | Cost cache neutral okyra / ab | Saving, cache neutral | Model s okyra / ab |
| --- | --- | --- | --- | ---: | --- |
| T2 search | 6 / 9 | 0.0049 / 0.0106 | 0.0032 / 0.0061 | 47% | 10.3 / 15.7 |
| T3 form | 6 / 14 | 0.0034 / 0.0149 | 0.0028 / 0.0091 | 69% | 9.8 / 30.8 |
| T4 login | 5 / 6 | 0.0073 / 0.0097 | 0.0022 / 0.0034 | 37% | 7.6 / 11.7 |
| T5 single page app | 8 / 7 | 0.0059 / 0.0090 | 0.0043 / 0.0041 | -4% | 13.8 / 14.0 |
| T6 pagination | 8 / 9 | 0.0049 / 0.0086 | 0.0040 / 0.0051 | 20% | 13.4 / 14.7 |
| T7 late content | 3 / 8 | 0.0020 / 0.0056 | 0.0017 / 0.0044 | 63% | 6.8 / 15.8 |

### What this means for marketing

- **Sonnet 5.5: the saving is under 20% (18% cache neutral, okyra dearer on raw medians). Marketing must not claim a cost saving for Sonnet.** (Superseded by Build round B10: on the B10 build Sonnet saves 30% cache neutral. See Current claims.) At most, "fewer model turns on Sonnet in our tests (4.2 versus 5.2)" may be said, with n=3 stated.
- **Haiku 5.5: the percentage holds (44% cache neutral), the dollars do not.** The saving is about $0.0024 per task, about $24 per 10,000 tasks a month. That never pays for the Team plan ($119 a month) below about 50,000 tasks a month, so the page must not use the calculator's dollar savings for Haiku users. "Fewer turns and about 44% lower model cost on Haiku 5.5 in our tests (n=3)" is supportable; any dollar figure for Haiku must use Haiku prices.
- The Opus headline and calculator stay Opus only, labelled as such.

## Untuned tasks (task V4, 2026-10-14)

Two new tasks on local fixtures in `bench/fixtures/`, written for V4 in a different style from T2 to T7 and not used to tune okyra before the runs. Prompts name the goal only, never a tool feature, and both tools have the same page. Opus 5.5, 3 runs per tool, agent-browser CLI arm. Raw runs: `bench/results/2026-10-14-v4-opus-untuned/`. The fixtures were served from `127.0.0.1:8765` with `python3 -m http.server`.

- T8 wizard (`wizard.html`): a three step account setup with client side checks and short delays between steps: name, email, country dropdown; plan radio, seats number, billing radio; review, accept terms, submit. The answer is a reference number hashed from all six inputs, so any wrong field gives a wrong answer.
- T9 table (`inventory.html`): a 56 row inventory, 10 rows per page, with category and warehouse dropdowns, an in stock checkbox and an Apply button. Task: filter to in stock Hardware and report the count and the SKU of the most expensive item (12 items over two pages).

| Task | Correct okyra / ab | Turns okyra / ab | Cost raw okyra / ab | Cost cache neutral okyra / ab | Saving, cache neutral | Model s okyra / ab |
| --- | --- | --- | --- | --- | ---: | --- |
| T8 wizard | 3/3 / 3/3 | 8 / 9 | 0.106 / 0.367 | 0.0876 / 0.0979 | 10% | 16.3 / 18.1 |
| T9 table | 3/3 / 3/3 | 6 / 6 | 0.336 / 0.321 | 0.0678 / 0.0554 | -22% | 15.0 / 10.9 |
| Average | | 7.0 / 7.5 | 0.221 / 0.344 | 0.0777 / 0.0766 | **-1%** | 15.7 / 14.5 |

Cost per run, in order: T8 okyra 0.334, 0.106, 0.103; ab 0.367, 0.382, 0.122. T9 okyra 0.328, 0.336, 0.374; ab 0.341, 0.078, 0.321. Raw medians show a 36% saving only because agent-browser had more cold cache runs on T8; cache neutral, the two tools cost the same.

**Result: on these two untuned tasks okyra saved nothing on Opus 5.5.** Turns were nearly equal (7.0 versus 7.5), and okyra was dearer on the table task. The headline's 44% fewer turns came from tasks where one okyra plan covers the whole job; a wizard with checks between steps and a filter then read then page task did not batch that way for the agent. The headline must keep its "six tasks" qualifier, and no page may say the saving holds "on any task".

### Caveats for both V4 sections

- n=3 per cell. One odd run moves a median. Ranges are kept above.
- Cache neutral cost is a repricing of measured tokens, not a measured bill. It is the fairest comparison at n=3; raw numbers are shown next to it.
- One day, one machine under high load, the owner's prompt hook in every run (both tools alike). Model time is `duration_api_ms` and is not wall clock.
- T8 and T9 were written by the same agent that ran the benchmark, not by an outside author as V4 first asked. They were written before any run and checked by hand with agent-browser commands outside the agent loop, but they are not independent in the strict sense.
- agent-browser 0.39.0 was a fresh local install of the same version, not the earlier install.
- Transcripts are not kept by the harness, so why okyra needed more turns on Sonnet T5 and Opus T9 is not known yet. Worth a look before the next round.

## Build round after V4 (task B9, 2026-10-14)

V4 found no saving on the two untuned Opus tasks (T8 wizard 8 vs 9 turns, T9 table 6 vs 6 and 22% dearer) and okyra taking 7 turns to agent-browser's 5 on Sonnet T5. B9 read transcripts to find why, fixed the causes in okyra in a general way, and measured again, including three new held out tasks. The headline above is unchanged and was not rerun. Raw runs: `bench/results/2026-10-14-b9-*` (`diag`, `after`, `final`, `regression`, `heldout`), each with its full stream json transcript (`*.stream.jsonl`). Every number is [computed] from those files with the V4 cache neutral method (cost minus cache writes repriced at the cache read price).

### Why okyra spent turns (from transcripts)

Diagnostic runs, okyra only, transcripts on: Opus T8 x2 (8, 8 turns), Opus T9 x2 (6, 6), Sonnet T5 x2 (7, 8). Same results as V4.

| Cause | Where seen | Turns lost |
| --- | --- | --- |
| Actions returned before delayed updates. The wizard shows the next step 300 ms after Next, the table re renders 400 ms after Apply, both through `setTimeout`. okyra's settle (network idle plus 200 ms of DOM quiet) did not see a pending timer, so the plan's closing snapshot showed the old step or the old rows and the agent took a new snapshot or a wait | T8 both runs (twice each), T9 both runs | 1 to 2 per task |
| No way to read every page in one plan. The agent had to click Next and snapshot again, a turn per page | T9 | 1 |
| Tables were one snapshot line per cell (`text "SK-1000"`, `text "Mini PC"`, ...), about 1,500 characters for 10 rows | T9 | tokens, not turns |
| Custom checkboxes drawn over at opacity 0 (TodoMVC's toggles) were left out of snapshots as invisible, and an unlabelled one had no name, so the agent fell back to a full snapshot and a guessed CSS selector | Sonnet T5 both runs | 1 to 2 |
| Model error: a click with no target | Sonnet T5 run 2 | 1 |

Not causes: snapshot size, tool descriptions being unclear about plans (agents did batch steps), error recovery.

### What changed, and which cost each change cuts

| Change | Cost it cuts (CLAUDE.md order) | Tests |
| --- | --- | --- |
| Settle also waits for short timers (1 s or less) that a user action or the page load started, and the timers those start, three deep, capped at 3 s per wait. Timers from polling loops are not counted, so a page with a ticker does not stall actions | 1 model turns (no re snapshot or wait turn after delayed updates), 4 waiting | `settle.rs`: a click whose handler shows text after two 200 ms timers returns with the text there, in under 2 s, with a 100 ms polling loop running; checked to fail with the timer tracking off |
| `repeat` plan step: each run does its steps, then clicks `next`; stops when `next` is disabled or gone, when `until` holds, when a run leaves the page text unchanged, or after `max` runs. Named steps inside collect every run's results | 1 model turns (every page in one call) | `plan.rs`: 23 rows over 3 delayed pages read in one step; "Load more" until the button goes; stops on `until`, unchanged and `max`; failures name the run and step; repeat outside a plan errors |
| `extract` action (also `okyra extract` and the `okyra_extract` tool): every match as JSON, table rows as arrays of cells, list items as text | 2 tokens, 1 model turns with `repeat` | `snapshot.rs` (table and list, limit) and `plan.rs` |
| Targets written like a snapshot line: `button "Next"`, `textbox "Email"`, `text "Order number"`; also matches placeholder and title; inside an open modal dialog first. Works before any snapshot and waits for the element like other targets | 1 model turns (a plan can reach elements on the next wizard step without a snapshot in between) | `snapshot.rs`: click, type, text by role and name, placeholder, modal first, role fallback, not found |
| Snapshot: a table row is one line (`row "SK-1000 \| Mini PC \| ..."`, widgets inline); opacity 0 checkboxes are listed; an unlabelled checkbox is named by its row | 2 tokens, 1 model turns | `snapshot.rs` |
| MCP instructions and tool descriptions: say each call costs a turn, end a plan with the read, use role and name targets, do not add waits, use extract and repeat | 1 model turns | `mcp.rs` lists `okyra_extract` |
| Harness: `BENCH_TRANSCRIPT=1` in `bench/run.sh` keeps the stream json transcript; tasks T10 to T12 added to `run.sh` and `report.py` | none, measurement | |

No fixture name, URL or task specific rule is in the code. Role, name and visibility rules moved to one shared file (`crates/okyra-engine/src/elements.js`) so snapshots and targets agree. `cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` pass.

### Before and after, the V4 problem tasks

okyra after B9, 3 runs per task, against the V4 runs (V4 okyra "before", V4 agent-browser CLI as the baseline, not rerun). Opus 5.5 for T8 and T9, Sonnet 5.5 for T5.

| Task | okyra turns before / after | agent-browser turns | okyra cache neutral before / after | agent-browser cache neutral | Saving vs agent-browser, before / after | Model s, okyra after / ab |
| --- | --- | ---: | --- | ---: | --- | --- |
| T8 wizard (Opus) | 8 / **5** | 9 | 0.0876 / **0.0560** | 0.0979 | 10% / **43%** | 11.1 / 18.1 |
| T9 table (Opus) | 6 / **4** | 6 | 0.0678 / **0.0437** | 0.0554 | -22% / **21%** | 8.9 / 10.9 |
| T5 single page app (Sonnet) | 7 / **5** | 5 | 0.0331 / **0.0270** | 0.0247 | -34% / **-9%** | 7.8 / 11.2 |

All 9 after runs were correct. Turns per run after: T8 6, 5, 5; T9 4, 4, 4; T5 5, 4, 5. Raw medians after (cache writes at full price): T8 0.0657, T9 0.0576, T5 0.0312, against V4 agent-browser raw 0.367, 0.321, 0.034; the raw gap on T8 and T9 is mostly agent-browser's cold cache runs in V4, so the cache neutral column is the one to quote. Average of T8 and T9 on Opus: 4.5 vs 7.5 turns (40% fewer), $0.0499 vs $0.0767 cache neutral (35% saving), where V4 measured -1%.

Sonnet T5 now ties on turns (5 vs 5) but is still 9% dearer cache neutral: okyra's MCP tool schemas add input tokens each turn (214k vs 209k input tokens per task). T8 and T9 after were measured on the build before the placeholder matching change; T5 is on the final build (on the earlier build it was also 5 turns, 0.0284).

### Regression check, Opus T1 to T7, okyra only, 1 run each

| Task | T1 | T2 | T3 | T4 | T5 | T6 | T7 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Turns, after B9 | 3 | 3 | 3 | 3 | 3 | 3 | 3 |
| Turns, headline median (n=5) | not in headline | 4 | 4 | 3 | 3 | 3 | 3 |
| Cache neutral cost, after B9 | 0.0325 | 0.0342 | 0.0373 | 0.0309 | 0.0346 | 0.0321 | 0.0297 |

All 7 correct. No task got worse on turns; T2 and T3 took one fewer. Every one of these single runs wrote the prompt cache (raw cost $0.26 to $0.28 each), so only the cache neutral cost is comparable, and n=1 is a smoke test, not a new headline.

### Held out tasks (written before any code change)

Three new tasks on local fixtures in `bench/fixtures/`, written at 11:53 to 12:00 EEST on 2026-10-14, after reading the code and before reading any transcript or changing any code. Each fixture was checked by hand with agent-browser commands, not okyra. okyra's results on them were not looked at until every run was done, and nothing was changed after they ran.

- T10 search then detail (`directory.html`, `profile.html`, `staff.js`): search a staff directory for "Okafor" (7 results, the office is not shown in the list), open profiles to find the one in Lisbon, report the phone extension (5650).
- T11 modal settings (`settings.html`): a dialog that opens 250 ms after the click with a checkbox, a dropdown enabled by it, a checkbox to clear and a time input, then a second confirm dialog; the confirmation code is hashed from every setting (NS-N0LOFU).
- T12 infinite scroll (`jobs.html`): 54 roles loading 9 at a time 700 ms after the list end scrolls into view; count Remote roles in the Data team and name the best paid one, which is in the third batch (5, Junior Data Scientist).

Opus 5.5, 3 runs per tool, agent-browser 0.39.0 CLI arm, same harness:

| Task | Correct okyra / ab | Turns okyra / ab | Cost raw okyra / ab | Cost cache neutral okyra / ab | Saving, cache neutral | Input tokens okyra / ab | Model s okyra / ab |
| --- | --- | --- | --- | --- | ---: | --- | --- |
| T10 search then detail | 3/3 / 3/3 | 6 / 6 | 0.110 / 0.085 | 0.0720 / 0.0643 | **-12%** | 259,082 / 253,223 | 13.5 / 14.0 |
| T11 modal settings | 3/3 / 3/3 | 6 / 10 | 0.092 / 0.175 | 0.0642 / 0.1189 | **46%** | 256,211 / 456,048 | 17.8 / 38.4 |
| T12 infinite scroll | 3/3 / 3/3 | 5 / 6 | 0.087 / 0.094 | 0.0642 / 0.0779 | **18%** | 214,892 / 271,258 | 15.1 / 20.9 |
| Average | 9/9 / 9/9 | 5.7 / 7.3 | 0.096 / 0.118 | 0.0668 / 0.0870 | **23%** | | 15.5 / 24.4 |

Cost per run, in order, raw: T10 okyra 0.320, 0.096, 0.110; ab 0.320, 0.085, 0.085. T11 okyra 0.308, 0.082, 0.091; ab 0.475, 0.175, 0.106. T12 okyra 0.317, 0.087, 0.074; ab 0.381, 0.094, 0.092. Turns per run: T10 okyra 6, 6, 7, ab 7, 6, 6; T11 okyra 6, 6, 7, ab 15, 10, 8; T12 okyra 5, 5, 4, ab 7, 6, 6.

What the transcripts show:

- T11: both tools hit the dialog's delay; okyra's settle now absorbs it, agent-browser's agent added a wait turn. In its 15 turn run, agent-browser's agent also spent about 6 turns on the time input, which ignores typed keys; the other two runs set it with evaluate. okyra's `type` sets date and time inputs directly since before B9 (tuned on T3 in V2), so part of T11's gap is older okyra work, not B9.
- T12: okyra scrolled the whole feed in one `repeat` step; the agent then used evaluate to count.
- T10: no saving, okyra 12% dearer. agent-browser's agent visited all 7 profiles in one Bash `for` loop. okyra plans have no "for each link" step, so okyra's agent first guessed a table pager that was not there (an over reach of the new instructions, one wasted turn) and then read the page's data through evaluate. Next fix candidate: a plan step that runs steps for each element a target matches (open each result, read a field), and instructions that say repeat is for pagers only.

### What this means

- The V4 gap on T8 and T9 was mostly okyra returning before delayed updates landed, plus no way to page in one call. With both fixed, okyra saves 35% (cache neutral) on those two tasks, which V4 measured at -1%. These two tasks were used to find the causes, so they are now tuned tasks.
- On the held out set okyra saved 23% cache neutral with 23% fewer turns (5.7 vs 7.3), 9 of 9 correct, but one of three tasks (T10) was a loss. This is the honest number for tasks okyra was not shaped on, and it is lower than the 48% headline.
- Sonnet T5 is no longer a turn loss, but okyra is still 9% dearer there. The Sonnet summary above was not rerun; swapping in the new T5 alone would move the Sonnet average to about 22% cache neutral, but that mixes builds and is not a measured claim. The rule in By model stands: no Sonnet cost saving claim until all six tasks are rerun on this build.
- Marketing: nothing in Headline, Calculator or Claims changes. If the owner wants an untuned number on the page, it is "23% lower model cost on three held out tasks, Opus 5.5, n=3", with "one of three tasks showed no saving" next to it.

### Caveats

- n=3 per cell (n=1 for the regression check). One day, one machine, the owner's prompt hook in every run, both tools alike.
- The held out tasks were written by the same agent that changed okyra, after reading okyra's code and the candidate fixes in the brief, though before any transcript or code change. They are not independent in the strict sense.
- The agent-browser baseline for T8, T9 and Sonnet T5 is reused from V4, not rerun.
- Spend for all B9 runs: $7.52 (raw `total_cost_usd`).

## Build round B10 (2026-10-14)

B9 left three open points: held out T10 (search, then open each result and read a field) was 12% dearer than agent-browser because okyra plans had no "for each" step, while agent-browser's agent used a Bash `for` loop; the agent misused `repeat` on a page with no pager; and Sonnet T5 was still 9% dearer. B10 added a general `each` plan step, measured on the final build, and wrote three new held out tasks first. Raw runs: `bench/results/2026-10-14-b10-*` (`t10`, `heldout`, `sonnet`, `regression`, and `prefinal` for runs on the build before the last fix), each with its stream json transcript. Every number is [computed] with the V4 cache neutral method.

### Held out tasks, written first

Written 12:34 to 12:37 EEST on 2026-10-14, before any B10 code change, in styles no earlier task covers. Each fixture was checked by hand with agent-browser 0.39.0 commands, not okyra. okyra's results on them were not read until every code change was done and every run had finished. One okyra T13 run on the build before the last fix was set aside unread (`prefinal`) and rerun on the final build.

- T13 multi tab compare (`laptops.html`, `laptop.html`): a catalogue of 7 laptops whose Details links open in a new tab; weight and battery life are only on each product page's Specifications tab, which renders 350 ms after the click. Task: of the laptops under 1.3 kg, which has the longest battery life, with its price (Delta Slim 13, €2,399; the longest battery overall is a heavy one).
- T14 form with validation errors (`support.html`): a support ticket where three of the given values (order number, purchase date, phone) are in a format the form rejects only after Submit, 600 ms later, with a message per field saying the format. The reference is hashed from the corrected values (SR-1X9WTIB).
- T15 dashboard (`dashboard.html`): region tabs over an SVG bar chart with no numbers on it; a bar's value is in a hover tooltip, and clicking a bar loads that month's top customers into a side panel. Task: the best EMEA month and its top customer (September, Castell Media; May is 2% behind).

### What changed, and which cost each change cuts

| Change | Cost it cuts (CLAUDE.md order) | Tests |
| --- | --- | --- |
| `each` plan step: `{target, steps, open, back, until, max}`. A target that is one list or table visits the links in it, one per row; otherwise every match (CSS, `link "Details"`, a ref) is an item. Links are followed in a page of their own that is closed after, so the list keeps its state (search results survive); `open: "same"` follows them in the list's page, `open: "click"` clicks items in place, with `back` (such as `button "Close"`) or the browser's Back after each. Named steps give one record per item: `item`, `url`, and each named result. Stops at `max` (default 20, at most 100) with a "N more items" note, or when `until` holds | 1 model turns (visiting N items is one call, not one per item or a guessed pager), 2 tokens (only the named fields per item come back, no snapshot per item) | `plan.rs`: links in a script rendered list read after delayed renders with the list kept and the worker page closed; `max` and `until`; buttons that open a panel with `back`; links clicked in place with Back |
| Clear `each` errors: the item number and text and what failed (`each item 1 ("Ana Silva"), step 2: no element matches ...`), earlier items kept in the results, the snapshot taken on the page where it failed; no steps; `open: "page"` on items that are not links; a list that changed after Back says to use `open: "page"` or `back`; `each` outside a plan | 1 model turns (a wrong guess is fixed in one more call) | `plan.rs` |
| A bare role as an `each` target (`link`) means every element with that role when no visible tag matches; every role and name match, not only the first | 1 model turns (seen in a T10 run on the earlier build: `target: "link"` failed and cost a call) | `plan.rs` |
| A plan's `last` is left out when the last step is named, since the same value is already in `results` | 2 tokens (a plan ending in a named extract or each sent its biggest value twice) | `plan.rs` |
| MCP instructions and the plan step schema: use `each` to open results, products or rows; put it in the same plan as the search with no snapshot first; `repeat` is for a pager or Load more only, never to visit items, and do not guess a pager the page does not show | 1 model turns | `mcp.rs` checks both texts |

No fixture name, URL or task rule is in the code. `cargo test` (42 tests), `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` pass. No dependency changed, so THIRD-PARTY-NOTICES is unchanged and the landing copy already matches.

### T10 after the change (Opus 5.5, n=3, agent-browser baseline from B9 not rerun)

| Build | okyra turns | okyra cache neutral | agent-browser turns / cache neutral | Saving, cache neutral | okyra input tokens / ab | Model s okyra / ab |
| --- | ---: | ---: | --- | ---: | --- | --- |
| B9 | 6 | 0.0720 | 6 / 0.0643 | -12% | 259,082 / 253,223 | 13.5 / 14.0 |
| B10 before the last fix (`prefinal`) | 6 | 0.0599 | 6 / 0.0643 | 7% | 241,951 / 253,223 | 13.2 / 14.0 |
| **B10 final** | **5** | **0.0502** | 6 / 0.0643 | **22%** | 201,407 / 253,223 | 10.7 / 14.0 |

All correct. Turns per run, final: 5, 5, 5. The agent searched, then visited all 7 profiles with one `each` and answered. On the earlier build it used `each` too, but spent a call on a snapshot to see the links first and, once, on `target: "link"`; the bare role fix and the instruction line removed those.

### Held out results (Opus 5.5, n=3 per tool, final build)

| Task | Correct okyra / ab | Turns okyra / ab | Cost raw okyra / ab | Cost cache neutral okyra / ab | Saving, cache neutral | Input tokens okyra / ab | Model s okyra / ab |
| --- | --- | --- | --- | --- | ---: | --- | --- |
| T13 multi tab compare | 3/3 / 3/3 | 5 / 7 | 0.072 / 0.131 | 0.0520 / 0.0810 | **36%** | 203,099 / 291,791 | 10.7 / 16.5 |
| T14 form with errors | 3/3 / 3/3 | 5 / 9 | 0.072 / 0.152 | 0.0569 / 0.1021 | **44%** | 202,867 / 382,218 | 13.1 / 23.6 |
| T15 dashboard chart | 3/3 / 3/3 | 7 / 8 | 0.118 / 0.315 | 0.0833 / 0.0862 | **3%** | 289,166 / 325,010 | 19.2 / 18.7 |
| Average | 9/9 / 9/9 | 5.7 / 8.0 | 0.087 / 0.199 | 0.0641 / 0.0898 | **29%** | | 14.3 / 19.6 |

Turns per run: T13 okyra 5, 5, 5, ab 7, 7, 7; T14 okyra 5, 5, 5, ab 11, 9, 8; T15 okyra 7, 5, 7, ab 7, 8, 11. Raw cost per run: T13 okyra 0.273, 0.072, 0.071, ab 0.316, 0.131, 0.115; T14 okyra 0.283, 0.072, 0.067, ab 0.387, 0.152, 0.135; T15 okyra 0.341, 0.091, 0.117, ab 0.315, 0.117, 0.419.

What the transcripts show:

- T13: okyra's agent used `each` with `link "Details"` on a task it was never shaped on; the new tab links did not matter because `each` follows the link. One call was lost: the first `each` read the Overview tab, so the agent ran it again with a click on Specifications.
- T14: okyra filled the form in one plan, read the three errors from the same call's result, and fixed them in one more. agent-browser's agent used 8 to 11 turns for the same.
- T15: no real saving. okyra has no hover action, so its agent dispatched mouse events through evaluate and in one run read the page's scripts, 7 turns in two of three runs. Next fix candidate: a `hover` action that returns what appears (a tooltip), usable inside `each`.

### Sonnet 5.5, all six tasks, okyra on the final build (n=3, agent-browser baseline from V4 not rerun)

| Task | Turns okyra / ab | Cost raw okyra / ab | Cost cache neutral okyra / ab | Saving, cache neutral | Model s okyra / ab |
| --- | --- | --- | --- | ---: | --- |
| T2 search | 4 / 6 | 0.126 / 0.153 | 0.0199 / 0.0294 | 32% | 5.7 / 8.5 |
| T3 form | 4 / 6 | 0.129 / 0.045 | 0.0223 / 0.0328 | 32% | 8.7 / 11.4 |
| T4 login | 3 / 5 | 0.116 / 0.031 | 0.0152 / 0.0243 | 38% | 4.1 / 7.4 |
| T5 single page app | 4 / 5 | 0.125 / 0.034 | 0.0211 / 0.0247 | 15% | 6.1 / 11.2 |
| T6 pagination | 3 / 5 | 0.028 / 0.136 | 0.0152 / 0.0238 | 36% | 6.8 / 6.9 |
| T7 late content | 3 / 4 | 0.022 / 0.024 | 0.0147 / 0.0188 | 22% | 4.5 / 5.5 |
| Average | 3.5 / 5.2, 32% fewer | 0.091 / 0.070 | 0.0181 / 0.0257 | **30%**, $0.0076 per task | 6.0 / 8.5 |

18/18 vs 18/18 correct. Input tokens 34% fewer (141,865 vs 215,175). Every task now saves, 15% to 38%; V4 on the pre B9 build was 18% with a range of -34% to 33%. T5 went from 7 turns (V4) and 5 (B9) to 4. Mean of all runs, cache neutral: $0.0203 vs $0.0260 (22%).

Raw medians say the opposite (okyra 29% dearer): in T2 to T5, two of okyra's three runs wrote the prompt cache (about $0.10 each), against one of agent-browser's. Mean of all runs raw: $0.0823 vs $0.0821, even. Cache neutral is the method this file quotes, but no claim about the actual bill on Sonnet is supported.

### Regression check, Opus T1 to T7, okyra only, 1 run each, final build

| Task | T1 | T2 | T3 | T4 | T5 | T6 | T7 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Turns, B10 | 3 | 4 | 3 | 3 | 3 | 3 | 3 |
| Turns, B9 | 3 | 3 | 3 | 3 | 3 | 3 | 3 |
| Turns, headline median (n=5) | not in headline | 4 | 4 | 3 | 3 | 3 | 3 |
| Cache neutral cost, B10 | 0.0313 | 0.0439 | 0.0363 | 0.0295 | 0.0336 | 0.0297 | 0.0291 |

All 7 correct. T2 took 4 turns as in the headline median (B9's single run took 3); n=1, so this is a smoke test, not a regression finding.

### What this means

- The for each gap is closed: T10 went from 12% dearer to 22% cheaper, and `each` also carried a held out task it was not built for (T13, 36%).
- The new held out set saved 29% cache neutral with 29% fewer turns (5.7 vs 8.0), 9/9 correct, but one of three tasks (T15, chart tooltips) saved only 3%. Across the two held out rounds: B9 23% (one task a loss), B10 29% (one task about even).
- Sonnet 5.5 now saves 30% cache neutral on all six tasks, every task positive, above the 20% line V4 set. It may be claimed with its method label; see Current claims.
- The Opus headline was not rerun and does not change.

### Caveats

- n=3 per cell (n=1 for the regression check). One day, one machine, the owner's prompt hook in every run, both tools alike.
- The agent-browser baselines for T10 (B9) and Sonnet (V4) were reused, not rerun next to the new okyra runs. Same agent-browser version, same day, same harness.
- The held out tasks were written by the agent that built `each`, after reading okyra's code and the brief, though before any B10 code change. Not independent in the strict sense. T15 shows a gap the build does not cover yet.
- The instruction line added after the first T10 runs was shaped by T10 transcripts, so T10 is now a tuned task.
- Spend for all B10 runs: $7.87 (raw `total_cost_usd`, 50 runs including the 4 set aside).

## Build round B11 (2026-10-14)

B10 left one held out task about even: on T15 (dashboard chart, values only in hover tooltips) okyra saved 3% because it had no hover action, so its agent dispatched mouse events through evaluate. B11 added a general `hover` action and reran T15. Raw runs: `bench/results/2026-10-14-b11-t15` and `bench/results/2026-10-14-b11-regression`, each with its stream json transcript. Every number is [computed] with the V4 cache neutral method (Opus 5.5 prices solved from the runs: 4 / 20 / 0.20 / 8 USD per million for input / output / cache read / cache write).

**T15 is now a tuned task.** The action was built because of T15 and checked on its fixture once before the runs, so T15 no longer counts as held out.

### What changed, and which cost each change cuts

| Change | Cost it cuts (CLAUDE.md order) | Tests |
| --- | --- | --- |
| `hover {target}` action (CLI `okyra hover`, plan step, MCP tool `okyra_hover`): moves the real mouse over the target with `Input.dispatchMouseEvent`, waits for the page to settle, and returns only the text that appeared or changed (outermost new or changed elements, then the target's aria-describedby text, SVG title or title attribute), joined by " \| ", or null. A mouse already resting on the target leaves first, so it works right after a click | 1 model turns (a tooltip value is one step, no mouse event script and no snapshot to find the tooltip), 2 tokens (the tooltip text only, not a page dump) | `hover.rs`: a script tooltip shown 300 ms after the mouse enters, a CSS only tooltip, aria-describedby, a title attribute, null when nothing appears, a missing target |
| `@item` target: inside an `each` that clicks its items, the current item. So `each` over chart bars with a named `hover {target: "@item"}` and a named text of the panel the click opened reads every bar in one call | 1 model turns | `hover.rs`: each clicks and hovers every point; repeat hovers on every page of a pager |
| Settle counts a short timer started after `pointerover` as caused by the user, so a tooltip drawn after a delay is on the page when hover returns | 4 waiting (no sleep or second call for a delayed tooltip) | `hover.rs` fails without it |
| `each` records leave out an empty `item` field (chart bars have no text) | 2 tokens | `hover.rs` |
| MCP instructions and plan step schema: use hover for values shown only on hover, never mouse events in evaluate; each with open "click" and `hover @item` to read every bar | 1 model turns | `mcp.rs` |

No fixture name, URL or task rule is in the code; the tests use a new fixture (`crates/okyra-engine/tests/fixtures/hover.html`, a weather plot), not the bench one. `cargo test` (45 tests), `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` pass. No dependency changed.

### T15 after the change (Opus 5.5, n=3, agent-browser baseline from B10 not rerun)

| Build | Correct | okyra turns | okyra cache neutral | agent-browser turns / cache neutral | Saving, cache neutral | Input tokens okyra / ab | Model s okyra / ab |
| --- | --- | ---: | ---: | --- | ---: | --- | --- |
| B10 | 3/3 | 7 | 0.0833 | 8 / 0.0862 | 3% | 289,166 / 325,010 | 19.2 / 18.7 |
| **B11** | 3/3 | **5** | **0.0582** | 8 / 0.0862 | **32%** | 219,836 / 325,010 | 11.5 / 18.7 |

Turns per run: 5, 5, 5. Raw cost per run: 0.328 (cold cache), 0.093, 0.090. In every run the agent read the page, clicked EMEA, then read all 12 months with one `each` over `rect.bar` holding `hover @item` and a text of the details panel. One call per run was still spent on an evaluate to see the chart markup, because SVG bars with no text do not show in a snapshot; that is the next gap on this page, not fixed here.

### Regression check, Opus T1 to T7, okyra only, 1 run each

| Task | T1 | T2 | T3 | T4 | T5 | T6 | T7 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Turns, B11 | 4 | 6 | 3 | 3 | 4 | 3 | 3 |
| Turns, B10 | 3 | 4 | 3 | 3 | 3 | 3 | 3 |
| Cache neutral cost, B11 | 0.0457 | 0.0726 | 0.0365 | 0.0332 | 0.0491 | 0.0314 | 0.0301 |

All 7 correct. None of the extra turns touched hover. T2: the agent clicked a guessed search result that was a category page and needed two more calls. T5: the agent typed into the bare target `textbox`, which works as an `each` target but not as a `type` target, and fixed it in one more call (a candidate fix). n=1, so this is a smoke test, not a regression finding.

### Caveats

- n=3 for T15, n=1 for the regression. The agent-browser baseline is B10's, same version and harness, not rerun.
- T15 is tuned now, so the B10 held out average (29%) stays the held out number; T15's 32% may not be quoted as held out.
- Spend for all B11 runs: $2.53 (raw `total_cost_usd`, 10 runs; every regression run wrote the prompt cache, about $0.24 each).

## Limits

- **Small sample.** n=5 per tool per task, six tasks, one day. The spread between runs is wide (see Ranges).
- **One harness; the headline is one model.** The headline is Opus 5.5 in Claude Code. Sonnet 5.5 and Haiku 5.5 were measured later at n=3, see By model: Sonnet fell under 20% on that build and measured 30% cache neutral on the B10 build (Build round B10). Not measured on GPT or Gemini models, nor in custom agent loops, LangChain, the Agent SDK or browser-use.
- **Versions and dates.** agent-browser 0.39.0, okyra as built on 2026-10-13. A later agent-browser release can change the result. agent-browser already has a batch command, so its gap depends on how agents use it.
- **Tuning.** okyra was tuned after seeing T2 and T3. T4 to T7 were untuned for both tools and still show 25% to 57% savings. Two later untuned tasks in a different style (T8, T9) showed no saving, see Untuned tasks.
- **The okyra miss.** One T4 run failed because Heroku served "Application Error"; okyra returned the error page and the agent reported the outage. It is counted as incorrect above.
- **Cold cache.** First runs carry a prompt cache write that costs the same for both tools. See Ranges.
- **Wall clock time is not claimed.** Median end to end time was 19 s for okyra and 68 s for agent-browser, but that includes harness start and Bash tool overhead that was not isolated. Do not put it on the page until it is measured on its own.
- **Owner prompt hook.** The owner's Claude Code prompt hook ran inside every run of both tools. It affects both equally.
- **Not compared.** Playwright MCP, Chrome DevTools MCP, browser-use and Stagehand were not benchmarked. No saving against them may be claimed.
- **Reproducible.** `bench/run.sh <arm> <task> <n>` then `bench/report.py bench/out`. A buyer can rerun it.

## Claims we may make

Exact wording, each backed by the tables above. Every claim on the page links to a methods note that carries the Method and Limits sections.

1. "In our benchmark, okyra finished the same browser tasks in about half the model turns of Vercel agent-browser: 3.3 versus 6.0 on average across six tasks."
2. "On average 48% lower model cost per task than agent-browser in our tests (26% to 58% depending on the task), measured with Claude Opus 5.5 in Claude Code, 5 runs per task, agent-browser 0.39.0, October 2026."
3. "About $0.05 saved per task in our tests. At 10,000 tasks a month that is about $545 a month."
4. "Model time per task cut from 18.1 s to 9.3 s on average in our tests."
5. "Same success rate: both tools answered every task correctly when the test site was up."
6. "Benchmark scripts and raw results are published so you can rerun them." (Only once `bench/` and the results are public.)
7. Calculator output, with the label "estimate based on our benchmark; your saving depends on your tasks, model and harness".

## Claims we must not make

1. Any saving versus Playwright MCP, Chrome DevTools MCP, browser-use or Stagehand. Not measured.
2. "Up to 58% cheaper" as a headline without the average next to it. It is the best task, not the typical one.
3. "2x faster" or any wall clock speed claim. Wall time was not isolated (see Limits).
4. "Saves you $X" without "in our benchmark" or "estimate". The saving depends on the buyer's model, harness and tasks.
5. "Works with any model at the same savings." Not true: the saving differs by model (Opus 48% on the headline build, Sonnet 30% cache neutral on the B10 build, Haiku 44% of a tiny dollar amount), and no bill level saving is shown for Sonnet. See By model, Build round B10 and Current claims.
6. "agent-browser is slow", "inefficient", "bloated" or anything that disparages the product or Vercel. Compare numbers only.
7. "More reliable than agent-browser." agent-browser was 30 of 30 correct.
8. (Retired 2026-12-13: okyra is now open source under Apache 2.0.)
9. Vercel's logo or trade dress. The product name "agent-browser" and "Vercel" as text in a factual comparison only.
10. "Saves on any task" or similar. Two untuned tasks showed no saving. See Untuned tasks.

## Comparative advertising: flag for the legal-reviewer (W4)

Naming Vercel agent-browser on the page is comparative advertising. In the EU it is permitted only under the conditions of Article 4 of Directive 2006/114/EC, among them that it is not misleading, compares products that meet the same need, objectively compares material, relevant, verifiable and representative features (which may include price), and does not discredit the competitor's marks or trade names. Source: https://eur-lex.europa.eu/legal-content/EN/TXT/?uri=CELEX:32006L0114 and the consolidated copy at https://www.legislation.gov.uk/eudr/2006/114/data.html (read 2026-10-13; the EUR-Lex page did not render for me, so the conditions were read from the copy and a search summary, and the legal-reviewer must read the official text).

What this file does to help meet it: the method, versions, dates and raw data are stated; the comparison uses agent-browser's strongest arm; conservative numbers sit next to averages; the claims list avoids disparagement. Open questions for the legal-reviewer in W4: whether "representative" is met by six tasks; whether the calculator needs a visible "estimate" label at each output; whether US claims (FTC substantiation) need anything extra; and whether the comparison must be refreshed when agent-browser ships a new version. This file is not legal advice.

## Current claims (after B10, 2026-10-14)

Note after B11: unchanged. T15 is now a tuned task (it measured 32% cache neutral on the B11 build, see Build round B11), so it may not be quoted as held out; the held out row below stays as measured on B10.

The short list marketing may use today. Each claim needs the qualifiers shown next to it and a link to the methods note (Method, Limits and the section named). Anything not listed here may not be claimed.

| Model and scope | May claim | Must say with it | May not claim |
| --- | --- | --- | --- |
| Opus 5.5, six benchmark tasks (Headline, n=5) | Claims 1 to 7 under Claims we may make: 3.3 vs 6.0 turns, 48% lower model cost (26% to 58%), about $0.05 a task, model time 18.1 s to 9.3 s, same success rate, calculator as an estimate | "in our benchmark", Opus 5.5 in Claude Code, agent-browser 0.39.0, October 2026, n=5; the build is the 2026-10-13 one, not rerun since | that it holds on any task |
| Opus 5.5, held out tasks (Build round B10) | "29% lower model cost and 29% fewer model turns (5.7 vs 8.0) on three held out tasks written before the change" | n=3, cache neutral cost, "one of the three tasks saved about 3%"; the earlier held out round (B9) saved 23% with one task a loss | a saving on every task, or the 48% headline for untuned work |
| Sonnet 5.5, six benchmark tasks (Build round B10) | "3.5 vs 5.2 model turns (32% fewer) and about 30% lower model cost on Sonnet 5.5 in our tests" | n=3, "token cost at warm prompt cache prices (cache neutral)", agent-browser runs from the same day reused; every task saved 15% to 38% | a dollar saving on the actual bill (raw medians were okyra 29% dearer from cold cache runs, raw means even), or the calculator's Opus dollars |
| Haiku 5.5, six tasks (By model, V4, pre B9 build) | "fewer turns (6.0 vs 8.8) and about 44% lower model cost on Haiku 5.5 in our tests" | n=3, cache neutral, measured on the build before B9 | any dollar figure except at Haiku prices (about $0.0024 a task) |
| Any other model, harness or tool | nothing | | GPT, Gemini, custom agent loops, Playwright MCP, Chrome DevTools MCP, browser-use, Stagehand: not measured |

Wall clock speed, "more reliable" and "open source" stay out for every model, as in Claims we must not make.

## Upload to drop zones, paste and URLs (2026-11-06)

### What changed, and which cost each change cuts

- `upload` on a target with no file input drops the files on it. Cuts model turns: a drop zone was a script the agent had to write, or a dead end.
- `upload --paste` (plan: `via: "paste"`) pastes files into chat boxes and editors. Cuts turns the same way.
- A file may be an http(s) URL, downloaded first. Cuts a download step and its turn.
- New task t16: an expense claim whose receipt goes on a drop zone with no file input.

### Results (Opus 5.5, `skill` arm, raw runs in `bench/results/2026-11-06-upload-drop/`)

| Task | Correct | Turns | Input tokens | Cost USD | Model s |
| --- | ---: | ---: | ---: | ---: | ---: |
| t16 (n=3) | 3/3 | 7 | 170,405 | 0.142 | 12.1 |
| t1 to t9 regression (n=1 each) | 9/9 | 5 to 10 | 100,263 to 243,525 | 0.115 to 0.181 | 8.4 to 29.5 |

### Caveats

- No agent-browser baseline for t16: it was not installed on this Mac. Its upload takes file inputs only, so it is expected to fail t16; that is not measured.
- One run per regression task. The only earlier `skill` arm number is t2 (8 turns, 2026-10-16); it took 6 here.

## Download (task F1, 2026-11-06)

### What changed, and which cost it cuts

- `download {target, to}` clicks the target, waits for the file and returns its path, name, size and URL. Cuts model turns and the manual click to save a file.
- In okyra's own browser the file goes to a private folder, then to `to` (default `~/Downloads`) under the site's name, never over an existing file.
- In the user's Brave, extension 0.5.0 forwards `chrome.downloads` as CDP download events. Their download settings stay as they are.
- New task t17: download one invoice from a billing page whose file name exists only once the download starts.

### Results (Opus 5.5, `skill` arm, raw runs in `bench/results/2026-11-06-download/`)

| Task | Correct | Turns | Input tokens | Cost USD | Model s |
| --- | ---: | ---: | ---: | ---: | ---: |
| t17 (n=3) | 3/3 | 6 | 169,728 | 0.127 | 12.0 |
| t1 to t9 regression (n=1 each) | 9/9 | 5 to 10 | 100,332 to 210,335 | 0.115 to 0.179 | 7.1 to 31.9 |

### Caveats

- The first t17 round scored 1/3: runs 2 and 3 saved "INV-2026-10-1S9L (2).pdf" because run 1's file was still in the folder. okyra did right; the harness now empties the folder before each t17 run, and the rerun of runs 2 and 3 scored 2/2.
- t2 and t5 took 8 turns here against 6 and 5 on the upload round. One run each, so this is run to run spread, not a measured change; no code on their path changed.
- The Brave path is covered by unit tests of the relay only. It was not run against a live Brave in this round.

## Hand off to the person (task F12, 2026-11-06)

### What changed, and which cost it cuts

- `handoff "<message>" [--until-url P] [--until T] [--timeout-ms N]` shows the person the message in the tab with a Done button and waits until they click it, the address matches `P` (a part, or a pattern with `*`), or the target `T` is on the page. It returns `by` (`person`, `url`, `selector`), `url` and `waited_ms`, and fails after 5 minutes by default. Also a plan step and the MCP tool `okyra_handoff`.
- It cuts model turns and stuck runs: one step waits for a sign in, 2FA or CAPTCHA, where an agent would poll with a snapshot per turn or try the check. The skill now tells agents to hand off and never solve those.
- In the user's Brave, extension 0.5.1 adds the Done button to the status overlay and a Done badge on its toolbar button; `Okyra.handoffDone` reads the click. In okyra's own browser the page gets an overlay of its own, under `<html>` in a closed shadow root, so snapshots, text reads and extracts never see it.
- New task t23: a sign in behind a human check that no agent can pass. A fixture script plays the person: it signs in a few seconds after okyra's handoff message appears.

### Results (Opus 5.5, `skill` arm, raw runs in `bench/results/2026-11-06-handoff/`)

| Task | Correct | Turns | Input tokens | Cost USD | Model s |
| --- | ---: | ---: | ---: | ---: | ---: |
| t23 (n=3) | 3/3 | 5 | 137,002 | 0.130 | 13.5 |
| t1 to t9 regression (n=1 each) | 9/9 | 4 to 10 | 101,165 to 247,457 | 0.116 to 0.208 | 8.3 to 24.5 |

Every t23 run used exactly one `handoff` step (transcripts kept as `*.stream.jsonl`): runs 1 and 2 put goto, handoff and the read in one plan; run 3 used single commands with `--until-url '*account*'`.

### Caveats

- A first round, discarded, had the skill tell agents the daemon needs `OKYRA_HEADFUL=1` to show the window. One run then spent four turns stopping and restarting the daemon (9 turns). The skill now says never to restart the daemon for a handoff; the three runs above are with that wording.
- The fix that fails a handoff at once on a bad `--until` target (script error) landed after these runs; it does not touch the t23 path.
- The Done click in a live Brave was not tried. The relay and overlay are covered by node tests and a fake extension test; okyra's own overlay by a real Chromium click test.

## Viewport and captures (task F16, 2026-11-06)

### What changed, and which cost it cuts

- `viewport <w>x<h> [--mobile] [--dark]` (plan: `viewport {width, height, mobile, dark}`, MCP `okyra_viewport`) emulates a screen size, a phone (touch, Android user agent, phone layout; 390x844 when no size) and `prefers-color-scheme: dark`. It stays on the page across navigations until `viewport reset`. Cuts model turns: checking a page as a phone visitor sees it was a set of `evaluate` calls to CDP the agent could not make, or a dead end.
- `screenshot --full` captures the whole page and `screenshot <target>` one element, clipped to its box. Image pixels stay CSS pixels; the result's `origin` is the viewport point of the image's top left, so origin plus an image point is a click target while the page does not scroll. Cuts the scroll and shoot loop of reading a long page as several viewport shots.
- In the user's Brave, extension 0.5.2 tracks the tabs that got emulation and sends the resets before it lets go of them (`okyra stop`, another okyra connecting), so the phone or dark mode never outlives okyra's run on a real tab.
- New task t27: a page whose offer code depends on width, dark mode and touch; only the phone in dark mode code counts.

### Results (Opus 5.5, `skill` arm, raw runs in `bench/results/2026-11-06-viewport/`)

| Task | Correct | Turns | Input tokens | Cost USD | Model s |
| --- | ---: | ---: | ---: | ---: | ---: |
| t27 (n=3, medians) | 3/3 | 5 (5 to 8) | 137,890 | 0.130 | 18.9 |
| t1 to t9 regression (n=1 each) | 9/9 | 5 to 10 | 103,576 to 249,819 | 0.129 to 0.191 | 12.9 to 36.0 |

### Caveats

- No baseline for t27 without `viewport`: an agent without it would have to reimplement the page's check or guess, so the turn cut is not measured, only that the task is now done in 5 turns.
- A capture beyond the viewport makes Chromium drop the page's scrollbars afterwards. okyra puts them back by emulating the size one pixel taller and clearing it, a short resize the page can see.
- The Brave path is covered by unit tests of the relay only. It was not run against a live Brave in this round.

## Richer input: drag, double and right click, rich paste (task F15, 2026-11-06)

### What changed, and which cost it cuts

- `drag {from, to}` drops one element on another. A source marked `draggable` gets the HTML5 events with one shared DataTransfer; anything else gets a real mouse press, moves and release, for sortable lists and pointer driven boards. Cuts the `evaluate` an agent writes to fake drag events, and the turns spent when that script misses the events the page listens for.
- `click {double, right}` sends a double click or a right click. Cuts the same kind of script.
- `paste {target, html, text}` fires a paste with text/html and text/plain, reusing the drop and paste builder of `upload --paste`. A rich editor builds the table from it; with no paste handler the html goes in as the editor's own insert, or the text is typed. Cuts the script that builds a table node by hand.
- `heading "Done"` now works as a target, as snapshots print it. In the first round all 3 runs dropped the card on it, failed, and spent an `eval` and a plan rewrite to find a selector.
- New task t26: move a card on a pointer driven board into Done, then paste a formatted schedule table into a rich editor and publish.

### Results (Opus 5.5, `skill` arm, raw runs in `bench/results/2026-11-06-input/`)

| Task | Correct | Turns | Input tokens | Cost USD | Model s |
| --- | ---: | ---: | ---: | ---: | ---: |
| t26 first round, no heading targets (n=3, `first-round/`) | 3/3 | 11 | n/a | 0.205 | n/a |
| t26 final build (n=3) | 3/3 | 6 | 137,513 | 0.140 | 18.8 |
| t1 to t9 regression (n=1 each) | 9/9 | 5 to 10 | 101,204 to 246,070 | 0.123 to 0.185 | 11.1 to 24.6 |

The heading target cut t26 from 11 turns to 6 and from 0.205 to 0.140 USD per run.

### Caveats

- No run used `eval` to do the drag or the paste. Run 3 of the final build used one read only `eval` to look at the editor html before it clicked Publish; runs 1 and 2 used none. A middle round (`second-round/`, before the skill said a paste result needs no read back) had the same pattern: 3/3 correct, 7 turns median, one read only `eval` in run 1.
- The t1 to t9 regression ran on the build before the last review fixes (drag counts an allowed dragover, heading targets fall back to controls) and the skill note. Neither touches their path.
- No agent-browser baseline: it is not installed on this Mac.
- Relay mode in the user's Brave was not run. Drag and paste use `Input.dispatchMouseEvent` and `Runtime.evaluate`, which the relay already carries for click and upload.

## JavaScript dialogs (task F11, 2026-11-06)

### What changed, and which cost it cuts

- An action that opens an `alert`, `confirm`, `prompt` or `beforeunload` dialog stops there and returns it as `dialog {type, message}` (and `default` for a prompt). Before, the click waited forever behind the dialog. Cuts hangs and the turns spent getting round them.
- `dialog accept|dismiss [--text T]` answers it and returns the next dialog if the answer opened one. Also a plan step and the MCP tool `okyra_dialog`. Other actions fail at once while a dialog waits, naming it.
- Given before the click, the answers wait for the dialogs the next page action opens and answer each the moment it opens; the click's result lists them under `answered`. Answers that action did not use are dropped, so a stale one never answers a later dialog.
- The extension relay already passes `Page.javascriptDialogOpening` and `Page.handleJavaScriptDialog` through `chrome.debugger`; a node test now pins that.
- New task t22: delete a project behind a confirm, then sign the deletion in a prompt.

### Results (Opus 5.5, `skill` arm, raw runs in `bench/results/2026-11-06-dialogs/`)

| Task | Correct | Turns | Input tokens | Cost USD | Model s |
| --- | ---: | ---: | ---: | ---: | ---: |
| t22 (n=3) | 3/3 | 7 | 210,180 | 0.147 | 25.1 |
| t22 before F11 (n=1, `before/`) | 1/1 | 11 | 357,784 | 0.214 | 32.4 |
| t1 to t9 regression (n=1 each) | 9/9 | 5 to 10 | 137,707 to 213,662 | 0.130 to 0.184 | 12.7 to 23.7 |

No t22 run used `eval`: each did goto, the click (one run through a plan), `dialog accept`, then `dialog accept --text "Maria Costa"`. The run before F11, on the build then installed, had its click hang behind the confirm, read the page source with curl and `eval`, then stubbed `window.confirm` and `window.prompt` with `eval` in a second page: 4 more turns and 0.067 USD more.

### Caveats

- The baseline is one run. Its answer was right only because the stub happened to work on this fixture; on a page that checks the dialog it would not.
- The first t9 run failed because the Mac's disk was full (ENOSPC in Claude Code's temp folder), not on okyra; it is kept in `enospc/`. The rerun scored 1/1.
- Dialogs in a live Brave through the extension were not tried; the relay is covered by a node test only.
- A dialog that is already open when okyra attaches to a tab makes the attach fail with the dialog named, where it used to hang.

## Console and network (task F13, 2026-11-06)

### What changed, and which cost it cuts

- `console [--errors]` lists what the page logged since the last call: console calls, uncaught errors and the browser's own errors such as a failed load. The first call turns the Runtime domain on for that page and still lists what was logged before it.
- `network [--url part]` lists the requests since the last call (`#3 PUT 500 fetch 61 B <url>`), and `network --body 3` returns one response body. Cuts model turns when an action fails with only "Something went wrong" on screen: the reason is one step away instead of an `eval` hunt.
- New task t24: a notes page whose Save fails through a service worker with a 500. The agent must report the status, the error code in the response body and the console error.

### Results (Opus 5.5, `skill` arm, raw runs in `bench/results/2026-11-06-console-footprint/`)

| Task | Correct | Turns | Input tokens | Cost USD | Model s |
| --- | ---: | ---: | ---: | ---: | ---: |
| t24 (n=3) | 3/3 | 6 | 138,899 | 0.138 | 15.9 |

### Caveats

- No baseline without `console` and `network` was run, so the turns saved on t24 are not measured.
- A message logged before the first `console` call shows its objects by type only (`Object`): the browser kept no preview of them.

## Clean footprint (task F14, 2026-11-06)

### What changed, and which cost it cuts

- okyra no longer turns on the Runtime domain by default; only `console` does, for its page.
- okyra's own scripts (snapshot, click, extract, text, hover, upload) run in an isolated world, one per document. A page that replaces `Array.prototype.map`, `JSON.stringify`, `querySelector` or `setTimeout` cannot break them, and okyra's state stays out of the page's globals. `eval` still runs in the page's world.
- Settle's timer counting stays in the page's world, installed with `Page.addScriptToEvaluateOnNewDocument`. Without the Runtime domain the browser adds a binding only to documents that exist at that moment, so okyra adds it again after every navigation and the observer takes it off `window`.
- No identity spoofing: no automation flag changes, no `navigator.webdriver` change, no client hints. okyra does not hide that it is automation.
- New task t25: a hostile support page that breaks those four built ins, with its answer behind a click and a form. Cuts failed runs on such pages, not turns.

### Results (Opus 5.5, `skill` arm, same folder)

| Task | Correct | Turns | Input tokens | Cost USD | Model s |
| --- | ---: | ---: | ---: | ---: | ---: |
| t25 (n=3) | 3/3 | 7 | 210,230 | 0.155 | 20.2 |
| t1 to t9 regression (n=1 each) | 9/9 | 5 to 10 | 102,159 to 250,083 | 0.122 to 0.198 | 9.8 to 28.6 |

### Caveats

- t25 was not run against the old build, where okyra's helpers ran in the page's world. The engine test `tests/footprint.rs` is the evidence that the old path breaks there; it was not run on the old build either.
- After a navigation the binding `__okyraMutated` is back on every document's `window` until that document's next change takes it off.
- t2, t8 and t9 took 9, 10 and 9 turns. One run each, inside the spread of earlier rounds.

## Desktop tasks t18 and t19, first run (2026-11-24)

First measured round of desktop control, `skill` arm only. Raw runs are in
`bench/results/2026-11-24-desktop/`.

| Task | Arm | Correct | Turns | Input tokens | Output tokens | Cost USD | Model s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| t18 | skill | 0/3 | 12 | 395,084 | 1,929 | 0.254 | 55.3 |
| t19 | skill | 0/3 | 28 | 1,162,558 | 5,430 | 0.526 | 127.5 |

Every run failed, for two gaps in okyra, not in the agent:

- t18: a text field's value is cut to 40 characters (`clean(value, 40)`
  in `crates/okyra-desktop/src/line.rs`), and no command reads the full
  value. The agent saw only the first line of `rota.txt`.
- t19: keys go out as HID events to whatever app is in front, so
  `cmd+shift+g` in the save sheet did not reach it. The agent typed the
  whole path into the name field instead, and TextEdit saved
  `~/t19-ship.txt` or a file named with colons in the home folder.

No speed claim is possible until both are fixed and the round runs again.
The `cu` and `shot` arms, t20 (WhatsApp) and t21 (OCR) are not run.

## Rerun against agent-browser 0.44.0, Sonnet 5.5 (2026-11-24)

Freshness rerun for the comparative claims (an internal claims review). Raw runs in
`bench/results/2026-11-24-rerun-ab044/`.

| Item | Value |
| --- | --- |
| okyra | 0.1.0, the public download `okyra-0.1.0-aarch64-apple-darwin.tar.gz` (checksum checked), through its MCP server (`okyra` arm) |
| agent-browser | 0.44.0 (npm `latest`, 2026-11-23), through its CLI with its `core` skill (`abcli` arm), installed in its own folder |
| Model | `claude-sonnet-5-5` in every run, from `modelUsage`. **Not Opus**: `BENCH_MODEL` was unset and Claude Code's default was Sonnet 5.5. So this round does not replace the Opus headline |
| Browser | the same Brave install for both, headless (`OKYRA_CHROME` and `AGENT_BROWSER_EXECUTABLE_PATH` set; without `OKYRA_CHROME` okyra 0.1.0 picked Google Chrome) |
| Runs | T2 to T7, 5 per tool per task, arms interleaved, both tools warm |

| Task | Tool | Correct | Turns | Input tokens | Output tokens | Cost USD | Model s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| T2 search | okyra | 5/5 | 4 | 240,356 | 336 | 0.151 | 10.0 |
| T2 search | agent-browser CLI | 5/5 | 5 | 319,014 | 543 | 0.179 | 17.9 |
| T3 form | okyra | 5/5 | 3 | 179,733 | 545 | 0.146 | 11.6 |
| T3 form | agent-browser CLI | 5/5 | 8 | 518,222 | 1,321 | 0.210 | 30.2 |
| T4 login | okyra | 5/5 | 3 | 178,617 | 292 | 0.140 | 9.6 |
| T4 login | agent-browser CLI | 5/5 | 4 | 251,936 | 374 | 0.168 | 20.7 |
| T5 single page app | okyra | 5/5 | 5 | 301,139 | 583 | 0.159 | 14.3 |
| T5 single page app | agent-browser CLI | 5/5 | 6 | 384,052 | 648 | 0.188 | 20.3 |
| T6 pagination | okyra | 5/5 | 3 | 178,524 | 305 | 0.140 | 10.8 |
| T6 pagination | agent-browser CLI | 5/5 | 6 | 381,851 | 868 | 0.187 | 21.6 |
| T7 late content | okyra | 5/5 | 3 | 178,553 | 258 | 0.148 | 8.6 |
| T7 late content | agent-browser CLI | 5/5 | 4 | 251,367 | 317 | 0.166 | 12.5 |

Summary, okyra vs agent-browser CLI:

| Measure | okyra | agent-browser CLI | Difference |
| --- | ---: | ---: | ---: |
| Correct | 30 of 30 | 30 of 30 | same |
| Turns, average of task medians | 3.5 | 5.5 | 36% fewer |
| Turns, mean of all 30 runs | 3.50 | 5.43 | 36% fewer |
| Cost, average of task medians | $0.147 | $0.183 | 19.5% lower |
| Cost, mean of all 30 runs | $0.153 | $0.189 | 19% lower |
| Model API time, average of task medians | 10.8 s | 20.5 s | 47% less |

Cost ranges per task: okyra $0.139 to $0.189, agent-browser $0.158 to $0.249.

### What this means for claims

- The gap in turns holds on current versions: 36% fewer model turns on Sonnet 5.5, every task fewer, both 30 of 30 correct.
- The cost gap is about 19% to 19.5%, just under the 20% line of task V4. So: no cost claim on Sonnet from this round.
- The Opus claims (44% fewer turns, 48% lower cost, against 0.39.0) are not confirmed by this round. They need an Opus rerun with `BENCH_MODEL=claude-opus-5-5`.
- Per turn context is larger than in October (about 60,000 input tokens a turn for both tools, against about 40,000), which shrinks the cost share of each saved turn. Not isolated.

### Caveats

- One model, six tasks, n=5. T2 and T3 are tuned tasks. The held out and untuned tasks (T8 to T15) were not rerun.
- okyra 0.1.0 is the download build of 2026-10-16, not `main`.
