// Social and launch images for okyra (task N6). Writes PNGs next to this file.
// Drawing comes from ../final/mark.svg and ../final/lockup.svg (never edited
// here); text is copied from okyra-landing pages and src/data. Claims follow
// an internal comparative advertising review: the one image with numbers carries
// footnote 1 and the Vercel attribution.
//
// Uses sharp from okyra-landing (a devDependency there):
//   node brand/exports/generate.mjs
import { createRequire } from 'node:module';
import { readFileSync, writeFileSync } from 'node:fs';

const here = (p) => new URL(p, import.meta.url).pathname;
const sharp = createRequire(here('../../../okyra-landing/package.json'))('sharp');

const INK = '#0e1013';
const INK2 = '#16191e';
const INK3 = '#1f2329';
const SNOW = '#f2f2ee';
const MIST = '#9aa0a8';
const LIME = '#c5f135';
const MOSS = '#4d7c0f';
const SANS = "'Helvetica Neue', Helvetica, Arial, sans-serif";
const MONO = 'Menlo, Monaco, monospace';

const MARK = readFileSync(here('../final/mark.svg'), 'utf8').match(/ d="([^"]+)"/)[1];
// Lockup body (164x40 box): mark in Lime, wordmark in Snow, as brand.md sets them on Ink.
const lockupBody = (markFill, wordStroke) =>
  readFileSync(here('../final/lockup.svg'), 'utf8')
    .replace(/^[\s\S]*?<\/title>/, '')
    .replace(/<\/svg>\s*$/, '')
    .replace(/fill="currentColor"/g, `fill="${markFill}"`)
    .replace(/stroke="currentColor"/g, `stroke="${wordStroke}"`);
const LOCKUP_BODY = lockupBody(LIME, SNOW);

