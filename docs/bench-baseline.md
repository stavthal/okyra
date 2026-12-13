# Page load baseline

**Date:** 2026-12-11 · **Branch:** `feat/cli-browser` · **Profile:** none (no filtering, the state before Phase 2)

Command: `cargo run --release -p okyra-engine --example loadbench -- 3`

Each site loads 3 times in a launched headless Chromium, each time in a fresh
browser context with the cache off. The table shows the median.

| site | requests | blocked | KB | DOMContentLoaded ms | DOM stable ms | load ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| news | 94 | 0 | 1748 | 455 | 874 | 503 |
| hn | 7 | 0 | 12 | 855 | 855 | 1049 |
| wikipedia | 53 | 0 | 628 | 544 | 733 | 736 |
| recipe | 81 | 0 | 2365 | 539 | 1229 | 1044 |
| shop | 286 | 0 | 2049 | 700 | 879 | 700 |

## Sites

| name | URL |
| --- | --- |
| news | https://www.bbc.com/news |
| hn | https://news.ycombinator.com/ |
| wikipedia | https://en.wikipedia.org/wiki/Rust_(programming_language) |
| recipe | https://www.bbcgoodfood.com/recipes/easy-chocolate-chip-cookies |
| shop | https://www.ikea.com/us/en/p/billy-bookcase-white-00263850/ |

## What each column means

- **requests**: requests the page started, counted once per request id, until the run ends.
- **KB**: `encodedDataLength` summed over finished requests, so bytes on the wire.
- **DOMContentLoaded ms**: from `Page.navigate` to `Page.domContentEventFired`.
- **DOM stable ms**: the first moment after DOMContentLoaded followed by 300 ms with no DOM mutation, from a MutationObserver in the page. This is the "DOM usable" signal Phase 2 makes okyra wait on.
- **load ms**: to `Page.loadEventFired`.
- A run ends 2 s after the load event once no request runs, or at 25 s.

## Caveats

- Live sites change between runs; numbers move by about 10 to 20 percent.
- allrecipes.com, seriouseats.com and simplyrecipes.com answer a headless browser with a 2 request refusal page, so they were left out.
- The DOM stable time is computed after the run from recorded mutation times. It can come before the load event, which is the point: the page is usable before every image is in.
