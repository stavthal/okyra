# okyra brand: three directions

**Decision 2026-10-13: the owner chose O, Open o (round 5). Final files are in `brand/final/`; the source drawings stay in `brand/directions/o-open-o/`. Notes on O are in `brand/round5.md`. Colours: lime #C5F135 on ink, moss #4D7C0F on paper.**

**Date:** 2026-10-13 · **Status:** directions for the owner to choose from (task N5). Nothing here is final. Once a direction is picked, its files move up to `brand/mark.svg`, `brand/wordmark.svg` and `brand/lockup.svg`, the other two stay in `brand/directions/` for the record, and the colours become the design tokens for `okyra-landing`.

**Positioning these marks serve** (from `docs/SAVINGS.md`): a developer tool. Fast browser control for AI agents that cuts model turns and model cost about in half versus Vercel agent-browser (44% fewer turns, 48% lower cost per task, measured). Buyers are engineering teams, QA automation and agent platform companies. The brand lives in a terminal, on GitHub and on a landing page next to cost comparison charts, so it must read as serious, technical and fast. No wave imagery (that was kyma) and no triangle.

## Files

| File | What it is |
| --- | --- |
| `directions/contact-sheet.png` | All three directions on one sheet, light and dark |
| `directions/<dir>/preview.png` | One direction: mark at 192, 96, 64, 32 and 16 px, 16 and 32 px magnified to show the real pixels, lockup, terminal header, browser tab favicon, README size wordmark |
| `directions/<dir>/mark.svg` | The mark alone, `viewBox="0 0 32 32"`, one path, `fill="currentColor"` |
| `directions/<dir>/wordmark.svg` | "okyra" as paths, `stroke="currentColor"`, no font needed |
| `directions/<dir>/lockup.svg` | Mark plus wordmark, mark spans ascender to baseline |

`<dir>` is `a-leading-edge`, `b-batch` or `c-half`.

All SVGs are written by hand: viewBox set, no editor metadata, no raster images, no gradients, every colour is `currentColor` so the file takes the colour of its context (CSS `color`). Opened on its own, a file shows black. All pass `xmllint --noout`.

## Shared foundation (all three directions)

### Neutrals

Contrast is the WCAG 2 ratio, computed from the hex values. Body text needs 4.5:1, large text and graphics need 3:1.

| Name | Hex | On Paper | On Ink | Use |
| --- | --- | ---: | ---: | --- |
| Ink | `#0E1013` | 18.22 | | Mark and text on light, dark background |
| Paper | `#FAFAF7` | | 18.22 | Light background, mark on dark |
| Snow | `#F2F2EE` | 1.07 | 16.98 | Text and mark on Ink when pure Paper glares |
| Graphite | `#5B616B` | 5.96 | 3.05 | Secondary text on light. On Ink only for large text |
| Mist | `#9AA0A8` | 2.52 | 7.23 | Secondary text on dark. Never as text on light |

### Type

- **Wordmark:** drawn by hand on a grid (x height 20 units, ascender 28, descender 8, stroke 4 or 5.5). It is not a font, so it never depends on installed fonts. I did not outline SF Pro: Apple's SF Pro licence allows it only for mockups of Apple platform interfaces, which rules out a logo.
- **Text next to the brand** (site, docs, README images): the system stack, `-apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif`, and for code `ui-monospace, "SF Mono", Menlo, Consolas, monospace`. Rendered live, never outlined, so no licence issue.
- **Name in running text:** always lowercase, `okyra`, also at the start of a sentence in headings and UI. Pronounced one way everywhere (the owner picks the stress, see `launch/naming.md`).

### Clear space and sizes (the same rule for every direction)

- **Clear space:** keep empty space on every side equal to a quarter of the mark's width (8 units of the 32 unit grid). For the lockup, keep half the mark height free on every side.
- **Mark minimum:** 16 px. All three marks are built so that their edges fall on whole pixels at 16 and 32 px (even coordinates on the 32 unit grid). Use the mark at 16, 32, 64 or larger whole multiples when you can; 24 px works but softens the edges.
- **Wordmark minimum:** 14 px tall for the whole SVG box (x height about 7 px). Below that, set `okyra` in the live monospace font instead (terminal banners, `--help` output).
- **Lockup minimum:** 24 px tall. Below that, use the mark alone.
- **Favicon:** the mark alone, Ink on light browser chrome and Snow on dark, through `prefers-color-scheme` or two files.