const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
const svg = (w, h, body) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><rect width="${w}" height="${h}" fill="${INK}"/>${body}</svg>`;
const lockup = (x, y, height) => `<g transform="translate(${x} ${y}) scale(${height / 40})">${LOCKUP_BODY}</g>`;
const mark = (x, y, size) => `<g transform="translate(${x} ${y}) scale(${size / 64})"><path fill="${LIME}" d="${MARK}"/></g>`;
const text = (x, y, size, attrs, rows, lineHeight = size * 1.4) =>
  [rows]
    .flat()
    .map((r, i) => `<text x="${x}" y="${y + i * lineHeight}" font-size="${size}" xml:space="preserve" ${attrs}>${esc(r)}</text>`)
    .join('');
const sans = (fill, weight = 400, extra = '') => `font-family="${SANS}" font-weight="${weight}" fill="${fill}" ${extra}`;
const mono = (fill, weight = 400, extra = '') => `font-family="${MONO}" font-weight="${weight}" fill="${fill}" ${extra}`;
const eyebrow = (x, y, label, size = 18) => text(x, y, size, mono(LIME, 700, `letter-spacing="${size * 0.14}"`), label.toUpperCase());

/** Greedy wrap by character count; Helvetica averages about 0.5 em per character. */
const wrap = (s, max) =>
  s.split(' ').reduce((rows, word) => {
    const last = rows[rows.length - 1];
    if (last && (last + ' ' + word).length <= max) rows[rows.length - 1] = `${last} ${word}`;
    else rows.push(word);
    return rows;
  }, []);

/** Square: the mark centred on Ink at 62% of the side, inside a circle crop. */
const square = (size) => svg(size, size, mark(size * 0.19, size * 0.19, size * 0.62));

// ---------- Banners ----------

// X header: the avatar covers the lower left and phones crop top and bottom,
// so everything sits right of x 520 and between y 80 and 420.
const xHeader = svg(1500, 500, `
  ${lockup(560, 84, 56)}
  ${text(564, 222, 54, sans(SNOW, 700, 'letter-spacing="-1.3"'), ['Run browser agents', 'in fewer model turns.'], 62)}
  ${text(566, 340, 26, sans(MIST), 'A local browser layer for AI agents.')}
  ${text(566, 392, 22, mono(MIST), 'okyra.sthlabs.net')}
  ${mark(1170, 150, 220)}`);

// LinkedIn company page cover: the logo overlaps the lower left.
const linkedinCompany = svg(1128, 191, `
  ${lockup(360, 44, 40)}
  ${text(362, 128, 26, sans(SNOW, 700, 'letter-spacing="-0.4"'), 'Run browser agents in fewer model turns.')}
  ${text(362, 160, 16, mono(MIST), 'okyra.sthlabs.net')}`);

// LinkedIn personal profile cover: the photo overlaps the lower left third.
const linkedinProfile = svg(1584, 396, `
  ${lockup(600, 92, 56)}
  ${text(604, 222, 44, sans(SNOW, 700, 'letter-spacing="-1"'), 'Run browser agents in fewer model turns.')}
  ${text(606, 274, 24, sans(MIST), 'A local browser layer for AI agents.')}
  ${text(606, 320, 20, mono(MIST), 'okyra.sthlabs.net')}`);

// Email header, 600 wide at 1x and 2x: lockup alone, centred.
const email = (scale) =>
  svg(600 * scale, 120 * scale, `<g transform="scale(${scale})">${lockup((600 - 164) / 2, 40, 40)}</g>`);

// GitHub social preview for stavthal/okyra-benchmarks (1280x640, 40 px safe border).
// Text from that repo's README; the competitor's name stays out of the headline.
const github = svg(1280, 640, `
  ${lockup(96, 84, 48)}
  ${eyebrow(100, 214, 'Benchmark', 20)}
  ${text(96, 290, 68, sans(SNOW, 700, 'letter-spacing="-1.7"'), 'okyra agent benchmark')}
  ${text(98, 356, 28, sans(MIST), ['Raw results, method and harness.', '6 browser tasks, 5 runs each,', 'Claude Opus 5.5 in Claude Code.'], 40)}
  ${text(100, 560, 22, mono(MIST), 'github.com/stavthal/okyra-benchmarks')}
  ${mark(900, 196, 290)}`);

// GitHub social preview for stavthal/okyra (1280x640, 40 px safe border).
// Text from the README's first line; no numbers, so no footnote is needed.
const githubOkyra = svg(1280, 640, `
  ${lockup(96, 84, 48)}
  ${eyebrow(100, 214, 'Rust · CDP · MCP', 20)}
  ${text(96, 290, 68, sans(SNOW, 700, 'letter-spacing="-1.7"'), ['Browser control', 'for AI agents'], 80)}
  ${text(98, 436, 28, sans(MIST), ['One call runs a whole plan.', 'Compact snapshots, a persistent daemon.'], 40)}
  ${text(100, 560, 22, mono(MIST), 'github.com/stavthal/okyra')}
  ${mark(900, 196, 290)}`);

// README logo, one per colour scheme (brand.md: Lime on Ink, Moss on Paper).
// Transparent, so the page background shows through.
const readmeLogo = (markFill, wordStroke) =>
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="-2 -2 168 44" width="252" height="66" role="img" aria-label="okyra"><title>okyra</title>${lockupBody(markFill, wordStroke)}</svg>\n`;
writeFileSync(here('readme-logo-dark.svg'), readmeLogo(LIME, SNOW));
writeFileSync(here('readme-logo-light.svg'), readmeLogo(MOSS, INK));

// ---------- Product Hunt gallery, 1270x760, real page content ----------

const galleryFrame = (body) => svg(1270, 760, `${lockup(72, 56, 40)}${text(1198, 84, 18, mono(MIST, 400, 'text-anchor="end"'), 'okyra.sthlabs.net')}${body}`);

