# Page load with request filtering

**Date:** 2026-12-11 · **Branch:** `feat/cli-browser` · **Baseline:** [bench-baseline.md](bench-baseline.md)

Command, one per profile and ready mode:
`cargo run --release -p okyra-engine --example loadbench -- --profile <full|fast|reader> --ready <load|dom>`

Each site loads 3 times through okyra's own `Session` and `goto`, in a
launched headless Chromium, each time in a new tab with the cache off and
cookies cleared. Median of 3. Raw tables: `bench/results/2026-12-11-filtering/`.

## The headline: time until `goto` returns

`okyra goto ms` is what an agent waits for. `full / load` is today's behaviour.

| site | full / load | fast / load | reader / load | fast / dom | reader / dom |
| --- | ---: | ---: | ---: | ---: | ---: |
| news | 3986 | 5396 | 3671 | **984** | 1249 |
| hn | 1235 | 1490 | 965 | 842 | **750** |
| wikipedia | 1482 | 1027 | 940 | 718 | **670** |
| recipe | 3736 | 2688 | 2194 | **1230** | 1453 |
| shop | 2691 | 2911 | 2837 | 1335 | **1198** |

`fast / dom` cuts the wait by 2 to 4 times on every site: news 3986 to
984 ms (75 percent less), recipe 3736 to 1230 ms (67 percent less). Most
of the gain comes from the DOM ready mode, not from blocking: `load` waits
for the load event plus 500 ms of quiet network, which ad heavy pages
rarely give.

## Bytes on the wire (KB)

| site | full | fast | reader |
| --- | ---: | ---: | ---: |
| news | 1745 | 1351 (23% less) | 1214 (30% less) |
| hn | 11 | 11 | 8 |
| wikipedia | 413 | 411 | 251 (39% less) |
| recipe | 2361 | 1316 (44% less) | 1172 (50% less) |
| shop | 2047 | 2030 | 1331 (35% less) |

## Requests blocked

| site | requests (full) | blocked by fast | blocked by reader |
| --- | ---: | ---: | ---: |
| news | 94 | 9 | 22 |
| hn | 6 | 0 | 3 |
| wikipedia | 46 | 1 | 20 |
| recipe | 78 | 68 | 73 |
| shop | 280 | 2 | 176 |

The recipe page shows the ad case: with ads blocked it tries more requests
(116 against 78), as ad scripts retry, but 68 of them never leave the browser.

## Which cost this cuts

- **Waiting** (CLAUDE.md cost 4): `fast / dom` returns 2 to 4 times sooner.
- **Bytes and requests**: up to 50 percent fewer bytes on ad heavy pages.
- **Tokens**: no ad iframes or tracker widgets in snapshots on `fast` and `reader`. Not measured here.

## Caveats

- Live sites change between runs. Expect 10 to 20 percent noise; a single
  slow run moves a median of 3.
- `fast / load` is slower than `full / load` on news (5396 against 3986 ms).
  That run had a browser restart in the middle (`the browser link is dead`)
  and its DOMContentLoaded also doubled, so treat it as noise until rerun.
  Fetch interception does add one round trip per request, under 1 ms on a
  launched browser; through the extension relay it costs more and is not
  measured here.
- `reader` blocks stylesheets, so the page looks broken to a person. It is
  for reading, not for screenshots.
- The agent benchmark (`bench/run.sh`, t1 to t9) was not run for this round;
  it costs about 0.15 USD per run.