### Do

- Use one colour per mark: Ink, Paper, Snow or the direction's accent.
- Put the accent mark on Ink, or the text safe accent on Paper, as listed per direction.
- Scale the SVG; keep the aspect ratio.
- Next to cost charts, colour okyra's bar with the accent and the competitor's bar with Graphite or Mist. Never colour the competitor in the accent.

### Do not

- Do not add gradients, shadows, outlines or glows to the mark.
- Do not stretch, rotate, mirror or reslant the mark. Each direction leans forward on purpose; mirrored it reads as going backwards.
- Do not set the wordmark in a font, or retype it, or change its letter spacing.
- Do not put the mark in a coloured circle or square except for the future app or store icon, which store-icon-designer builds.
- Do not use wave shapes, triangles, or another company's logo next to the mark as if it were part of it. In comparisons, name the competitor in plain text only.

## Direction A. Leading edge

**Idea:** ὠκύς, swift, Homer's word for fast ships. The o of okyra with one corner squared into a leading edge, like a bow cutting forward.

- **Mark:** a disc of radius 14 on the 32 grid whose top right quarter is a square, with a round counter of radius 7 at the centre (ring thickness 7 units, 3.5 px at 16). One path, even odd fill. At 16 px it is a ring with one sharp corner and holds up in both modes.
- **Wordmark:** geometric, upright, monoline, round caps. The friendliest of the three.
- **Accent:** Signal `#F5561D`. On Ink 5.65:1, on Paper 3.22:1 (graphics and large text only). Text safe on Paper: Ember `#C2410C`, 4.95:1.
- **Strengths:** comes straight from the name, simplest silhouette, the most ownable of the three, warm accent that stands out next to grey competitor bars.
- **Risks:** a filled drop with a sharp corner is close to a map pin turned on its side, and a squared o can read as a Greek sigma (σ). I tried the same corner in the wordmark's o and it read as "σkyra", so the wordmark keeps a plain o. The round caps feel softer than "serious B2B" may want.

## Direction B. Batch

**Idea:** one call runs a whole plan. Three steps (goto, fill, click) inside one pair of square brackets, the way okyra takes a plan as one array instead of one model turn per step.

- **Mark:** two square brackets and three square dots, all on a 2 unit grid, so every edge is a whole pixel at 16 px (bracket 2 px, gaps 1 px, dots 2 px). The crispest favicon of the three; it looks drawn for the terminal because it is made of terminal pixels.
- **Wordmark:** square monospace, every letter in an 18 unit cell, butt ends and mitre joins, like a terminal font. Sits naturally in a CLI banner and on GitHub.
- **Accent:** Cobalt `#3D63FF`. On Paper 4.54:1 (passes for text), on Ink 4.02:1 (graphics and large text). On Ink for text use Cobalt light `#7C98FF`, 7.07:1.
- **Strengths:** says what the product does, not only that it is fast. Strongest at 16 px. The brackets and dots give a ready system for illustrations (plans as rows of steps, a long row of agent-browser steps next to a short okyra one).
- **Risks:** brackets and dots are a common developer motif (array, ellipsis, loading), so the shape alone is less distinctive and harder to protect than A. The square `y` in the wordmark is unusual and needs a second look at small sizes. Blue is the default colour of developer tools.

## Direction C. Half

**Idea:** the measured result. Two bars leaning forward, the second exactly half the length of the first: half the turns, half the cost.