// 1. Hero: src/data/content.ts hero, src/components/home/HeroDemo.astro.
const heroTerminal = (x, y) => {
  const rows = [
    [MIST, '$ cat login.json'],
    [SNOW, '{ "steps": ['],
    [SNOW, '  { "action": "goto", "url": "https://acme.test/login" },'],
    [SNOW, '  { "action": "type", "target": "#email", "text": "ana@acme.test" },'],
    [SNOW, '  { "action": "type", "target": "#pass", "text": "••••••" },'],
    [SNOW, '  { "action": "click", "target": "button[type=submit]" },'],
    [SNOW, '  { "action": "text", "target": ".balance", "name": "balance" }'],
    [SNOW, '] }'],
    [MIST, '$ okyra run login.json'],
    [LIME, '{'],
    [LIME, '  "ok": true,'],
    [LIME, '  "steps_run": 5,'],
    [LIME, '  "results": { "balance": "€1,240.00" },'],
    [LIME, '  "last": "€1,240.00"'],
    [LIME, '}'],
  ];
  const w = 600;
  const h = 56 + rows.length * 22 + 28 + 56;
  return `<g transform="translate(${x} ${y})">
    <rect width="${w}" height="${h}" rx="16" fill="${INK2}" stroke="${INK3}" stroke-width="2"/>
    <line x1="0" y1="46" x2="${w}" y2="46" stroke="${INK3}" stroke-width="2"/>
    <line x1="0" y1="${h - 52}" x2="${w}" y2="${h - 52}" stroke="${INK3}" stroke-width="2"/>
    <circle cx="24" cy="23" r="6" fill="${INK3}"/><circle cx="44" cy="23" r="6" fill="${INK3}"/><circle cx="64" cy="23" r="6" fill="${INK3}"/>
    ${text(86, 28, 14, mono(MIST), 'one model turn')}
    ${rows.map(([fill, t], i) => text(22, 80 + i * 22, 12.5, mono(fill), t)).join('')}
    ${text(22, h - 21, 14, sans(MIST), 'Five steps, one call, one result. Example plan; the output has the shape okyra prints.')}
  </g>`;
};
const gallery1 = galleryFrame(`
  ${eyebrow(76, 232, 'Browser layer for AI agents')}
  ${text(72, 304, 54, sans(SNOW, 700, 'letter-spacing="-1.3"'), ['Run browser', 'agents in fewer', 'model turns.'], 62)}
  ${text(74, 496, 22, sans(MIST), wrap('okyra is a local browser layer for AI agents. One call runs a whole plan, page snapshots stay small, and the browser session stays open between calls.', 40), 32)}
  ${heroTerminal(598, 150)}`);

// 2. How it works: src/data/content.ts how (step bodies cut to their first sentences).
const steps = [
  ['Cuts model turns', 'Plans in one call', 'Send goto, type, click, wait and extract as one list of steps. okyra runs them and returns one result.'],
  ['Cuts tokens', 'Compact snapshots', 'An outline of the page built from landmarks, headings, widgets and text, with refs like @e14 that work as click and type targets.'],
  ['Cuts process start', 'Persistent daemon', 'The first call starts a daemon that holds the Chrome DevTools Protocol session and keeps the browser and named pages open.'],
  ['Cuts waiting', 'Settle events', 'After a load, click, type or key press, okyra waits until requests finish and the page stops changing, then says so.'],
];
const stepCard = ([cost, title, body], i) => {
  const x = 72 + i * 286;
  return `<g transform="translate(${x} 316)">
    <rect width="268" height="290" rx="16" fill="${INK2}" stroke="${INK3}" stroke-width="2"/>
    ${text(22, 40, 13, mono(LIME, 700, 'letter-spacing="1.6"'), cost.toUpperCase())}
    ${text(22, 82, 25, sans(SNOW, 700, 'letter-spacing="-0.4"'), title)}
    ${text(22, 124, 17, sans(MIST), wrap(body, 27), 25)}
  </g>`;
};
const gallery2 = galleryFrame(`
  ${eyebrow(76, 160, 'How it works')}
  ${text(72, 216, 44, sans(SNOW, 700, 'letter-spacing="-1"'), ['Four costs an agent pays on every page.', 'okyra cuts each one.'], 52)}
  ${steps.map(stepCard).join('')}
  ${text(72, 664, 16, mono(MIST), ['agent ──MCP──> okyra mcp ─┐', 'shell ──────> okyra ... ──┴─socket─> okyra daemon ──CDP──> Chromium'], 24)}`);

// 3. Measured: src/components/home/Comparison.astro rows and claim line,
// footnote 1 and the Vercel notice from src/data/savings.ts.
const NOTE_BENCH =
  '1. Our benchmark, run 2026-10-13: six browser tasks, 5 runs per tool per task, medians reported. Claude Opus 5.5 (claude-opus-5-5) in Claude Code, costs at list price as Claude Code reports them. okyra build of 2026-10-13 through its MCP server; Vercel agent-browser 0.39.0 (latest release on that date) through its CLI with its bundled core skill. Same browser for both, both warm. okyra was tuned after seeing two of the six tasks. Method, limits, raw results and scripts: okyra.sthlabs.net/benchmark/ and github.com/stavthal/okyra-benchmarks.';
