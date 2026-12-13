# okyra brand exports (task N6, 2026-10-14)

Raster files made from `brand/final/` (never edited). Colours: Lime `#C5F135` mark and Snow `#F2F2EE` wordmark on Ink `#0E1013`. Text is copied from okyra-landing pages; the one image with numbers (Product Hunt gallery 3) carries footnote 1 and the Vercel attribution as an internal comparative advertising review requires. No Vercel marks anywhere; "agent-browser" appears only in table text and notes, never as a headline.

Nothing here is uploaded. Every PNG is opaque RGB (no alpha), compressed losslessly (zlib 9, adaptive filters, no palette).

## Regenerate

| What | Command | Script |
| --- | --- | --- |
| Social and launch files (this folder) | `node brand/exports/generate.mjs` (from `kyma/`) | `brand/exports/generate.mjs`, uses sharp from `../okyra-landing/node_modules` |
| Web files (favicons, OG cards) | `npm run og` (in `okyra-landing/`) | `okyra-landing/scripts/generate-og.mjs` |

Look at every PNG at its real size after a rerun.

## Social and launch, in `kyma/brand/exports/`

| File | Pixels | Used where | Checked |
| --- | --- | --- | --- |
| `producthunt-thumbnail-240.png` | 240x240 | Product Hunt thumbnail | size, PNG RGB, by eye |
| `avatar-400.png` | 400x400 | X and LinkedIn avatar; mark stays inside the circle crop | size, PNG RGB, by eye |
| `email-header-600x120.png` | 600x120 | Email header at 1x (set `width="600"`) | size, PNG RGB, by eye |
| `email-header-1200x240@2x.png` | 1200x240 | Same header for retina, shown at 600 wide | size, PNG RGB, by eye |
| `linkedin-company-banner-1128x191.png` | 1128x191 | LinkedIn company page cover; content right of the logo overlap | size, PNG RGB, by eye |
| `linkedin-profile-banner-1584x396.png` | 1584x396 | LinkedIn personal profile cover; content right of the photo | size, PNG RGB, by eye |
| `x-header-1500x500.png` | 1500x500 | X header; content right of x 520 (avatar) and inside y 80 to 420 (phone crop) | size, PNG RGB, by eye |
| `github-social-preview-1280x640.png` | 1280x640 | GitHub social preview for `stavthal/okyra-benchmarks` (Settings, Social preview). Not uploaded | size, PNG RGB, 68 KB (limit 1 MB), by eye |
| `github-social-preview-okyra-1280x640.png` | 1280x640 | GitHub social preview for `stavthal/okyra` (Settings, Social preview). Not uploaded | size, PNG RGB, 63 KB (limit 1 MB), by eye |
| `readme-logo-dark.svg`, `readme-logo-light.svg` | 252x66 | README logo: Lime and Snow for dark mode, Moss and Ink for light, through `<picture>` | rendered on GitHub dark and light, by eye |
| `producthunt-gallery-1-1270x760.png` | 1270x760 | Product Hunt gallery 1: hero headline, body and the terminal plan from `HeroDemo.astro` | size, PNG RGB, by eye |
| `producthunt-gallery-2-1270x760.png` | 1270x760 | Product Hunt gallery 2: "How it works", the four costs and the daemon diagram | size, PNG RGB, by eye |
| `producthunt-gallery-3-1270x760.png` | 1270x760 | Product Hunt gallery 3: comparison table (turns, cost, correct answers), 48% with 31%, footnote 1, Vercel notice | size, PNG RGB, by eye, claim wording against `comparative-advertising.md` |

## Web, in `okyra-landing/public/`

| File | Pixels | Used where | Checked |
| --- | --- | --- | --- |
| `favicon.ico` | 16, 32, 48 (PNG entries) | `<link rel="icon" sizes="32x32">`, old browsers, search results. Ink tile so it reads on light and dark tabs | entries and sizes parsed, by eye at 16, 32, 48 on white and dark grey |
| `favicon.svg` | vector, 32 grid | `<link rel="icon" type="image/svg+xml">`; small mark, Ink on light, Lime on dark through `prefers-color-scheme` (kept from W1, same path as `mark-small.svg`) | `xmllint`, by eye |
| `apple-touch-icon.png` | 180x180 | `<link rel="apple-touch-icon">`, Organization JSON-LD logo | size, RGB no alpha, by eye |
| `icon-192.png` | 192x192 | `site.webmanifest` | size, RGB no alpha |
| `icon-512.png` | 512x512 | `site.webmanifest` | size, RGB no alpha, by eye |
| `icon-maskable-512.png` | 512x512 | `site.webmanifest`, `purpose: maskable`; mark at 56%, inside the 80% safe circle | size, RGB no alpha, by eye |
| `site.webmanifest` | | `<link rel="manifest">` | valid JSON |
| `og/home.png` | 1200x630 | `og:image` and `twitter:image` on `/`, `/blog/`, 404 (default in `DEFAULT_SEO`) | size, RGB, by eye, text from `content.ts` hero |
| `og/benchmark.png` | 1200x630 | `/benchmark/` | size, RGB, by eye, text from the page |
| `og/privacy.png` | 1200x630 | `/privacy/` | size, RGB, by eye, text from the page |
| `og/terms.png` | 1200x630 | `/terms/` | size, RGB, by eye, text from the page |

The OG and Twitter card is one file per page (`summary_large_image` takes the same 1200x630 image). Per page paths and alt texts live in `OG_CARDS` in `okyra-landing/src/data/site.ts`; `ProsePage.astro` takes an `og` prop.

## Decisions

- The favicon `.ico`, touch and PWA icons put the mark on an Ink square. brand.md allows a coloured square only for app and store icons; these are browser and home screen icons, and a bare Ink mark disappears on a dark tab. The SVG favicon stays a bare mark.
- The benchmark card and the GitHub preview leave the competitor's name out of the headline ("How we measured okyra", "okyra agent benchmark"), per the headline rule in the landing CLAUDE.md.
- Card text is Helvetica Neue (bundled with macOS), rendered to pixels; SF Pro is not used in images because of its licence (brand.md, Type).