- **Mark:** two parallelograms on a 1 to 2 slant (about 27 degrees), each 10 units tall with a 4 unit gap; the top bar is 16 units long, the bottom 8. Horizontal edges fall on whole pixels; the slanted edges are antialiased, which is fine at 16 px but softer than A or B.
- **Wordmark:** the same geometric skeleton as A, heavier (stroke 5.5) and slanted 12 degrees, butt ends. The fastest looking of the three.
- **Accent:** Lime `#C5F135`. On Ink 14.52:1, on Paper 1.25:1 (never on light). On light use Moss `#4D7C0F`: 4.78:1 on Paper.
- **Strengths:** ties the brand to the comparison chart on the landing page; the mark is the chart. Lime on Ink is loud and memorable in a terminal and on a dark site.
- **Risks:** forward slanted bars are a familiar "speed" and fintech shape, and together they can read as a stylised F. The claim it encodes ("half") is a measured average, 26% to 58% per task (`docs/SAVINGS.md`); if later benchmarks move the number, the mark tells a story the data no longer backs. Lime needs a different colour on light pages, so it is effectively two brand colours.

## Recommendation

My recommendation is **B. Batch**, with A as the runner up. The decision is the owner's.

Why B: the buyers are engineers judging a tool, and B is the only mark that explains the product's mechanism (one call, a whole plan), which is the reason the savings exist. It is the crispest at 16 px and in a terminal, it gives the landing page a visual language for the before and after charts, and Cobalt passes 4.5:1 on Paper for text. Choose A instead if ownership and a link to the Greek name matter more than explaining the mechanism; A is the easiest to trademark. I would not choose C: it ties the identity to a number that may change, and its shape is the least distinctive.

Before any direction goes public: run a visual trademark search for the chosen mark in classes 9 and 42 (the owner already runs the word search for OKYRA), and fix the pronunciation.

## Next

After the owner picks: move the chosen files to `brand/`, add the tokens to `okyra-landing`, then illustrations in the chosen style (`brand/illustrations/`, the savings chart and an empty state) and any glyphs (`brand/glyphs/`). Then hand off to asset-producer for favicon, social card and README exports. okyra is a CLI with no app, so store-icon-designer is only needed if an app or store listing appears later.

## Round 2: between A and C

**Date:** 2026-10-13 · **Owner feedback on round 1:** "something between A and C. Both are really nice. Maybe C more." Three hybrids, weighted toward C, on `directions/contact-sheet-2.png` (A and C at the top for reference). Round 1 weak points these had to fix: A read as a map pin or drop at 16 px, C read as a slanted F. I rendered each at 16, 32 and 64 px on Paper and Ink and checked it does not read as an F, a pin, a refresh icon or a triangle.

| Folder | Files |
| --- | --- |
| `directions/d-bow-bars/` | `mark.svg`, `wordmark.svg`, `lockup.svg`, `mark-duo-dark.svg`, `mark-duo-light.svg`, `preview.png` |
| `directions/e-counter-o/` | `mark.svg`, `wordmark.svg`, `lockup.svg`, `preview.png` |
| `directions/f-half-and-o/` | `mark.svg`, `wordmark.svg`, `lockup.svg`, `mark-duo-dark.svg`, `mark-duo-light.svg`, `preview.png` |

Same rules as round 1: `viewBox="0 0 32 32"`, `currentColor`, no gradients or rasters, all files pass `xmllint --noout`. Every horizontal edge sits on an even unit, so it is a whole pixel at 16 and 32 px. E and F use one shared lean, a 1 to 4 skew (14 degrees) written as a `transform` on the mark group; D keeps C's steeper 1 to 2 lean. The `mark-duo-*` files are the combined colourway with fixed hex fills, so they do not follow `currentColor`.

All three wordmarks start from C's italic wordmark, which the owner liked: the same skeleton and the 5.5 stroke. D keeps it as it is (12 degrees, butt ends). F matches its mark's 14 degree lean. E also leans 14 degrees but gets round ends to match its rounded mark.

### Colourways

Contrast is the WCAG 2 ratio from the hex values. Graphics need 3:1, body text 4.5:1.

