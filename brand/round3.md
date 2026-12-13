# okyra brand, round 3: artistic directions in the style of C

**Date:** 2026-10-13 · **Status:** four new directions for the owner to choose from. Nothing here is final.

Owner feedback on round 1: "Try some more for something more artistic, in the style of C." Each direction keeps C's DNA (forward slant, the long and half ratio, speed, lime) and pushes it toward something you would remember after one look.

**Contact sheet:** `directions/contact-sheet-3.png` (C at the top for reference, then G, H, I, J in light and dark: full mark, 96, 64, 32, 16, real pixel views at 16 and 32, lockup, terminal line, README badge).

## Files per direction

| File | What it is |
| --- | --- |
| `mark.svg` | Full mark, `viewBox="0 0 64 64"`, for 64 px and up |
| `mark-small.svg` | Simplified mark, `viewBox="0 0 32 32"`, for 16 to 48 px (favicon, terminal, badge) |
| `wordmark.svg` | "okyra" drawn as strokes and paths, no font |
| `lockup.svg` | Full mark plus wordmark |
| `preview.png` | The direction alone, light and dark |

All SVGs are hand written, `currentColor` only, no gradients, no raster, and pass `xmllint --noout`. Two tone parts use `fill-opacity="0.5"` on `currentColor` (G, H) or the classes `hull` and `sail` (I), so one file works on both backgrounds.

## Shared colours

Contrast is WCAG 2, computed from the hex values.

| Name | Hex | Ratio | Use |
| --- | --- | ---: | --- |
| Lime | `#C5F135` | 14.52 on Ink | Mark on dark |
| Moss | `#4D7C0F` | 4.78 on Paper | Mark and accent text on light |
| Lime at 50% on Ink | renders `#6A8124` | 4.34 on Ink | Trailing parts (G streaks, H far wing) on dark |
| Moss at 50% on Paper | renders `#A4BB83` | 2.01 on Paper | Trailing parts on light. Decorative only, below 3:1 |
| Snow | `#F2F2EE` | 16.98 on Ink | Wordmark on dark |
| Ink | `#0E1013` | 18.22 on Paper | Wordmark on light |

Lime on Paper is 1.17:1: never use it on light.

## G. Ink

**Idea:** a flat brush pulls two strokes, long and half. The crisp slanted head leads; the dry tail splits into three tapering streaks behind it. Calligraphy cut into hard geometry.

- **Mark:** two parallelogram heads on C's 1 to 2 slant, each trailing three tapered streaks at 50% tint. Total length 60 and 30 units.
- **Small mark rule:** each bar becomes one solid head plus one centred tapered streak. No tint below 64 px.
- **Wordmark:** C's italic skeleton (stroke 5.5, 12 degrees) with the y descender turning into a brush swash that runs back under "ok", the same taper as the streaks.
- **Strengths:** the most painterly of the four and closest to C; the streaks make speed obvious; the swash ties word and mark into one gesture.
- **Risks:** speed streaks are a common sports and courier motif. At 16 px the streaks shrink to a hairline, so the small mark is close to C and still carries a faint F. The swash makes the wordmark wider and busier in a README header.

## H. Swift

**Idea:** the swift, the bird English names for speed, which is what ὠκύς means. Seen in flight, the near wing is long and the far wing is half its length through foreshortening, so the half ratio becomes part of the drawing.

- **Mark:** two scythe wings and a slim body with a forked tail; the far wing is at 50% tint, which adds depth.
- **Small mark rule:** one colour, no tint, slightly thicker far wing and body so the 16 px drawing keeps three readable parts (wing, wing, head).
- **Wordmark:** lighter stroke (4.75) and a steeper 14 degree slant to match the wing sweep; the y descender curves back like a wing tip.
- **Strengths:** the most memorable and the most "artistic"; a real double meaning (swift the bird, swift the word); reads as a bird at every size, never as an F, pin, refresh icon or triangle; lime on Ink looks like a living thing in a terminal.
- **Risks:** bird marks are a crowded category (Twitter's old bird, many airlines), so a visual trademark search matters more here. It says "fast" but nothing about agents or browsers. At 16 px it can read as a generic arrow cursor.

## I. Ship

**Idea:** νηῦς ὠκεῖα, Homer's swift ship. The sail is half the hull; the painted eye on the bow (the ophthalmos of Greek warships) looks forward.

- **Mark:** an upswept stern curl, long hull with a bronze ram, an eye cut into the bow, and a forward leaning square sail. Two parts: `hull` in the text colour, `sail` in the accent.
- **Small mark rule:** the curl becomes a straight upswept stern, the eye is dropped, the sail stays as C's parallelogram. At 16 px it is two shapes: sail and hull.
- **Wordmark:** a calmer 8 degree slant, the y descender ending in a short flat foot like a keel.
- **Strengths:** the strongest link to the Greek name and to STH Labs being in Greece; the eye is a detail people remember and talk about; the two tone version puts the accent on the "half".
- **Risks:** at 16 and 32 px it reads as a sailboat or sleigh, which is generic and has nothing to do with software. Near water imagery, close to the old kyma wave idea the brand moved away from. The weakest favicon of the four.

## J. Slipstream

**Idea:** the o of okyra cut through by two forward bars, long and half, as if air rushes past it. The mark and the first letter are the same shape.

- **Mark:** a ring (outer 28, counter 12 on the 64 grid) with two slanted cuts entering from the trailing side; the upper cut opens into the counter, the lower is half as long. Built with an SVG mask.
- **Small mark rule:** thicker ring (counter 6 on the 32 grid) and cuts exactly 4 units (2 px at 16), so the gaps survive as whole pixels.
- **Wordmark:** the o is the small mark itself, followed by C's kyra strokes.
- **Strengths:** a solid round silhouette, the most robust at 16 px and in a badge; the o in the word makes mark and type literally one piece.
- **Risks:** the least artistic of the four and the one that drifts furthest from C's bars. Can read as a Cyrillic э or a reversed C with a dot. The mask may need flattening to plain paths for some icon pipelines. Note: the other brand agent's `e-counter-o` also works from the o, so compare the two before choosing.

## Recommendation

My recommendation is **H. Swift**. The decision is the owner's.

It is the only one that is clearly art rather than a tech icon, it carries a true double meaning of the name, the half ratio lives naturally inside the drawing, and it holds up at 16 px without looking like an F. Choose **G. Ink** if staying close to C matters more than memorability. I would not choose I as the favicon; its eye and sail could live on as an illustration on the landing page instead. Whatever is picked, run a visual trademark search in classes 9 and 42 first, especially for H.
