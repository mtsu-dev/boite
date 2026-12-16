import { markFeature } from '@boite/contracts';
import { mix, paint as css, rng, sheet as surface } from '../drawing';

markFeature('boite-feature:draft-backdrop');

/** @type {import('../drawing').SceneFactory} */
const neon = ({ w, h, paper, ink, accent, dark, phone }) => {
  // All drafting is done on a two-pixel grid. Depth offsets use screen pixels.
  const W = w / 2,
    H = h / 2,
    track = phone ? 289 : 340,
    pad = 16;
  const { sin, sqrt, abs, min, max, round, floor, PI } = Math;
  const rnd = rng(84621);
  const pick = (n) => floor(rnd() * n);
  const base = (n, d = n) => mix(paper, accent, dark ? n : d);
  const night = dark ? paper : mix(ink, paper, 0.17);
  const light = dark ? ink : paper;
  const steel = (k) => mix(night, accent, dark ? k : k * 0.89);
  const lamp = mix(accent, light, dark ? 0.53 : 0.84),
    neon = mix(accent, light, 0.17);
  const starlight = dark ? lamp : mix(accent, ink, 0.2);
  const edge = steel(0.34),
    shadow = steel(0.035),
    seam = steel(0.13);
  let c;
  function sheet(width, height) {
    const el = surface(width, height);
    c = el.getContext('2d');
    return el;
  }
  function layer(top, depth) {
    const el = sheet(W + pad * 2, H + pad - top);
    c.translate(pad, -top);
    return { el, top, depth };
  }
  function box(x, y, a, b, k, opacity = 1) {
    c.fillStyle = css(k, opacity);
    c.fillRect(round(x), round(y), round(a), round(b));
  }
  function line(x, y, u, v, k, opacity = 1, size = 1) {
    const n = max(abs(round(u) - round(x)), abs(round(v) - round(y)), 1);
    for (let i = 0; i <= n; i++) box(x + ((u - x) * i) / n, y + ((v - y) * i) / n, size, size, k, opacity);
  }
  function glow(x, y, rx, ry, k, opacity) {
    const g = c.createRadialGradient(0, 0, 0, 0, 0, 1);
    g.addColorStop(0, css(k, opacity));
    g.addColorStop(0.36, css(k, opacity * 0.48));
    g.addColorStop(1, css(k, 0));
    c.save();
    c.translate(x, y);
    c.scale(rx, ry);
    c.fillStyle = g;
    c.fillRect(-1, -1, 2, 2);
    c.restore();
  }
  function wash(x, y, a, b, stops) {
    const g = c.createLinearGradient(0, y, 0, y + b);
    for (const [at, k, opacity] of stops) g.addColorStop(at, css(k, opacity));
    c.fillStyle = g;
    c.fillRect(x, y, a, b);
  }
  function disc(x, y, r, k, a = 1) {
    for (let i = -r; i <= r; i++) {
      const n = floor(sqrt(r * r - i * i));
      box(x - n, y + i, n * 2 + 1, 1, k, a);
    }
  }
  function marks(x, y, rows, k, s = 1) {
    rows.forEach((row, j) => {
      for (let i = 0; i < row.length; i++) if (row[i] !== ' ') box(x + i * s, y + j * s, s, s, k);
    });
  }
  const sky = layer(-pad, 0);
  const zenith = base(0.2, 0.3),
    mist = base(0.67, 0.34);
  wash(-pad, -pad, W + 2 * pad, H + 2 * pad, [
    [0, zenith],
    [0.24, base(0.035, 0.075)],
    [0.36, paper],
    [(track - (phone ? 74 : 95) + pad) / (H + 2 * pad), paper],
    [(track - 54 + pad) / (H + 2 * pad), base(0.3, 0.18)],
    [(track - 19 + pad) / (H + 2 * pad), mist],
    [1, base(0.26, 0.26)]
  ]);
  if (!phone) {
    glow(45, 133, 109, 137, accent, dark ? 0.17 : 0.09);
    glow(W - 56, 160, 91, 144, accent, dark ? 0.19 : 0.09);
  }
  const stars = [];
  for (let i = 0; i < W * 0.41; i++) {
    const x = pick(W),
      y = pick(109),
      strength = (0.12 + rnd() * 0.55) * (y < 78 ? 1 : 0.42);
    box(x, y, 1, 1, dark ? lamp : accent, strength);
    if (i % 27 === 0 && y < 80) {
      box(x - 1, y, 3, 1, dark ? lamp : accent, 0.35);
      box(x, y - 2, 1, 5, dark ? lamp : accent, 0.32);
    }
    if (i % 13 === 0) stars.push([x, y, rnd() * 7]);
  }
  function cloud(x, y, length, height, k, a) {
    for (let j = 0; j < length; j += 3) {
      const m = (0.5 + 0.5 * sin(j * 0.16)) * sin((PI * j) / length);
      const rise = 1 + floor(height * (0.45 + m) * (0.32 + rnd() * 0.55));
      box(x + j, y - rise, 4 + pick(14), rise, k, a * 0.38);
      if (rnd() < 0.42) box(x + j - 6, y - rise - 1, 4 + pick(12), 1, k, a);
    }
    box(x + length * 0.16, y + 2, length * 0.84, 1, k, a * 0.67);
  }
  const mx = phone ? 134 : 444,
    my = phone ? 55 : 57,
    R = phone ? 19 : 25;
  glow(mx, my, R * 4.4, R * 3.8, accent, dark ? 0.29 : 0.24);
  glow(mx, my, R * 1.6, R * 1.6, accent, 0.19);
  // A tilted orbital plane crosses the terminator. Draw its far limb first.
  function orbit(front) {
    for (let x = -R * 2.15; x <= R * 2.15; x += 0.5) {
      const y = -x * 0.31 + (front ? 1 : -1) * sqrt(max(0, 1 - (x / (R * 2.15)) ** 2)) * R * 0.29;
      box(mx + x, my + y, 1, 1, front ? lamp : accent, front ? 0.78 : 0.51);
      if (abs(x) < R * 1.82) box(mx + x * 0.94, my + y * 0.94, 1, 1, accent, 0.4);
    }
  }
  orbit(false);
  for (let y = -R; y <= R; y++) {
    const span = floor(sqrt(R * R - y * y));
    const q = (y + R) / (2 * R);
    const lit = dark ? mix(lamp, accent, q) : mix(accent, paper, q * 0.54);
    const eclipse = dark ? base(0.165 + 0.16 * q) : base(0.09 + 0.2 * q);
    const terminator = round(span * (0.51 - 0.28 * q) + y * 0.33);
    box(mx - span, my + y, span * 2 + 1, 1, eclipse);
    box(mx - span, my + y, max(0, min(span * 2 + 1, span + terminator + 1)), 1, lit, 0.94);
    if (y > 0 && y % 3 === 0) box(mx - span, my + y, span * 2 + 1, 1, eclipse, q * 0.55);
    if (y > -R * 0.77 && y < -R * 0.5) box(mx - span, my + y, span + terminator, 1, light, 0.17);
    if (y > 1) {
      const along = floor(sqrt(R * R - (y - 1) ** 2));
      box(mx + span, my + y, max(1, along - span), 1, accent, 0.32);
    }
    if (y < 0) box(mx - span, my + y, 1, 1, light, 0.58);
  }
  orbit(true);
  disc(mx - R - 13, my - 7, 1, lamp);
  glow(mx - R - 13, my - 7, 6, 6, accent, 0.34);
  cloud(mx - R * 2, my + R - 3, R * 2, 4, accent, 0.12);
  cloud(mx + R * 0.33, my + R - 6, R * 2, 3, dark ? night : paper, 0.42);
  cloud(phone ? 1 : 67, phone ? 72 : 62, phone ? 59 : 105, 8, accent, 0.075);
  if (!phone) cloud(219, 42, 70, 4, accent, 0.075);
  for (let i = 0; i < (phone ? 7 : 19); i++) cloud(pick(W + 60) - 60, track - 43 - pick(phone ? 15 : 29), 20 + pick(72), 3 + pick(8), accent, 0.12);
  for (let i = 0; i < (phone ? 3 : 6); i++) glow(pick(W), track - 29, 66, 33, light, dark ? 0.12 : 0.42);

  // The waterfront of tiny buildings disappears into bands of luminous fog.
  const far = layer(track - 119, 2);
  function district(y, step, width, variation, wall, rim, strength) {
    for (let x = -pad; x < W + pad;) {
      const a = step + pick(width),
        top = y - pick(variation) - floor(6 * sin(x * 0.049));
      const split = 1 + pick(max(1, a >> 1));
      if (rnd() < 0.51) box(x + 1, top - 3, a - 2, 4, wall);
      if (rnd() < 0.43) box(x + split, top - 4 - pick(8), 1, 15, wall);
      box(x, top, a, H - top + pad, wall);
      box(x, top, split, H - top + pad, rim, 0.33);
      box(x, top, a, 1, rim, 0.71);
      const rows = 1 + pick(3);
      for (let j = top + 3; j < min(H, track + 57); j += rows + 2) {
        if (rnd() < 0.2) continue;
        for (let i = x + 1; i < x + a - 1; i += 3) {
          if (rnd() < 0.37) box(i, j, 1 + pick(2), rows === 3 ? 2 : 1, light, strength * rnd());
        }
      }
      x += a;
    }
  }
  district(track - 25, 4, 11, 30, base(0.37, 0.45), mist, 0.32);
  wash(-pad, track - 52, W + 2 * pad, 44, [
    [0, mist, 0],
    [0.73, light, dark ? 0.21 : 0.7],
    [1, mist, 0.41]
  ]);
  district(track - 10, 6, 15, 31, mix(steel(0.31), paper, dark ? 0 : 0.39), mist, 0.45);
  const skyline = layer(phone ? track - 136 : 75, 4);
  let plane = skyline;
  function beacon(x, y) {
    (plane.lights ??= []).push([x, y, rnd() * 6]);
    box(x, y, 1, 1, neon, 0.8);
  }
  function aerial(x, y, n, k, lit) {
    const tip = dark ? mix(k, accent, 0.19) : k;
    box(x, y - n, 1, n, tip);
    box(x - 1, y - floor(n * 0.35), 3, floor(n * 0.35), k);
    if (n > 17) {
      box(x - 2, y - n + 7, 5, 1, tip);
      box(x - 1, y - n + 4, 3, 1, tip);
      box(x - 1, y - floor(n * 0.35), 2, 1, accent, 0.64);
    }
    if (lit) beacon(x, y - n);
  }
  function windows(x, y, a, b, dx, dy, p, shine) {
    for (let j = y; j < y + b; j += dy) {
      const run = rnd(),
        row = run < 0.2 ? shine * 0.27 : shine;
      for (let i = x; i < x + a - dx + 2; i += dx) {
        const on = rnd() < p;
        if (!on && run > 0.65) continue;
        box(i, j, dx - 1, dy > 4 ? 2 : 1, on ? (rnd() < 0.7 ? accent : lamp) : night, on ? row * (0.23 + 0.72 * rnd()) : 0.36);
      }
    }
  }
  function spire(x, y, a, type) {
    const body = steel(0.15 + 0.08 * rnd()),
      b = H - y + pad;
    const inset = floor(a * 0.22);
    box(x + inset, y - 6, a - 2 * inset, 8, body);
    aerial(x + inset + 1, y - 6, 9 + pick(15), body, true);
    if (type) {
      aerial(x + a - inset - 2, y - 6, 11, body, false);
      box(x + 2, y - 2, a - 4, 2, edge);
    }
    box(x, y, a, b, body);
    box(x, y, inset, b, night, 0.42);
    box(x + a - 2, y, 2, b, accent, 0.17);
    windows(x + inset + 1, y + 3, a - inset - 2, min(110, b), 3, 4, 0.51, 0.5);
    for (let i = 0; i < 4; i++) {
      const j = y + 8 + i * 14;
      box(x - 1, j, a + 2, 2, steel(0.11));
      box(x, j, a - 2, 1, accent, 0.42);
    }
    if (type) {
      box(x + inset, y, 1, 32, neon, 0.65);
      box(x + inset + 2, y, 1, 24, accent, 0.39);
      box(x + 1, y - 2, a - 2, 1, lamp, 0.76);
      glow(x + a / 2, y, a, 6, accent, 0.23);
    }
  }
  if (phone) {
    spire(36, 250, 14, 1);
    spire(129, 264, 9, 0);
    spire(143, 254, 15, 0);
  } else {
    // Slender, distant hotel towers behind the two main silhouettes.
    for (const [x, y, a] of [
      [61, 129, 15],
      [78, 164, 9],
      [W - 104, 159, 18],
      [W - 121, 195, 11]
    ]) {
      const wall = base(0.085, 0.18);
      box(x, y, a, 290 - y, wall);
      box(x + 2, y - 6, a - 5, 6, wall);
      box(x + 4, y - 23, 1, 18, wall);
      box(x + a - 3, y + 1, 2, 81, accent, 0.11);
      windows(x + 1, y + 4, a - 2, 86, 3, 4, 0.32, 0.21);
      box(x, y, a, 1, accent, 0.23);
      box(x + 4, y - 23, 1, 1, accent, 0.46);
    }
    spire(78, 229, 27, 0);
    spire(119, 265, 23, 1);
    spire(147, 278, 14, 0);
    spire(192, 293, 12, 1);
    spire(362, 284, 16, 0);
    spire(413, 269, 23, 1);
    spire(443, 280, 14, 0);
    spire(471, 235, 24, 0);
  }
  wash(-pad, track - 88, W + 2 * pad, 80, [
    [0, mist, 0],
    [0.8, accent, 0.21],
    [1, mist, 0.32]
  ]);
  district(track + 12, 9, 20, 37, steel(0.115), edge, 0.51);
  wash(-pad, track - 16, W + 2 * pad, 82, [
    [0, night, 0],
    [0.72, night, 0.68],
    [1, night, 1]
  ]);
  if (phone) box(-pad, track + 66, W + 2 * pad, H - track, night);

  // Cantilevered service decks, finned facades and the high observatory.
  const towers = layer(-pad, 7);
  plane = towers;
  function rail(x, y, a, k = seam) {
    box(x, y, a, 1, k);
    for (let i = 0; i < a; i += 5) box(x + i, y, 1, 5, k);
  }
  function block(x, y, a, b, face = steel(0.09), lit = 0.58) {
    const side = max(3, floor(a * 0.29)),
      left = x < W / 2;
    const fx = left ? x + side : x,
      sx = left ? x : x + a - side;
    box(x, y, a, b, face);
    box(sx, y, side, b, shadow, 0.79);
    box(fx + (left ? 0 : a - side - 1), y, 1, b, edge, 0.49);
    box(x, y, a, 1, edge, 0.64);
    if (a > 14) {
      windows(fx + 2, y + 3, a - side - 3, b - 4, 4, 5, 0.54, lit);
      windows(sx + 1, y + 4, side - 1, b - 5, 3, 5, 0.28, lit * 0.65);
    }
    for (let j = y + 10; j < y + b; j += 15) {
      box(x, j, a, 2, shadow, 0.7);
      box(fx + 1, j + 1, a - side - 2, 1, edge, 0.21);
    }
  }
  function ledge(x, y, a) {
    box(x, y, a, 5, night);
    box(x, y, a, 1, edge);
    box(x + 2, y + 1, a - 4, 1, seam);
    box(x + 3, y + 3, a - 6, 1, accent, 0.38);
    for (let i = 4; i < a - 3; i += 8) box(x + i, y + 2, 2, 3, night);
  }
  function ducts(x, y, n) {
    for (let i = 0; i < n; i++) {
      box(x + i * 5, y, 3, 21, night);
      box(x + i * 5, y, 1, 21, edge, 0.69);
      box(x + i * 5, y + 5, 3, 1, edge, 0.62);
    }
  }
  function junction(x, y, a) {
    box(x, y, a, 8, shadow);
    box(x, y, a, 1, edge, 0.74);
    for (let j = 2; j <= 6; j += 2) box(x + 1, y + j, a - 2, 1, seam);
    box(x + a - 3, y + 2, 1, 1, neon, 0.77);
  }
  function wire(x1, y1, x2, y2, sag, k, a = 1, clips = 0) {
    const n = x2 - x1;
    let prev = y1;
    for (let i = 0; i <= n; i++) {
      const t = i / n,
        y = round(y1 + (y2 - y1) * t + 4 * sag * t * (1 - t));
      box(x1 + i, min(prev, y), 1, max(1, abs(y - prev)), k, a);
      if (clips && (i + 8) % clips === 0) box(x1 + i, y, 2, 3, k, a);
      prev = y;
    }
  }
  function leftTower(x, y) {
    const b = H - y + pad;
    aerial(x + 17, y, 45, seam, true);
    aerial(x + 27, y, 27, steel(0.18), true);
    aerial(x + 13, y, 16, steel(0.14), false);
    block(x + 12, y - 3, 18, 24);
    box(x + 20, y - 12, 4, 14, seam);
    for (let j = 0; j < 3; j++) box(x + 20, y - 9 + j * 3, 4, 1, accent, 0.67);
    block(x + 4, y + 12, 32, b);
    block(x + 34, y + 32, 9, b, steel(0.16));
    ledge(x + 2, y + 17, 37);
    for (let i = 0; i < 3; i++) {
      box(x + 23 + i * 3, y + 23, 2, 44, night);
      box(x + 23 + i * 3, y + 24, 1, 28 + pick(14), accent, 0.54);
    }
    box(x + 10, y + 13, 8, 59, shadow);
    box(x + 15, y + 17, 1, 51, neon, 0.78);
    box(x + 6, y + 12, 28, 1, neon, 0.83);
    glow(x + 21, y + 12, 25, 6, accent, 0.25);
    rail(x - 2, y + 61, 53, steel(0.15));
    ledge(x - 4, y + 65, 57);
    for (let i = 0; i < 2; i++) line(x + 47 + i, y + 69, x + 34 + i, y + 85, night);
    block(x + 8, y + 70, 32, 63, seam);
    block(x - 13, y + 81, 34, b, steel(0.055));
    block(x + 18, y + 105, 31, b);
    aerial(x + 52, y + 157, 21, seam, true);
    block(x + 40, y + 154, 20, b, seam);
    block(x + 1, y + 170, 48, b, shadow);
    ducts(x + 43, y + 110, 2);
    for (let j = 0; j < 3; j++) {
      const ty = y + 185 + 30 * j;
      ledge(x + 5, ty, 49);
      junction(x + 24, ty - 8, 20);
    }
  }
  function observatory(x, y) {
    aerial(x, y - 4, 53, steel(0.21), true);
    box(x - 1, y - 31, 3, 18, steel(0.29));
    box(x - 2, y - 24, 5, 3, accent, 0.65);
    box(x - 3, y - 17, 7, 30, seam);
    box(x - 3, y - 17, 1, 22, edge);
    aerial(x - 7, y + 6, 19, steel(0.13), false);
    aerial(x + 8, y + 6, 24, steel(0.15), true);
    for (let j = 0; j < 4; j++) box(x - 5 - j * 2, y - 5 + j * 3, 11 + j * 4, 5, steel(0.18 - j * 0.032));
    block(x - 12, y + 4, 25, H - y + pad, steel(0.17));
    for (let i = -1; i <= 1; i++) {
      box(x + i * 6 - 1, y + 15, 3, 91, shadow);
      box(x + i * 6 - 1, y + 16, 1, 70, edge, 0.9);
    }
    for (let i = 0; i < 3; i++) {
      const ty = y + 6 + i * 7,
        a = [16, 22, 18][i];
      box(x - a, ty, 2 * a + 1, 5, night);
      box(x - a + 2, ty - 1, 2 * a - 3, 1, edge);
      box(x - a + 2, ty + 1, 2 * a - 3, 2, accent, 0.52);
      for (let j = 2; j < a * 2 - 2; j += 3) box(x - a + j, ty + 1, 1, 2, night, 0.74);
      box(x - a + 2, ty + 4, 2 * a - 3, 1, i === 1 ? lamp : accent, 0.94);
      glow(x, ty + 4, a * 1.6, 6, accent, i === 1 ? 0.39 : 0.18);
    }
    for (let j = 0; j < 6; j++) box(x - 15 + j, y + 25 + j * 2, 31 - j * 2, 2, steel(0.2 - j * 0.02));
    block(x - 15, y + 78, 33, H - y, seam);
    box(x - 10, y + 37, 1, 53, accent, 0.78);
    ledge(x - 18, y + 74, 37);
    block(x - 25, y + 142, 27, H - y);
    block(x - 33, y + 173, 18, H - y, seam);
    ducts(x - 21, y + 145, 2);
  }
  if (phone) {
    // Drop the skyline below the mobile welcome text.
    leftTower(-26, 205);
    observatory(W + 2, 198);
    block(-6, 229, 37, 106);
    block(W - 31, 225, 48, 116);
    wire(-8, 218, 45, 249, 8, seam, 0.77);
    wire(W - 42, 256, W + 6, 204, 10, seam, 0.77);
  } else {
    leftTower(18, 76);
    observatory(W - 65, 105);
    block(-11, 106, 43, 161, steel(0.05));
    block(W - 34, 50, 53, 268, steel(0.075));
    block(W - 28, 33, 39, 28, seam);
    aerial(W - 21, 33, 28, edge, true);
    box(W - 32, 51, 2, 67, accent, 0.53);
    for (let i = 0; i < 3; i++) {
      box(W - 17 + i * 4, 42, 3, 92, shadow);
      box(W - 17 + i * 4, 42, 1, 86 - i * 10, accent, 0.38);
    }
    for (let i = 0; i < 3; i++) ledge(W - 39, 89 + i * 21, 54);
    ledge(W - 35, 65, 41);
    junction(W - 24, 57, 20);
    block(W - 55, 157, 62, 174, steel(0.055));
    ledge(W - 59, 154, 70);
    block(54, 251, 35, 102, steel(0.09));
    ledge(52, 249, 38);
    wire(44, 211, 91, 225, 14, seam);
    wire(46, 206, 93, 222, 10, seam);
    wire(W - 106, 233, W - 35, 173, 19, seam, 0.87);
    wire(W - 106, 233, W - 35, 179, 21, seam, 0.87);
    wire(W - 90, 219, W - 36, 175, 12, seam, 0.8);
  }
  // An invented syllabary. Small signs are punched out of luminous panels.
  const runes = [
    ['   #   ', '#######', ' #  #  ', ' ##### ', '    #  ', '   #   ', ' ##    '],
    [' #  #  ', '#######', ' #  #  ', ' ######', ' # #  #', ' # # ##', '  #    '],
    ['  #    ', '###### ', '  #  # ', '  # ## ', ' ##    ', '# #  # ', '  #### '],
    ['### ###', '  # # #', '### # #', '#  ####', '###   #', '  #  ##', ' ##    '],
    ['  # #  ', '#######', '  # #  ', '  ###  ', '### ###', '  # #  ', ' ## ## ']
  ];
  const signs = [];
  function sign(x, y, s, lit, first) {
    const a = 7 * s + 8,
      b = 29 * s + 9;
    signs.push({ x, y, a, b, lit });
    for (let i of [6, b - 11]) box(x - 4, y + i, a + 8, 4, night);
    box(x - 2, y - 2, a + 4, b + 4, night);
    box(x - 1, y - 1, a + 2, b + 2, edge);
    box(x, y, a, b, lit ? neon : shadow);
    if (!lit) {
      box(x + 1, y + 1, a - 2, b - 2, accent, 0.9);
      box(x + 2, y + 2, a - 4, b - 4, shadow);
    }
    for (let i = 0; i < 3; i++) {
      const j = y + 4 + i * 10 * s;
      if (!lit) glow(x + a / 2, j + 4 * s, a * 0.7, 6 * s, accent, 0.35);
      marks(x + 4, j, runes[(first + i) % runes.length], lit ? shadow : lamp, s);
    }
    for (let j = 0; j < b; j += 3) box(x + 1, y + j, a - 2, 1, night, 0.12);
    box(x + 4, y + b - 5, a - 8, 1, lit ? seam : neon);
    box(x + 4, y + b - 3, 3, 1, lit ? seam : neon);
    glow(x + a / 2, y + b / 2, a * 1.35, b * 0.82, accent, lit ? 0.29 : 0.16);
  }
  function catSign(x, y) {
    disc(x, y, 13, night);
    disc(x, y, 12, neon);
    disc(x, y, 11, shadow);
    marks(
      x - 8,
      y - 7,
      [
        ' #             # ',
        ' ##           ## ',
        ' ###         ### ',
        ' #####     ##### ',
        ' ############### ',
        '#################',
        '#################',
        '###  #######  ###',
        '####  #####  ####',
        '######## ########',
        ' ############### ',
        '  #############  ',
        '    #########    '
      ],
      lamp
    );
    glow(x, y, 23, 23, accent, 0.28);
  }
  const shop = layer(-pad, 11);
  plane = shop;
  if (phone) {
    sign(9, 224, 1, false, 0);
    sign(W - 24, 232, 1, true, 3);
  } else {
    block(-17, 139, 55, 204, shadow);
    ducts(24, 147, 3);
    block(-5, 219, 62, 131, steel(0.045));
    ledge(-3, 216, 62);
    rail(-1, 212, 51);
    junction(15, 208, 15);
    ducts(27, 224, 4);
    sign(44, 145, 2, false, 0);
    catSign(55, 129);
    sign(8, 189, 1, true, 2);
    block(W - 45, 203, 65, 136, shadow);
    ducts(W - 41, 208, 3);
    ledge(W - 48, 242, 65);
    sign(W - 61, 183, 2, true, 3);
    sign(W - 27, 161, 1, false, 1);
    // Service bridge and a backlit bank of windows.
    block(W - 82, 261, 64, 90, seam);
    rail(W - 82, 257, 62);
    junction(W - 37, 253, 17);
    ledge(W - 86, 274, 81);
    box(W - 80, 264, 44, 6, accent, 0.76);
    for (let i = 1; i < 44; i += 5) box(W - 80 + i, 264, 1, 6, night, 0.77);
    glow(W - 56, 268, 34, 11, accent, 0.21);
  }
  // Cables recede into the open sky.
  const pole = 13;
  function mast(x, y) {
    box(x - 1, y, 3, 92, night);
    box(x + 2, y + 1, 1, 91, seam);
    for (let j of [y + 4, y + 11]) {
      box(x - 8, j, 17, 2, night);
      for (let d of [-7, -3, 3, 7]) box(x + d, j - 2, 1, 3, night);
    }
    box(x - 2, y + 17, 5, 7, shadow);
    box(x - 2, y + 17, 5, 1, edge);
    box(x - 5, y + 16, 2, 6, shadow);
  }
  if (phone) {
    wire(-pad, 23, 94, -8, 14, night, 0.96, 27);
    wire(-pad, 28, 102, -9, 16, night, 0.88);
    wire(-pad, 39, 90, -9, 5, night, 0.82);
    box(21, 27, 1, 5, night);
    box(20, 29, 3, 2, shadow);
    wire(W - 52, -5, W + pad, 28, 5, night, 0.78);
  } else {
    mast(pole, 31);
    box(pole - 1, 86, 3, 59, night);
    box(pole + 2, 86, 1, 59, seam);
    wire(pole - 3, 79, 54, 94, 12, night, 0.95);
    wire(pole + 2, 83, 54, 94, 13, night, 0.84);
    wire(-pad, 13, pole + 7, 34, 7, night, 1, 19);
    wire(-pad, 18, pole + 7, 41, 9, night);
    wire(pole - 7, 34, 204, -8, 6, night, 0.93, 55);
    wire(pole + 3, 41, 216, -11, 8, night, 0.94);
    wire(pole + 7, 34, 224, -9, 8, night, 0.83);
    wire(-pad, 5, pole - 7, 41, 6, night, 0.81);
    wire(W - 72, -7, W + 11, 31, 9, night, 0.87);
    wire(W - 88, -7, W + 14, 39, 11, night, 0.87, 26);
  }

  // A double-deck viaduct. Keep the spans open to the lights below.
  // Pools of light seen through the piers.
  for (let i = phone ? 43 : 125; i < W; i += 102) {
    glow(i, track + 21, 44, 28, accent, dark ? 0.44 : 0.42);
    glow(i, track + 13, 17, 15, light, 0.25);
    for (let j = 0; j < 21; j++) {
      const x = i - 26 + pick(53),
        y = track + 14 + pick(21);
      box(x, y, 1 + pick(2), 1, lamp, 0.34 * rnd());
    }
  }
  const bridge = layer(track - 48, 14);
  plane = bridge;
  const pitch = phone ? 65 : 101;
  for (let i = phone ? 9 : 59; i < W + pad; i += pitch) {
    box(i - 5, track + 7, 11, 101, night);
    box(i + 3, track + 13, 2, 70, seam);
    box(i - 4, track + 14, 1, 71, steel(0.1));
    for (let j = 0; j < 10; j++) box(i - 16 + j, track + 8 + j, 33 - 2 * j, 2, shadow);
    box(i - 7, track + 19, 15, 2, shadow);
    box(i - 6, track + 20, 12, 1, edge, 0.49);
    if (i < W - 29) {
      box(i + 10, track + 11, 8, 2, shadow);
      box(i + 12, track + 12, 4, 1, lamp, 0.7);
      glow(i + 14, track + 13, 8, 5, accent, 0.28);
    }
  }
  box(-pad, track, W + 2 * pad, 10, night);
  for (let y of [0, 2, 7, 9]) box(-pad, track + y, W + 2 * pad, 1, y ? seam : edge);
  for (let i = -pad; i < W + pad; i += 14) {
    box(i, track + 3, 2, 4, steel(0.08));
    box(i + 2, track + 3, 8, 1, shadow);
    box(i + 2, track + 8, 1, 2, night);
  }
  for (let i = -pad; i < W + pad; i += 7) box(i, track - 2, 1, 2, shadow);
  box(-pad, track - 2, W + pad * 2, 1, shadow);
  for (let x of phone ? [32, W - 35] : [101, 261, 433]) {
    const y = track - 33;
    box(x, y, 2, 33, shadow);
    box(x - 3, y + 1, 14, 1, night);
    line(x + 1, y + 7, x + 7, y + 1, shadow);
    box(x + 7, y + 2, 3, 1, lamp, 0.85);
    glow(x + 8, y + 3, 7, 7, accent, 0.3);
  }
  // Sleek single-piece windscreen, articulated cars, roof chillers and lit doors.
  const cars = phone ? 3 : 5,
    length = phone ? 44 : 62,
    trainW = cars * length + 14;
  const train = sheet(trainW + 50, 36);
  const metal = mix(accent, light, dark ? 0.17 : 0.46);
  const hull = steel(0.37),
    cabin = mix(lamp, light, 0.48);
  for (let i = 0; i < cars; i++) {
    const x = 6 + i * length,
      n = length - 2;
    box(x, 19, length, 9, shadow);
    box(x + 4, 26, n - 8, 5, night);
    box(x + 7, 29, 6, 3, shadow);
    box(x + n - 12, 29, 6, 3, shadow);
    box(x + 4, 14, n - 12, 2, shadow);
    box(x + 5, 14, n - 15, 1, edge);
    box(x + 6, 13, 9, 1, shadow);
    box(x + n - 16, 13, 4, 1, shadow);
    box(x, 16, n, 13, hull);
    box(x + 1, 15, n - 2, 2, metal);
    box(x + 1, 16, n - 2, 1, neon);
    box(x, 17, n, 8, night);
    box(x, 25, n, 1, neon);
    box(x, 27, n, 1, shadow);
    box(x, 28, n, 1, edge);
    for (let d of [4, n - 10]) {
      box(x + d - 1, 17, 8, 11, steel(0.21));
      box(x + d, 18, 6, 9, metal);
      box(x + d, 18, 6, 5, lamp);
      box(x + d + 3, 18, 1, 9, shadow, 0.85);
      box(x + d + 1, 24, 1, 1, night);
    }
    for (let j = 13; j < n - 12; j += 6) {
      const col = rnd() < 0.22 ? neon : cabin;
      box(x + j, 18, 5, 5, col);
      box(x + j, 18, 5, 1, light, 0.72);
      if (rnd() < 0.61) {
        const d = pick(3);
        box(x + j + d + 1, 20, 1, 2, seam, 0.77);
        box(x + j + d, 22, 3, 1, seam, 0.8);
      }
    }
    for (let j = 0; j < 2; j++) {
      const d = x + pick(n - 10);
      line(d + 2, 18, d, 22, light, 0.17);
      line(d + 3, 18, d + 1, 22, light, 0.17);
    }
    glow(x + n / 2, 21, n * 0.62, 8, accent, 0.16);
  }
  const front = 6 + cars * length - 2;
  for (let i = 0; i < 14; i++) {
    const up = 16 + floor(0.72 * i);
    box(front + i, up, 1, 29 - up, hull);
    box(front + i, up, 1, 1, metal);
    if (i < 10) box(front + i, up + 1, 1, 24 - up, shadow);
    box(front + i, 25, 1, 1, neon);
    box(front + i, 28, 1, 1, edge);
  }
  box(front - 1, 20, 5, 2, neon, 0.34);
  line(front + 4, 19, front + 8, 22, light, 0.38);
  box(front + 9, 24, 4, 2, light);
  box(front + 12, 24, 15, 1, lamp, 0.32);
  glow(front + 13, 24, 17, 7, lamp, 0.61);
  glow(front + 25, 25, 29, 5, accent, 0.29);
  box(4, 17, 2, 10, edge);
  box(4, 24, 2, 1, neon);
  glow(4, 24, 6, 3, accent, 0.69);

  // Near roofs bracket the train. Leave a gap between the cat and the train.
  const roof = layer(track - 104, 20);
  plane = roof;
  function rooftop(x, y, a) {
    box(x, y, a, H - y + pad, night);
    box(x, y, a, 2, edge);
    box(x, y + 1, a, 1, seam);
    box(x + 2, y + 5, a - 3, 1, seam);
    for (let i = x + 3; i < x + a - 8; i += 9) {
      const n = pick(15);
      box(i, y + 10 + n, 7, 23, shadow);
      box(i + 1, y + 11 + n, 4, 14, seam, 0.5);
    }
    junction(x + 3, y + 7, 14);
  }
  const cx = phone ? 43 : 125,
    cy = track + (phone ? 23 : 27);
  const right = W - (phone ? 25 : 75);
  rooftop(-pad, track - 8, cx - 31 + pad);
  rooftop(-pad, cy, cx + 13 + pad);
  rooftop(right, track + 8, W + pad - right);
  rooftop(right + 32, track - 36, 61);
  rooftop(right - 27, track + 37, 87);
  rail(-pad, track - 13, cx - 34 + pad, night);
  rail(right - 23, track + 32, 37, night);
  if (!phone) {
    rooftop(-pad, track - 48, 75);
    junction(13, track - 56, 18);
    mast(74, track - 67);
    wire(-pad, track - 86, 74, track - 63, 18, night, 1, 33);
    wire(-pad, track - 83, 74, track - 56, 21, night);
    wire(74, track - 56, 95, track - 8, 8, night);
    wire(74, track - 63, 95, track - 9, 11, night, 0.96);
    box(78, track - 24, 9, 16, night);
    box(77, track - 26, 11, 2, seam);
    rail(94, cy - 5, 21, night);
    const sx = right + 17;
    mast(sx, track - 59);
    box(sx + 4, track - 26, 7, 18, night);
    box(sx + 5, track - 25, 5, 2, accent, 0.72);
    wire(sx - 6, track - 55, W + pad, track - 84, 18, night);
    wire(sx + 6, track - 48, W + pad, track - 71, 10, night, 1, 21);
    wire(sx - 6, track - 48, W + pad, track - 65, 17, night);
    wire(right - 19, track + 35, sx, track - 48, 15, night);
    rooftop(right + 43, track - 68, 66);
    ducts(right + 48, track - 65, 2);
    aerial(right + 66, track - 68, 23, night, true);
    junction(right + 22, track, 9);
    wire(-pad, track + 3, cx - 22, cy, 14, shadow);
    wire(right - 62, H + pad, W + pad, track - 9, 14, night);
    wire(right - 74, H + pad, W + pad, track - 3, 11, night);
  }
  if (!phone) {
    // Split vents, parapet edges, a row of sleeping service rooms.
    for (let x of [3, 20, 37, right + 48]) {
      const y = x < right ? track - 46 : track - 66;
      box(x, y + 3, 14, 19, steel(0.075));
      box(x + 1, y + 4, 12, 3, steel(0.18));
      for (let j = 0; j < 4; j++) box(x + 2, y + 9 + j * 3, 10, 1, seam);
    }
    for (let i = 0; i < 3; i++) {
      const x = right + 6 + i * 15;
      box(x, track + 16, 12, 7, seam);
      box(x + 1, track + 17, 10, 4, accent, i === 1 ? 0.49 : 0.16);
      box(x + 5, track + 17, 1, 5, night);
    }
    glow(right + 26, track + 19, 19, 10, accent, 0.23);
    box(78, track - 5, 1, 26, seam);
    box(81, track - 5, 1, 26, seam);
    glow(70, track + 7, 14, 9, accent, 0.21);
    box(64, track + 6, 9, 1, neon, 0.58);
  }
  marks(
    cx - 5,
    cy - 13,
    [
      '   #    #',
      '   ##  ##',
      '   ######',
      '   ######',
      '    #### ',
      '    ###  ',
      '   ####  ',
      '  #####  ',
      ' ######  ',
      ' ####### ',
      '######## ',
      '######## ',
      '#########'
    ],
    night
  );
  box(cx - 2, cy - 11, 1, 2, accent, 0.41);
  box(cx + 2, cy - 8, 1, 5, accent, 0.32);
  box(cx + 3, cy - 12, 1, 2, neon, 0.65);
  // One moving halo sprite for the track and one for the beacons.
  const halo = sheet(32, 32);
  glow(16, 16, 16, 16, accent, 0.55);
  const headlight = sheet(72, 10);
  glow(36, 5, 36, 5, accent, 0.43);
  const shine = sheet(20, 12);
  wash(0, 0, 20, 12, [
    [0, light, 0],
    [0.7, light, 0.12],
    [0.9, light, 0.28],
    [1, light, 0]
  ]);
  c = null;

  return function draw(ctx, t, p) {
    const dx = p.dx * p.power * (phone ? 0.57 : 1),
      dy = p.dy * p.power * 0.48;
    ctx.save();
    ctx.imageSmoothingEnabled = false;
    const px = (depth) => -round(dx * depth),
      py = (depth) => -round(dy * depth);
    function paint({ el, top, depth, lights }) {
      const sx = px(depth),
        sy = py(depth);
      ctx.drawImage(el, sx - pad * 2, sy + top * 2, el.width * 2, el.height * 2);
      if (lights)
        for (const [x, y, phase] of lights) {
          const a = 0.1 + 0.89 * max(0, sin(t * 2.35 + phase)) ** 6;
          flash(x * 2 + sx + 1, y * 2 + sy + 1, a, 12);
        }
    }
    function flash(x, y, a, size, k = lamp) {
      ctx.globalAlpha = a;
      ctx.drawImage(halo, x - size, y - size, size * 2, size * 2);
      ctx.fillStyle = css(k);
      ctx.fillRect(x - 1, y - 1, 2, 2);
      ctx.globalAlpha = 1;
    }
    function trail(x, y, l, slope, alpha) {
      ctx.fillStyle = css(starlight);
      for (let j = 0; j < l; j++) {
        ctx.globalAlpha = alpha * (1 - j / l) ** 2;
        ctx.fillRect(round(x + j * 2), round(y - j * 2 * slope), 2, 2);
      }
      ctx.globalAlpha = 1;
      flash(round(x) + 1, round(y) + 1, alpha, 10, starlight);
    }
    paint(sky);
    for (const [x, y, phase] of stars) flash(x * 2 + 1, y * 2 + 1, 0.25 + 0.24 * sin(t * 1.35 + phase), dark ? 6 : 3, starlight);
    const ft = (t + 3) % 14;
    if (ft < 1.6) trail(w * 0.61 - ft * 126, 42 + ft * 38, 36, 0.31, sin((PI * ft) / 1.6) * 0.71);
    for (const tap of p.taps) {
      if (tap.age < 1.25) trail(tap.x - 119 * tap.age, tap.y + 46 * tap.age, round(35 * min(1, tap.age * 5)), 0.39, 0.9 * (1 - tap.age / 1.25));
    }
    paint(far);
    paint(skyline);
    paint(towers);
    paint(shop);
    // Signs brighten locally as the pointer passes, or on a tap.
    for (const { x, y, a, b, lit } of signs) {
      const sx = x * 2 + px(shop.depth),
        sy = y * 2 + py(shop.depth);
      const near = (u, v) => max(0, 1 - ((u - sx - a) / 101) ** 2 - ((v - sy - b) / (b + 69)) ** 2);
      let energy = p.power * near(p.x, p.y);
      for (const tap of p.taps) energy = max(energy, near(tap.x, tap.y) * (1 - tap.age / 1.5));
      const phase = ((t * 0.19 + x * 0.01) % 1) * 2;
      if (phase <= 1) {
        ctx.globalAlpha = 0.35 + energy * 0.55;
        ctx.drawImage(shine, sx + 3, sy + round((b * 2 - 24) * phase), a * 2 - 6, 24);
      }
      ctx.globalAlpha = 0.1 + 0.07 * sin(t * 2.2 + x) + energy * 0.63;
      ctx.drawImage(halo, sx - a, sy - b * 0.25, 4 * a, 2.5 * b);
      if (!lit && energy > 0) {
        ctx.fillStyle = css(lamp, energy * 0.9);
        ctx.fillRect(sx + 2, sy + 2, 2, b * 2 - 4);
        ctx.fillRect(sx + a * 2 - 4, sy + 2, 2, b * 2 - 4);
      }
      ctx.globalAlpha = 1;
    }
    paint(bridge);
    const approach = train.width * 2 + 32;
    const cycle = w + approach + 72;
    const start = (w - trainW * 2) * 0.5;
    const tx = round((t * (phone ? 127 : 177) + start + approach) % cycle) - approach + px(bridge.depth);
    const ty = track * 2 + py(bridge.depth);
    ctx.drawImage(train, tx, ty - 64, train.width * 2, 72);
    ctx.drawImage(headlight, tx + 2 * trainW - 72, ty - 7, 144, 20);
    ctx.fillStyle = css(neon, 0.6);
    ctx.fillRect(tx + 2 * trainW - 38, ty + 1, 36, 1);
    for (let i = 0; i < cars; i++) {
      const pos = tx + i * length * 2;
      if (pos + length * 2 < 0 || pos > w) continue;
      ctx.globalAlpha = 0.33;
      ctx.drawImage(headlight, pos, ty + 1, length * 2, 10);
    }
    ctx.globalAlpha = 1;
    paint(roof);
    // The lookout's tail curls over the coping.
    const tipX = cx * 2 + px(roof.depth) - 9,
      tipY = cy * 2 + py(roof.depth) - 4;
    ctx.fillStyle = css(night);
    for (let j = 0; j < 14; j++) {
      const x = tipX - 12 * sin(j * 0.134) - j * 0.64 + sin(1.7 * t + j * 0.22) * j * 0.36;
      ctx.fillRect(round(x), tipY + max(0, j - 4) * 2, 4, 3);
    }
    ctx.restore();
  };
};

export default neon;