const VERCEL_NOTICE =
  'agent-browser is a product of Vercel Inc. okyra and STH Labs are not affiliated with or endorsed by Vercel. Vercel, the Vercel design, Next.js and related marks, designs and logos are trademarks or registered trademarks of Vercel, Inc. or its affiliates in the US and other countries.';
const rows = [
  ['Model turns per task', '3.3', '6.0', '44% fewer'],
  ['Model cost per task (USD)', '$0.059', '$0.114', '$0.054 less, 48% less'],
  ['Correct answers', '29 of 30', '30 of 30', ''],
];
const cols = [96, 640, 860, 1174];
const table = `<g transform="translate(0 238)">
  <rect x="72" width="1126" height="250" rx="16" fill="${INK2}" stroke="${INK3}" stroke-width="2"/>
  ${text(cols[0], 44, 16, sans(MIST), 'Average of six task medians')}
  ${text(cols[1], 44, 17, sans(LIME, 700, 'text-anchor="end"'), 'okyra¹')}
  ${text(cols[2], 44, 16, sans(MIST, 400, 'text-anchor="end"'), 'agent-browser 0.39.0 CLI¹')}
  ${text(cols[3], 44, 16, sans(MIST, 400, 'text-anchor="end"'), 'Difference')}
  ${rows
    .map(([m, o, a, d], i) => {
      const y = 112 + i * 56;
      return `<line x1="74" y1="${y - 38}" x2="1196" y2="${y - 38}" stroke="${INK3}" stroke-width="2"/>
      ${text(cols[0], y, 22, sans(SNOW, 500), m)}
      ${text(cols[1], y, 26, sans(LIME, 700, 'text-anchor="end"'), o)}
      ${text(cols[2], y, 22, sans(MIST, 400, 'text-anchor="end"'), a)}
      ${text(cols[3], y, 22, sans(SNOW, 400, 'text-anchor="end"'), d)}`;
    })
    .join('')}
</g>`;
const gallery3 = galleryFrame(`
  ${eyebrow(76, 150, 'Measured')}
  ${text(72, 208, 46, sans(SNOW, 700, 'letter-spacing="-1.1"'), 'Same tasks, same browser, fewer turns.')}
  ${table}
  ${text(74, 530, 17, sans(SNOW), wrap('In our tests, model cost per task was 48% lower than with agent-browser on average (26% to 58% depending on the task; 31% when every run, including cold cache runs, is averaged).¹ okyra\'s one miss was a run in which the test site returned an error page.', 128), 25)}
  ${text(74, 600, 12.5, sans(MIST), wrap(NOTE_BENCH, 180), 18)}
  ${text(74, 686, 12.5, sans(MIST), wrap(VERCEL_NOTICE, 180), 18)}`);

// ---------- Write ----------

const out = {
  'avatar-400.png': square(400),
  'producthunt-thumbnail-240.png': square(240),
  'email-header-600x120.png': email(1),
  'email-header-1200x240@2x.png': email(2),
  'linkedin-company-banner-1128x191.png': linkedinCompany,
  'linkedin-profile-banner-1584x396.png': linkedinProfile,
  'x-header-1500x500.png': xHeader,
  'github-social-preview-1280x640.png': github,
  'github-social-preview-okyra-1280x640.png': githubOkyra,
  'producthunt-gallery-1-1270x760.png': gallery1,
  'producthunt-gallery-2-1270x760.png': gallery2,
  'producthunt-gallery-3-1270x760.png': gallery3,
};
for (const [name, s] of Object.entries(out)) {
  // Opaque and lossless: flatten on Ink, zlib level 9, no palette quantising.
  const buf = await sharp(Buffer.from(s))
    .flatten({ background: INK })
    .removeAlpha()
    .png({ compressionLevel: 9, adaptiveFiltering: true, palette: false })
    .toBuffer();
  writeFileSync(here(name), buf);
}
console.log(`Wrote ${Object.keys(out).length} files to brand/exports/`);
