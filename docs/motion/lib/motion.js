// Motion helpers for okyra scenes, adapted from the akova-motion toolkit lib. Classic script: <script src="../lib/motion.js"></script> exposes window.M.
// Everything here is a pure function of its inputs (no clocks, no unseeded randomness).
(function () {
  const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x));
  const lerp = (a, b, p) => a + (b - a) * p;
  // 0..1 progress of t within [a, b]
  const phase = (t, a, b) => clamp((t - a) / (b - a));

  const ease = {
    outCubic: (x) => 1 - Math.pow(1 - clamp(x), 3),
    inCubic: (x) => Math.pow(clamp(x), 3),
    inOutCubic: (x) => { x = clamp(x); return x < 0.5 ? 4 * x * x * x : 1 - Math.pow(-2 * x + 2, 3) / 2; },
    outExpo: (x) => { x = clamp(x); return x === 1 ? 1 : 1 - Math.pow(2, -10 * x); },
    inExpo: (x) => { x = clamp(x); return x === 0 ? 0 : Math.pow(2, 10 * x - 10); },
    inOutExpo: (x) => {
      x = clamp(x);
      if (x === 0 || x === 1) return x;
      return x < 0.5 ? Math.pow(2, 20 * x - 10) / 2 : (2 - Math.pow(2, -20 * x + 10)) / 2;
    },
    outBack: (x, s = 1.70158) => { x = clamp(x); const c = s + 1; return 1 + c * Math.pow(x - 1, 3) + s * Math.pow(x - 1, 2); },
    inBack: (x, s = 1.70158) => { x = clamp(x); return (s + 1) * x * x * x - s * x * x; },
  };

  // Damped spring from 0 to 1 with overshoot. k: damping, w: angular frequency.
  const spring = (p, k = 7, w = 11) => { p = clamp(p); return p >= 1 ? 1 : 1 - Math.exp(-k * p) * Math.cos(w * p); };

  // Tween helper: eased progress of t in [a, a+d].
  const tw = (t, a, d, fn = ease.outCubic) => fn(phase(t, a, a + d));

  // Seeded hash randomness.
  const rnd = (n) => { const s = Math.sin(n * 127.1 + 311.7) * 43758.5453; return s - Math.floor(s); };
  const rndRange = (n, a, b) => a + (b - a) * rnd(n);
  // Smooth 1D value noise in [-1, 1].
  const noise = (x, seed = 0) => {
    const i = Math.floor(x), f = x - i;
    const u = f * f * (3 - 2 * f);
    return lerp(rnd(i + seed * 57.3), rnd(i + 1 + seed * 57.3), u) * 2 - 1;
  };
  const fbm = (x, seed = 0) => noise(x, seed) * 0.6 + noise(x * 2.1, seed + 3) * 0.3 + noise(x * 4.3, seed + 7) * 0.1;

  // ---- Colors: okyra brand tokens (kyma/brand/brand.md, direction O) as rgb triples ----
  const C = {
    ink: [14, 16, 19],
    ink2: [22, 25, 30],
    ink3: [31, 35, 41],
    paper: [250, 250, 247],
    snow: [242, 242, 238],
    graphite: [91, 97, 107],
    mist: [154, 160, 168],
    lime: [197, 241, 53],
    white: [255, 255, 255],
    black: [0, 0, 0],
  };
  const rgba = (c, a = 1) => `rgba(${c[0]},${c[1]},${c[2]},${a})`;
  const mixc = (c1, c2, p) => [lerp(c1[0], c2[0], p), lerp(c1[1], c2[1], p), lerp(c1[2], c2[2], p)];

  // ---- Canvas ----
  function setupCanvas(canvas) {
    const W = window.innerWidth, H = window.innerHeight;
    canvas.width = W; canvas.height = H;
    canvas.style.width = W + 'px'; canvas.style.height = H + 'px';
    return canvas.getContext('2d');
  }

  function roundRect(ctx, x, y, w, h, r) {
    r = Math.min(r, w / 2, h / 2);
    ctx.beginPath();
    ctx.moveTo(x + r, y);
    ctx.arcTo(x + w, y, x + w, y + h, r);
    ctx.arcTo(x + w, y + h, x, y + h, r);
    ctx.arcTo(x, y + h, x, y, r);
    ctx.arcTo(x, y, x + w, y, r);
    ctx.closePath();
  }

  // Stroke the first p (0..1) of a polyline, by length.
  function strokePartial(ctx, pts, p) {
    if (p <= 0) return;
    let total = 0;
    const seg = [];
    for (let i = 1; i < pts.length; i++) {
      const l = Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]);
      seg.push(l); total += l;
    }
    let left = total * clamp(p);
    ctx.beginPath();
    ctx.moveTo(pts[0][0], pts[0][1]);
    for (let i = 1; i < pts.length && left > 0; i++) {
      const f = Math.min(1, left / seg[i - 1]);
      ctx.lineTo(lerp(pts[i - 1][0], pts[i][0], f), lerp(pts[i - 1][1], pts[i][1], f));
      left -= seg[i - 1];
    }
    ctx.stroke();
  }

  // Motion blur by drawing earlier copies of a pure-function-of-t element.
  // draw(tt, alpha) must render the element as it looks at time tt.
  function trails(t, n, dt, draw) {
    for (let i = n; i >= 1; i--) draw(t - i * dt, 0.28 * (1 - i / (n + 1)));
    draw(t, 1);
  }

  // Camera: apply the same transform to a 2D context around the viewport center.
  function applyCam(ctx, cam, W, H) {
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.translate(W / 2, H / 2);
    ctx.scale(cam.s, cam.s);
    ctx.rotate(cam.r);
    ctx.translate(-W / 2 + cam.x, -H / 2 + cam.y);
  }
  const camCss = (cam) => `scale(${cam.s}) rotate(${cam.r}rad) translate(${cam.x}px, ${cam.y}px)`;

  // ---- Text ----
  // System stack from the brand sheet: system-ui resolves to the platform UI font.
  const SANS = 'system-ui, sans-serif';
  const MONO = 'Menlo, monospace';
  const font = (weight, size, fam = SANS) => `${weight} ${size}px ${fam}`;
  function setFont(ctx, weight, size, tracking = -0.035, fam = SANS) {
    ctx.font = font(weight, size, fam);
    ctx.letterSpacing = `${tracking * size}px`;
  }

  // Lay out text into centered lines. '\n' forces a break. Words wrap at maxW.
  // Shrinks the size only when a single word would not fit.
  function layoutText(ctx, text, o) {
    const weight = o.weight || 800, tracking = o.tracking ?? -0.035, lhK = o.lh || 1.02;
    let size = o.size;
    const measure = (s, sz) => { setFont(ctx, weight, sz, tracking); return ctx.measureText(s).width; };
    const words = text.replace(/\n/g, ' ').split(/\s+/);
    for (const w of words) {
      const ww = measure(w, size);
      if (ww > o.maxW) size = Math.max(o.minSize || 64, size * o.maxW / ww);
    }
    setFont(ctx, weight, size, tracking);
    // The UI font's space is ~0.18em once tracking is tight; display type needs a wider gap.
    const space = size * (o.wordGap ?? 0.33);
    const lines = [];
    let wi = 0;
    for (const hard of text.split('\n')) {
      let cur = [], curW = 0;
      for (const w of hard.split(/\s+/).filter(Boolean)) {
        const ww = ctx.measureText(w).width;
        const nw = cur.length ? curW + space + ww : ww;
        if (cur.length && nw > o.maxW) { lines.push({ words: cur, width: curW }); cur = []; curW = 0; }
        cur.push({ text: w, w: ww, i: wi++, x: cur.length ? curW + space : 0 });
        curW = cur.length > 1 ? curW + space + ww : ww;
      }
      if (cur.length) lines.push({ words: cur, width: curW });
    }
    const lh = size * lhK;
    const height = lines.length * lh;
    lines.forEach((l, li) => {
      l.y = -height / 2 + lh * li + lh * 0.78; // baseline relative to block center
      l.words.forEach((w) => { w.x0 = -l.width / 2 + w.x; w.y = l.y; });
    });
    return { size, weight, tracking, lines, lh, height, words: lines.flatMap((l) => l.words) };
  }

  // Per word masked reveal: rise from below a clip, blur to sharp, spring scale.
  // style(word) -> { color, alpha, dx, dy, scale, blur, reveal (0..1), clip (bool) }
  function drawWords(ctx, L, cx, cy, style) {
    for (const w of L.words) {
      const s = style(w);
      if (!s || (s.alpha ?? 1) <= 0.002) continue;
      const rev = s.reveal ?? 1;
      if (rev <= 0) continue;
      ctx.save();
      const x = cx + w.x0 + (s.dx || 0), y = cy + w.y + (s.dy || 0);
      if (s.clip !== false && rev < 1) {
        ctx.beginPath();
        ctx.rect(x - L.size * 0.3, y - L.size * 0.98, w.w + L.size * 0.6, L.size * 1.26);
        ctx.clip();
      }
      const rise = (1 - rev) * L.size * 1.05;
      const sc = s.scale ?? 1;
      ctx.translate(x + w.w / 2, y + rise - L.size * 0.35);
      ctx.scale(sc, sc);
      if (s.rot) ctx.rotate(s.rot);
      ctx.translate(-w.w / 2, L.size * 0.35);
      const blur = (s.blur || 0) + (1 - rev) * L.size * 0.08;
      if (blur > 0.3) ctx.filter = `blur(${blur.toFixed(1)}px)`;
      ctx.globalAlpha = clamp(s.alpha ?? 1);
      setFont(ctx, L.weight, L.size, L.tracking);
      ctx.fillStyle = s.color || '#fff';
      if (s.chars) s.chars(ctx, w); else ctx.fillText(w.text, 0, 0);
      ctx.restore();
    }
  }

  // Standard kinetic entrance for word i: returns {reveal, scale, blur}
  function wordIn(t, start, i, stagger = 0.08, dur = 0.55) {
    const p = phase(t, start + i * stagger, start + i * stagger + dur);
    return { reveal: ease.outExpo(p), scale: lerp(0.86, 1, spring(p, 6, 10)), p };
  }

  // Seeded film grain tiles.
  function grainTiles(n = 6, size = 256) {
    const tiles = [];
    for (let k = 0; k < n; k++) {
      const c = document.createElement('canvas');
      c.width = c.height = size;
      const g = c.getContext('2d');
      const img = g.createImageData(size, size);
      for (let i = 0; i < size * size; i++) {
        const v = rnd(i * 0.731 + k * 1013.7) * 255;
        img.data[i * 4] = img.data[i * 4 + 1] = img.data[i * 4 + 2] = v;
        img.data[i * 4 + 3] = 255;
      }
      g.putImageData(img, 0, 0);
      tiles.push(c);
    }
    return tiles;
  }

  // ---- Loops (everything periodic, for seamless looping pieces) ----
  const TAU = Math.PI * 2;
  // Positive modulo: time inside a cycle of length P.
  const wrap = (t, P) => ((t % P) + P) % P;
  // Periodic smooth noise in about [-1, 1]. p is in cycles (period 1). base scales the
  // frequency by an integer so the result stays periodic.
  const loopNoise = (p, seed = 0, base = 1, oct = 4) => {
    let s = 0, n = 0;
    for (let k = 1; k <= oct; k++) {
      const a = 1 / k;
      s += a * Math.sin(TAU * (base * k) * p + rnd(seed * 13.7 + k) * TAU);
      n += a;
    }
    return (s / n) * 1.6;
  };
  // Smooth envelope: 0 before a, rises to 1 at b, holds, falls to 0 at d (from c).
  const bump = (t, a, b, c, d, fn = ease.inOutCubic) => fn(phase(t, a, b)) * (1 - fn(phase(t, c, d)));

  // Layered glowing stroke along a polyline (halo, glow, core, white hot centre).
  function glowStroke(ctx, pts, col, w, a) {
    ctx.lineJoin = 'round'; ctx.lineCap = 'round';
    const path = () => { ctx.beginPath(); pts.forEach((p, i) => (i ? ctx.lineTo(p[0], p[1]) : ctx.moveTo(p[0], p[1]))); };
    path(); ctx.strokeStyle = rgba(col, 0.1 * a); ctx.lineWidth = w * 6; ctx.stroke();
    path(); ctx.strokeStyle = rgba(col, 0.3 * a); ctx.lineWidth = w * 2.4; ctx.stroke();
    path(); ctx.strokeStyle = rgba(col, 0.95 * a); ctx.lineWidth = w; ctx.stroke();
    path(); ctx.strokeStyle = `rgba(255,255,255,${0.7 * a})`; ctx.lineWidth = w * 0.35; ctx.stroke();
  }

  // Sample the filled pixels of something drawn by paint(ctx) into a w x h box.
  // Returns points [x, y] relative to the box centre, on a grid of step px.
  function samplePoints(w, h, step, paint) {
    const c = document.createElement('canvas');
    c.width = Math.ceil(w); c.height = Math.ceil(h);
    const g = c.getContext('2d');
    paint(g);
    const d = g.getImageData(0, 0, c.width, c.height).data;
    const pts = [];
    for (let y = step / 2; y < c.height; y += step) for (let x = step / 2; x < c.width; x += step) {
      if (d[(Math.floor(y) * c.width + Math.floor(x)) * 4 + 3] > 110) pts.push([x - w / 2, y - h / 2]);
    }
    return pts;
  }

  // Smooth Catmull-Rom curve through pts ([x, y] arrays). Returns a denser polyline.
  function spline(pts, steps = 8, closed = false) {
    const n = pts.length, out = [];
    const at = (i) => closed ? pts[(i + n) % n] : pts[Math.max(0, Math.min(n - 1, i))];
    const last = closed ? n : n - 1;
    for (let i = 0; i < last; i++) {
      const p0 = at(i - 1), p1 = at(i), p2 = at(i + 1), p3 = at(i + 2);
      for (let s = 0; s < steps; s++) {
        const q = s / steps, q2 = q * q, q3 = q2 * q;
        const f = (a, b, c, d) => 0.5 * (2 * b + (c - a) * q + (2 * a - 5 * b + 4 * c - d) * q2 + (3 * b - a - 3 * c + d) * q3);
        out.push([f(p0[0], p1[0], p2[0], p3[0]), f(p0[1], p1[1], p2[1], p3[1])]);
      }
    }
    if (!closed) out.push(pts[n - 1]);
    return out;
  }

  // Left aligned paragraph flow. items: [{ text, weight? }]. Adds x, y (baseline from the
  // block top), w and line to each item. Words wrap at o.maxW.
  function flowLayout(ctx, items, o) {
    const size = o.size, lh = size * (o.lh || 1.25), gap = size * (o.wordGap ?? 0.3);
    let x = 0, line = 0;
    const out = items.map((it) => {
      setFont(ctx, it.weight || o.weight || 600, size, o.tracking ?? -0.02);
      const w = ctx.measureText(it.text).width;
      if (x > 0 && x + w > o.maxW) { x = 0; line++; }
      const r = Object.assign({}, it, { x, y: line * lh + size * 0.95, w, line });
      x += w + gap;
      return r;
    });
    return { items: out, lines: line + 1, lh, height: (line + 1) * lh, size };
  }

  window.M = {
    clamp, lerp, phase, ease, spring, tw, rnd, rndRange, noise, fbm,
    C, rgba, mixc, setupCanvas, roundRect, strokePartial, trails, applyCam, camCss,
    SANS, MONO, font, setFont, layoutText, drawWords, wordIn, grainTiles,
    TAU, wrap, loopNoise, bump, glowStroke, samplePoints, spline, flowLayout,
  };
})();
