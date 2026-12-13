#!/usr/bin/env node
// Deterministic HTML to MP4 renderer for okyra scenes, copied from the akova-motion toolkit.
// Imports Playwright from the toolkit; OKYRA_MOTION_CHROME overrides the browser binary
// when the toolkit's pinned Chromium build is not installed.
// Usage:
//   node motion/render.mjs scenes/launch.html out/launch.mp4 [--fps 30] [--size 1920x1080]
//   node motion/render.mjs scenes/launch.html --stills out/launch   (PNGs at 0%, 50%, 100% - check these BEFORE a full render)
//
// Scene contract (the scene HTML MUST define):
//   window.DURATION  -> number, seconds
//   window.seek(t)   -> draws the exact frame for time t (seconds). Pure function of t.
import { chromium } from '/Users/stavrosthalassinos/.claude/akova-motion/node_modules/playwright/index.mjs';
import { spawn } from 'node:child_process';
import { resolve } from 'node:path';
import { mkdirSync } from 'node:fs';
import { dirname } from 'node:path';

const args = process.argv.slice(2);
const scene = args[0];
if (!scene) {
  console.error('usage: render.mjs <scene.html> <out.mp4> [--fps N] [--size WxH] | --stills <prefix>');
  process.exit(1);
}
const flag = (name, def) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : def;
};
const fps = Number(flag('--fps', 30));
const [W, H] = flag('--size', '1920x1080').split('x').map(Number);
const stillsPrefix = flag('--stills', null);
const out = stillsPrefix ? null : args[1];

const exe = process.env.OKYRA_MOTION_CHROME;
const browser = await chromium.launch(exe ? { executablePath: exe } : {});
const page = await browser.newPage({ viewport: { width: W, height: H }, deviceScaleFactor: 1 });
await page.goto('file://' + resolve(scene));
await page.evaluate(() => document.fonts && document.fonts.ready);

const hasContract = await page.evaluate(
  () => typeof window.seek === 'function' && typeof window.DURATION === 'number'
);
if (!hasContract) {
  console.error('Scene must define window.seek(t) and window.DURATION (seconds).');
  await browser.close();
  process.exit(2);
}
const duration = await page.evaluate(() => window.DURATION);

if (stillsPrefix) {
  mkdirSync(dirname(resolve(stillsPrefix)), { recursive: true });
  for (const [label, frac] of [['start', 0], ['mid', 0.5], ['end', 0.999]]) {
    await page.evaluate((t) => window.seek(t), duration * frac);
    await page.screenshot({ path: `${stillsPrefix}-${label}.png` });
  }
  console.log(`wrote ${stillsPrefix}-{start,mid,end}.png  (duration ${duration}s)`);
  await browser.close();
  process.exit(0);
}

mkdirSync(dirname(resolve(out)), { recursive: true });
const total = Math.round(duration * fps);
const ff = spawn(
  'ffmpeg',
  [
    '-y', '-loglevel', 'error',
    '-f', 'image2pipe', '-framerate', String(fps), '-i', '-',
    '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-crf', '16', '-preset', 'medium',
    '-movflags', '+faststart',
    out,
  ],
  { stdio: ['pipe', 'inherit', 'inherit'] }
);

for (let f = 0; f < total; f++) {
  await page.evaluate((t) => window.seek(t), f / fps);
  const png = await page.screenshot({ type: 'png' });
  if (!ff.stdin.write(png)) await new Promise((r) => ff.stdin.once('drain', r));
  if (f % fps === 0) process.stdout.write(`\r${f}/${total} frames`);
}
ff.stdin.end();
await new Promise((r) => ff.on('close', r));
await browser.close();
console.log(`\nwrote ${out}  (${total} frames @ ${fps}fps, ${W}x${H})`);