| Colour | Hex | On Paper `#FAFAF7` | On Ink `#0E1013` | Use |
| --- | --- | ---: | ---: | --- |
| Lime | `#C5F135` | 1.25 | 14.52 | The mark on Ink. Never on light |
| Moss | `#4D7C0F` | 4.78 | 3.82 | Lime's partner on light, passes for text |
| Signal (orange) | `#F5561D` | 3.22 | 5.65 | The mark on Ink. On Paper for graphics and large text only |
| Ember | `#C2410C` | 4.95 | 3.68 | Signal's partner on light, passes for text |
| Combined, dark | Lime + Signal | | 14.52 and 5.65 | Two tone mark on Ink. Lime against Signal is 2.57:1, enough to tell the pieces apart |
| Combined, light | Moss + Ember | 4.78 and 4.95 | | Two tone mark on Paper. Moss against Ember is only 1.04:1 in lightness, so the pieces separate by hue alone; fine for most people, weak for red green colour blindness |

The combined colourway needs a mark in two pieces. D and F have them (orange for the A part, lime for the C part). E is one shape, so its combined form is an orange mark with lime used elsewhere, for example the chart bar or terminal `ok`.

### D. Bow bars

**Idea:** C's two forward bars, restacked. The short bar now leads on top and the long bar sits under it, so the pair reads as the comparison chart (okyra's half next to the full run) instead of an F. Each bar ends in A's bow: a flat deck meeting a round hull at a squared point, the ὠκύς fast ship.

- **At 16 px:** two bars, 5 px each with a 2 px gap. Clean in both modes. It cannot read as an F any more because the short bar is on top and forward.
- **Strengths:** the most C of the three, the simplest silhouette, crisp horizontal edges, strong in lime on Ink and in a terminal. The bow curve is what makes it okyra's rather than a generic speed mark.
- **Risks:** at large sizes the two curves on the right can suggest a stemless B or a 3. The A link (the bow) is subtle; most people will see "two fast bars" and not the o. Forward bars are still a common speed motif.

### E. Counter o

**Idea:** A's o redrawn on C's slant. A rounded square o, leaning 14 degrees, with A's one squared corner, and its counter cut as C's two bars: the full bar on top, the half bar below, finishing level with it at the leading edge.

- **At 16 px:** a solid italic o with two slots. The smaller corner radius (8 instead of A's 14) removes the map pin; it reads as a rounded tile. The half slot sits on the leading side, because on the trailing side the counter read as an F.
- **Strengths:** the most ownable shape, one solid silhouette that holds up as a favicon and later as an app icon, and it keeps the o of the name. The friendliest of the three.
- **Risks:** the most A of the three, which is the opposite of "maybe C more". At 16 px the slots can read as an e or a little list icon, and at 192 px the outer shape is still leaf like. One piece only, so no two tone version.

### F. Half and o

**Idea:** C's long bar and half bar kept exactly, and the o of okyra set in the empty space beside the half bar, the space that made C read as an F. Read in order: the old run, then okyra, half the length, and the o.

- **At 16 px:** a bar over a short bar and a small ring with a visible 3 px counter. Not an F (the bottom row is full), not a pin, not a refresh icon.
- **Strengths:** keeps C almost untouched, which is what the owner leans toward, and adds the name's o in plain sight. Clearest two tone version: lime bars, orange o. The pieces map straight onto landing page charts.
- **Risks:** three pieces, the busiest at 16 px. It can be read as a pictogram (a bar and a wheel, a toggle switch) or as the characters "=o". The ring is the smallest element, so it is the first to soften below 16 px.

### Recommendation, round 2

My pick is **F. Half and o**, with D as the runner up. The decision is the owner's.

Why F: it keeps C, which the owner leans toward, fixes C's F reading by filling the exact space that caused it, and brings A in as the o of the name rather than as a hidden detail. It also has the best two colour story (lime for the saving, orange for okyra). Choose **D** if the 16 px favicon and terminal matter most: it is the cleanest small and the boldest, at the cost of a weaker link to the name. Choose **E** if a single solid, ownable shape matters more than leaning toward C; it is also the best base for a future app icon.

Round 1's caution still applies to D and F: they encode "half", a measured average of 26% to 58% per task (`docs/SAVINGS.md`). Before any of these goes public, run a visual trademark search in classes 9 and 42.
