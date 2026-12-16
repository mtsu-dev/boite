import { markFeature } from '@boite/contracts';
import { gradient as grad, mix, paint as css, rng, sheet } from '../drawing';

markFeature('boite-feature:draft-backdrop');

/** @type {import('../drawing').SceneFactory} */
const riviera = ({ w, h, paper, ink, accent, dark, phone }) => {
  const N = dark ? paper : ink,
    W = dark ? ink : paper,
    A = accent;
  const { sin, cos, exp, min, max, abs, pow, round } = Math;
  const unit = (x) => max(0, min(1, x)),
    smooth = (x) => unit(x) ** 2 * (3 - 2 * unit(x));
  const grey = (t) => mix(N, W, t),
    tint = (t) => mix(N, A, t),
    hot = (t) => mix(A, W, t);
  const fog = dark ? hot(0.46) : mix(A, W, 0.77),
    silver = hot(0.84);
  const H = phone ? 518 : 566,
    sea = H - (phone ? 18 : 24),
    SX = w * (phone ? 0.801 : 0.883),
    SY = sea - (phone ? 29 : 31);
  const R = phone ? 35 : 53,
    pad = 100,
    left = -pad,
    ww = w + 2 * pad;
  const rand = rng(36512);
  const vertical = (g, a, b, stops) => grad(g.createLinearGradient(0, a, 0, b), stops);
  function rect(g, x, y, dx, dy, c, a) {
    g.fillStyle = Array.isArray(c) ? css(c, a) : c;
    g.fillRect(x, y, dx, dy);
  }
  function path(g, v) {
    g.beginPath();
    g.moveTo(v[0], v[1]);
    for (let i = 2; i < v.length; i += 2) g.lineTo(v[i], v[i + 1]);
  }
  function poly(g, v, c, a) {
    path(g, v);
    g.fillStyle = Array.isArray(c) ? css(c, a) : c;
    g.fill();
  }
  function line(g, v, c, d = 1, a = 1) {
    path(g, v);
    g.strokeStyle = css(c, a);
    g.lineWidth = d;
    g.stroke();
  }
  function glow(g, x, y, rx, ry, c, a) {
    g.save();
    g.translate(x, y);
    g.scale(rx, ry);
    rect(
      g,
      -1,
      -1,
      2,
      2,
      grad(g.createRadialGradient(0, 0, 0, 0, 0, 1), [
        [0, c, a],
        [0.24, c, a * 0.63],
        [0.55, c, a * 0.24],
        [1, c, 0]
      ])
    );
    g.restore();
  }
  const flare = sheet(128, 96, (g) => {
    glow(g, 64, 48, 48, 48, A, 0.44);
    glow(g, 64, 48, 22, 22, A, 0.67);
    glow(g, 64, 48, 64, 2.4, hot(0.2), 0.9);
    glow(g, 64, 48, 11, 8, silver, 0.95);
    rect(g, 60, 46, 8, 4, W);
  });
  function light(g, x, y, r, alpha = 1) {
    g.globalAlpha = unit(alpha);
    g.drawImage(flare, x - 1.33 * r, y - r, 2.66 * r, 2 * r);
    g.globalAlpha = 1;
  }

  // Wind-sheared cloud banks, broken up into long lit facets.
  function bank(g, x, y, len, depth, alpha) {
    const slope = (y - sea) * 0.00016 * (x < SX ? 1 : -1);
    const points = [x, y];
    let last = 0;
    for (let j = 0; j < 54; j++) {
      const u = j / 54;
      const d = last * 0.62 + (0.1 + rand() * 0.24 + 0.13 * sin(j * 0.41)) * depth * sin(u * Math.PI);
      const x0 = x + len * u,
        y0 = y + slope * u * len;
      points.push(x0, y0 - d);
      if (rand() < 0.68) rect(g, x0 - depth * rand(), y0 - d * 0.13, depth * rand() * 4 + 1, rand() * 1.7, dark ? A : W, alpha * rand());
      last = d;
    }
    points.push(x + len, y + slope * len, x + len * 0.6, y + slope * len * 0.6 + depth * 0.11);
    poly(g, points, dark ? N : mix(A, grey(0.61), 0.3), alpha * 1.35);
  }
  function ridge(g, vertices, base, shade, rugged) {
    let a = vertices[0],
      b = vertices[1];
    for (let j = 2; j < vertices.length; j += 2) {
      const x = vertices[j],
        y = vertices[j + 1];
      const k = max(2, round((x - a) / 6));
      let px = a,
        py = b;
      for (let i = 1; i <= k; i++) {
        const u = i / k,
          nx = a + (x - a) * u;
        const ny = b + (y - b) * u + sin(u * Math.PI) * rugged * (rand() - 0.5 + 0.5 * sin(u * 11));
        poly(g, [px - 0.8, py, nx + 0.8, ny, nx + 0.8, base, px - 0.8, base], shade);
        if (ny < py) poly(g, [px, py, nx, ny, nx - 10 - rand() * 29, ny + rand() * 39], fog, rand() * 0.12);
        px = nx;
        py = ny;
      }
      a = x;
      b = y;
    }
  }
  const sky = sheet(ww, h + pad * 2, (g) => {
    g.translate(pad, pad);
    rect(
      g,
      left,
      -pad,
      ww,
      sea + pad + 2,
      vertical(
        g,
        -pad,
        sea,
        dark
          ? [
              [0, tint(0.49)],
              [0.31, tint(0.161)],
              [0.62, tint(0.037)],
              [0.82, tint(0.22)],
              [0.925, tint(0.61)],
              [1, fog]
            ]
          : [
              [0, mix(A, W, 0.49)],
              [0.38, mix(A, W, 0.85)],
              [0.65, W],
              [0.9, mix(A, W, 0.73)],
              [1, W]
            ]
      )
    );
    glow(g, SX, SY, w * 0.67, phone ? 146 : 208, A, dark ? 0.85 : 0.57);
    glow(g, SX, SY, R * 4.4, R * 2.35, silver, 0.79);
    for (let i = 0; i < 420; i++) {
      const x = rand() * ww - pad,
        y = rand() * sea;
      rect(g, x, y, 1 + rand() * 0.75, 1, rand() < 0.4 ? A : W, rand() * (dark ? 0.61 : 0.27));
    }
    for (let i = 0; i < 18; i++) {
      const y = rand() * 178 - 54;
      bank(g, rand() * ww - 0.45 * w, y, w * (0.17 + rand() * 0.61), rand() * 23 + 3, 0.11 + rand() * 0.28);
    }
    for (let i = 0; i < 33; i++) {
      const y = sea - 14 - rand() * 137;
      bank(g, rand() * ww - w * 0.38, y, w * (0.15 + rand() * 0.5), 2 + rand() * 13, 0.05 + rand() * 0.24);
    }
    // A sliced setting sun. Its glow stays bound to the same horizon as the water.
    glow(g, SX, SY, R * 1.9, R * 1.9, A, 0.48);
    for (let i = -R; i <= R; i++) {
      const dx = round(Math.sqrt(R * R - i * i));
      rect(g, round(SX) - dx, SY + i, dx * 2, 1.08, hot(1 - 0.14 * smooth(i / R)), 1);
    }
    for (let i = 0; i < 17; i++) {
      const y = SY - R * 0.52 + rand() * R * 1.33;
      rect(g, SX + (rand() - 0.73) * R * 3, y, rand() * R * 3, 0.4 + rand() * 2.2, A, rand() * 0.52);
    }
    glow(g, SX, SY + 6, R * 5, 4, W, 0.96);
    glow(g, SX, SY + 11, R * 3, 1.3, W, 0.92);
    const V = phone ? 0.72 : 1;
    const profile = (p) => p.flatMap(([x, y]) => [x * w, sea - y * V]);
    const hill = dark ? tint(0.48) : mix(grey(0.37), A, 0.34);
    ridge(
      g,
      profile([
        [-1, 80],
        [0, 113],
        [0.16, 71],
        [0.22, 74],
        [0.32, 39],
        [0.37, 58],
        [0.45, 51],
        [0.54, 72],
        [0.565, 68],
        [0.61, 81],
        [0.65, 63],
        [0.73, 49],
        [0.79, 18],
        [0.88, 3],
        [0.917, 22],
        [0.96, 63],
        [1, 73],
        [2, 170]
      ]),
      sea + 1,
      mix(hill, fog, 0.42),
      10
    );
    ridge(
      g,
      profile([
        [-1, 145],
        [0, 84],
        [0.2, 38],
        [0.28, 51],
        [0.34, 22],
        [0.43, 41],
        [0.57, 26],
        [0.686, 42],
        [0.746, 13],
        [0.846, 0],
        [0.9, 6],
        [1.05, 64],
        [2, 84]
      ]),
      sea + 1,
      hill,
      7
    );
    ridge(
      g,
      profile([
        [-1, 90],
        [0, 47],
        [0.13, 33],
        [0.4, 5],
        [0.6, 32],
        [0.7, 10],
        [0.8, 0],
        [0.925, 0],
        [0.976, 21],
        [1.1, 34],
        [2, 49]
      ]),
      sea + 1,
      dark ? tint(0.18) : grey(0.32),
      6
    );
    rect(
      g,
      left,
      sea - 41,
      ww,
      42,
      vertical(g, sea - 41, sea, [
        [0, A, 0],
        [1, fog, 0.4]
      ])
    );
    // Distant breakwater and the dark edge of the bay.
    for (let i = 0; i < w * 0.37; i++) {
      const x = rand() * ww - pad;
      if (abs(x - SX) < w * 0.085) continue;
      const dh = (1 + rand() ** 3 * 16) * V;
      rect(g, x, sea - dh, rand() * 10 + 1, dh, tint(0.19), 0.73);
      rect(g, x, sea - rand() * dh, 1.65, 1.2, rand() < 0.4 ? W : A, 0.93);
    }
    for (const u of [0.11, 0.24, 0.264, 0.51, 0.65, 0.685, 0.97]) {
      const x = w * u,
        y = sea - 24 * V,
        dx = V * 20;
      line(g, [x - 4, sea, x, y - 5, x + 6, sea], tint(0.19), 2);
      line(g, [x - dx, y + 3, x + dx * 0.5, y, x + dx * 0.15, y - 4, x - dx, y + 3], tint(0.17), 1.2);
      rect(g, x + 1, y - 6, 2, 1.5, silver);
    }
    rect(
      g,
      left,
      sea,
      ww,
      h + pad - sea,
      vertical(g, sea, sea + 160, [
        [0, dark ? tint(0.5) : mix(A, W, 0.59)],
        [0.35, dark ? tint(0.22) : mix(A, grey(0.4), 0.52)],
        [1, tint(0.043)]
      ])
    );
    glow(g, SX, sea + 5, R * 3, 151, A, 0.81);
    for (let i = 0; i < 5000; i++) {
      const d = rand() ** 2 * 141,
        x = rand() * ww - pad,
        len = (1 + d * 0.13) * (1 + rand() * 1.6);
      rect(g, x, sea + d, len, 0.5 + rand(), rand() < 0.5 ? N : fog, rand() * 0.275);
      if (i % 5 === 0) {
        const off = (rand() + rand() - 1) * (R * 1.6 + d * 0.72);
        rect(g, SX + off - len * 0.5, sea + d, len * 1.6, 0.65 + rand() * 1.6, hot(rand()), (1 - d / 145) * rand());
      }
    }
    glow(g, SX, sea, R * 2.8, 8, silver, 0.67);
  });

  const tx = phone ? 42 : 111,
    top = phone ? 90 : 78,
    deck = phone ? 449 : 461;
  const span = phone ? 135 : 265,
    farX = tx + span,
    spanScale = phone ? 0.3 : 0.39;
  const piers = [];
  const bridge = sheet(ww, h + pad * 2, (g) => {
    g.translate(pad, pad);
    const K = phone ? 0.63 : 1,
      D = deck - top,
      m = (sea - deck) / (span * 1.52);
    const floor = (x) => deck + m * (x - tx);
    const steel = dark ? mix(grey(0.08), A, 0.13) : mix(grey(0.1), A, 0.09);
    const rim = dark ? tint(0.85) : hot(0.58);
    glow(g, tx, top + 140, 215, 335, A, dark ? 0.44 : 0.19);
    function tower(x, s) {
      const y = floor(x) - D * s,
        foot = floor(x) + s * 132,
        breadth = K * s;
      const body = vertical(g, y, foot, [
        [0, tint(0.25)],
        [0.44, steel],
        [0.87, N],
        [1, tint(0.16)]
      ]);
      for (const sign of [-1, 1]) {
        const X = x + sign * 37 * breadth,
          U = x + sign * 49 * breadth,
          size = 9 * breadth;
        const quad = (l, r, c) => poly(g, [X + l * size, y, X + r * size, y, U + r * size * 1.45, foot, U + l * size * 1.45, foot], c);
        quad(-1.3, 1.3, body);
        quad(0.33, 1.3, dark ? tint(0.46) : grey(0.47));
        quad(0.92, 1.3, tint(0.21));
        quad(1.19, 1.34, rim);
        quad(-1.33, -1.16, tint(0.4));
        for (let i = 1; i < 14; i++) {
          const cy = y + ((foot - y) * i) / 14,
            cx = X + ((U - X) * i) / 14;
          rect(g, cx - size * 1.1, cy, 2.4 * size, s, N, 0.68);
          rect(g, cx + size * 0.7, cy, 2 * s, 2 * s, silver, 0.84);
          if (!(i % 3)) rect(g, cx - size * 0.8, cy - 5 * s, 2 * s, 9 * s, A, 0.83);
        }
        rect(g, X - size * 1.5, y - 6 * s, size * 3, 9 * s, tint(0.29));
        rect(g, X - size * 1.7, y - 7 * s, size * 3.4, 1.7 * s, hot(0.43));
        rect(g, X - 1 * s, y - 19 * s, s * 1.8, s * 14, tint(0.55));
        light(g, X, y - 19 * s, 26 * s);
        piers.push([X, y - 19 * s, s]);
        rect(g, U - 26 * breadth, foot - s * 26, 52 * breadth, 33 * s, N);
        rect(g, U + 18 * breadth, foot - s * 26, 9 * breadth, 33 * s, tint(0.35));
        rect(g, U - 29 * breadth, foot - s * 30, 58 * breadth, 7 * s, steel);
        rect(g, U - 29 * breadth, foot - s * 30, 58 * breadth, s, A);
        for (let j = 0; j < 93; j++) {
          rect(g, U + (rand() - 0.81) * 60 * breadth, foot + 7 * s + rand() * 51 * s, rand() * 35 * s, rand() * 3, N, rand() * 0.84);
        }
      }
      for (const k of [0.043, 0.325, 0.69, 1.01]) {
        const cx = (39 + 9 * k) * breadth,
          cy = y + D * k * s,
          a = x - cx,
          b = x + cx;
        const v = (k > 0.98 ? 34 : 16) * s;
        poly(
          g,
          [
            a,
            cy - 12 * s,
            a + 14 * breadth,
            cy,
            b - 14 * breadth,
            cy,
            b,
            cy - 12 * s,
            b,
            cy + v + 19 * s,
            b - 20 * breadth,
            cy + v,
            a + 20 * breadth,
            cy + v,
            a,
            cy + v + 19 * s
          ],
          N
        );
        rect(g, a, cy, 2 * cx, v, steel);
        rect(g, a, cy, 2 * cx, 2 * s, tint(0.53));
        rect(g, a, cy + v - 3 * s, 2 * cx, 2 * s, tint(0.3));
        for (let i = 0; i < 5; i++) rect(g, a + cx * (0.2 + 0.4 * i), cy + 4 * s, 3 * s, 1.8 * s, A);
        if (k < 0.1) light(g, x, cy + v, 21 * s, 0.86);
      }
    }
    function cable(x0, x1, y0, y1, bow, size) {
      const count = 21;
      let px = x0,
        py = y0;
      for (let i = 1; i <= count * 4; i++) {
        const u = i / (count * 4),
          x = x0 + (x1 - x0) * u,
          y = y0 + (y1 - y0) * u + 4 * u * (1 - u) * bow;
        if (i % 4 === 0) {
          line(g, [x, y, x, floor(x)], steel, max(0.7, size * 0.29), 0.91);
          if (i % 8 === 0) light(g, x, y, 7 + size * 1.8, 0.91);
        }
        line(g, [px, py, x, y], N, size);
        line(g, [px, py - size * 0.45, x, y - size * 0.45], rim, max(0.88, size * 0.4), 0.96);
        px = x;
        py = y;
      }
    }
    for (const j of [1, -1]) {
      const u = tx + j * 37 * K,
        v = farX + j * 37 * K * spanScale;
      cable(-span * 1.24, u, top - 201, top, 301, K * 4.8);
      cable(u, v, top, floor(farX) - D * spanScale, 184, K * 3.5);
      cable(v, farX + span * 0.71, floor(farX) - D * spanScale, sea - 9, 38, 1.8);
    }
    tower(farX, spanScale);
    tower(tx, 1);
    const end = tx + span * 1.72;
    const girder = (k0, k1, c) =>
      poly(g, [left, floor(left) + k0, end, floor(end) + k0 * 0.19, end, floor(end) + k1 * 0.19, left, floor(left) + k1], c);
    girder(-10, 36, N);
    girder(-8, -5, tint(0.52));
    girder(1, 27, steel);
    girder(28, 30, tint(0.4));
    for (let i = 0; i <= 52; i++) {
      const u = i / 52,
        x = left + (end - left) * (1 - (1 - u) ** 1.39),
        s = 1 - ((x - left) / (end - left)) * 0.8;
      const y = floor(x);
      line(g, [x, y + 1, x, y + 26 * s, x + 16 * s, y + 1], tint(0.54), 1.25 * s);
      rect(g, x - 2 * s, y - 10 * s, 4 * s, 2 * s, hot(0.53));
      if (i % 3 === 0) {
        line(g, [x, y - 8 * s, x, y - 33 * s, x + 4 * s, y - 36 * s], N, 1.8 * s);
        light(g, x + 4 * s, y - 36 * s, 16 * s);
      }
    }
    for (let i = 0; i < 55; i++) {
      const x = left + (end - left) * rand();
      rect(g, x, floor(x) - 4, rand() * 14, 1.24, rand() < 0.48 ? A : silver, 0.74);
    }
    // Breakwater and the terminal anchorage.
    const e = end - 4,
      k = floor(end),
      L = K * 42;
    poly(
      g,
      [
        e - L * 1.8,
        k + 9,
        e - L * 0.75,
        k - 3,
        e - L * 0.34,
        k - 5,
        e - L * 0.17,
        k - 13,
        e + L * 0.48,
        k - 13,
        e + L * 0.59,
        k - 5,
        e + L,
        k - 4,
        e + L * 1.47,
        k + 9
      ],
      tint(0.13)
    );
    rect(g, e - L * 0.3, k - 15, L * 0.96, 3, steel);
    rect(g, e + L * 0.56, k - 15, L * 0.1, 13, tint(0.52));
    rect(g, e + L * 0.2, k - 27, 3, 13, N);
    light(g, e + L * 0.2 + 1, k - 27, 14);
    for (let i = 0; i < 6; i++) rect(g, e - L + i * L * 0.38, k - 1, 2.7, 1.45, hot(0.47));
    glow(g, farX, sea - 26, span * 0.82, 143, A, 0.25);
  });

  // Grain is fixed to the raster. The wet road texture will follow depth instead.
  const grain = sheet(151, 153, (g) => {
    const d = g.createImageData(151, 153);
    for (let x = 0; x < 151; x++)
      for (let y = 0; y < 153; y++) {
        const i = (x + y * 151) * 4,
          r = (rand() - 0.5) * 1.14 + ((x ^ y) & 1 ? 0.24 : -0.24);
        const c = r > 0 ? W : N;
        d.data[i] = c[0];
        d.data[i + 1] = c[1];
        d.data[i + 2] = c[2];
        d.data[i + 3] = 15 * abs(r);
      }
    g.putImageData(d, 0, 0);
  });
  const wet = sheet(768, 128, (g) => {
    for (let j = 0; j < 8100; j++) {
      const x = rand() * 768,
        y = rand() * 128;
      rect(g, x, y, 1 + rand() ** 3 * 29, 0.4 + rand(), rand() < 0.54 ? N : fog, rand() ** 2 * 0.28);
    }
    for (let i = 0; i < 460; i++) {
      const x = rand() * 768,
        y = rand() * 128;
      rect(g, x, y, rand() * 3, rand() * 17, rand() < 0.5 ? W : N, rand() * 0.1);
    }
  });
  const reflection = sheet(144, 230, (g) => {
    glow(g, 72, 78, 72, 177, A, 0.69);
    glow(g, 72, 73, 29, 150, hot(0.43), 0.78);
    glow(g, 72, 79, 9, 142, silver, 0.64);
    for (let i = 0; i < 1400; i++) {
      const y = rand() * 230,
        x = (rand() + rand() - 1) * (17 + y * 0.23);
      const width = rand() ** 2 * (10 + y * 0.16);
      rect(g, 72 + x - width * 0.5, y, width, rand() * 2.2, rand() < 0.3 ? N : hot(rand()), rand() * (1 - y / 230) * (1 - abs(x) / 68));
    }
  });

  // A low camera on a three-lane flyover. d is projected eye height in pixels.
  const scale = phone ? 0.91 : 0.79,
    stage = sheet(w * scale, h * scale);
  const g = stage.getContext('2d', { alpha: false });
  const grainPattern = g.createPattern(grain, 'repeat');
  const F = phone ? 692 : 1460,
    wide = phone ? 2.45 : 3.03,
    drop = phone ? 29 : 52;
  const near = phone ? 370 : 356,
    lamps = [];
  const base = vertical(g, H, H + near, [
    [0, tint(0.68)],
    [0.12, tint(0.33)],
    [0.32, mix(grey(0.14), A, 0.096)],
    [0.8, grey(0.044)],
    [1, N]
  ]);
  const linePaint = vertical(g, H, H + near, [
    [0, fog],
    [0.31, hot(0.7)],
    [0.88, grey(0.47)],
    [1, grey(0.34)]
  ]);
  const bankShade = vertical(g, H, H + near, [
    [0, tint(0.27)],
    [0.18, tint(0.14)],
    [0.6, N],
    [1, N]
  ]);
  let drift, bend, vanishing, zoom;
  function center(d) {
    return vanishing + bend * (1 - exp(-d / drop)) + d * drift;
  }
  function X(d, lane) {
    return center(d) + lane * wide * d;
  }
  function edge(d0, d1, lane, k, reverse) {
    if (reverse) {
      for (let d = d1; d > d0; d -= 1.8 + d * 0.091) g.lineTo(X(d, lane), H + d * k);
      g.lineTo(X(d0, lane), H + d0 * k);
    } else {
      for (let d = d0; d < d1; d += 1.8 + d * 0.091) g.lineTo(X(d, lane), H + d * k);
      g.lineTo(X(d1, lane), H + d1 * k);
    }
  }
  function strip(a, b, c, alpha = 1, d0 = 0.05, d1 = near, ka = 1, kb = 1) {
    g.beginPath();
    edge(d0, d1, a, ka, false);
    edge(d0, d1, b, kb, true);
    g.fillStyle = Array.isArray(c) ? css(c, alpha) : c;
    g.fill();
  }
  function objects(distance, gap, offset, minZ, maxZ, action) {
    const z0 = offset - (distance % gap);
    for (let i = Math.floor((maxZ - z0) / gap); i * gap + z0 > minZ; i--) {
      const z = z0 + i * gap;
      action((F * zoom) / z, z);
    }
  }
  function causeway() {
    const tip = vanishing + 5,
      start = sea + 3;
    const shade = grad(g.createLinearGradient(0, 0, tip, 0), [
      [0, tint(0.42), 0.63],
      [1, tint(0.19)]
    ]);
    poly(g, [left, start, tip, H, tip + 26, H + 3, tip, H + 7, left, start + 3], shade);
    line(g, [left, start, tip, H], hot(0.29), 1.25);
    for (let i = 1; i < 12; i++) {
      const u = i / 12,
        x = tip - u * (tip - left),
        y = H - u * (H - start);
      rect(g, x, y + 2, 4, 14 - 6 * u, tint(0.22), 0.9 - u * 0.45);
      rect(g, x - 1, y + 15 - 6 * u, 7, 2, tint(0.22), 0.9 - u * 0.45);
      rect(g, x, y - 1, 2.7, 1.7, silver);
    }
  }
  function asphalt(distance, burst) {
    strip(-1, 1, base);
    g.save();
    g.clip();
    // Broad lane reflections with dark wheel ruts cutting into each pool.
    for (let i = -1; i <= 1; i++) {
      const q = i * 0.605;
      strip(q - 0.26, q + 0.26, A, 0.064);
      strip(q - 0.215, q + 0.215, W, 0.038);
      strip(q - 0.17, q - 0.117, N, 0.215);
      strip(q + 0.116, q + 0.174, N, 0.208);
      strip(q - 0.037, q + 0.05, W, 0.028);
      strip(q - 0.274, q - 0.259, N, 0.58);
      strip(q + 0.216, q + 0.224, W, 0.09);
    }
    g.globalAlpha = 0.94;
    g.drawImage(reflection, SX - R * 4, H - 45, R * 8, near * 1.14);
    g.globalAlpha = 1;
    for (const [d, sign] of lamps) {
      const x = X(d, 0.74 * sign);
      if (x < -d || x > w + d) continue;
      g.globalAlpha = unit(d / 45) * 0.88;
      g.drawImage(reflection, x - d, H + d * 0.76, 2 * d, 3.86 * d);
      g.globalAlpha = 1;
    }
    const rows = 2;
    g.globalAlpha = 0.66;
    for (let d = 5; d < near; d += rows) {
      const y = (((F * zoom) / d + distance) * 16) % 128;
      g.drawImage(wet, 0, y, 768, 1, X(d, -1.34), H + d, 2.68 * wide * d, rows + 0.24);
    }
    g.globalAlpha = 1;
    objects(distance, 24, 4, (F * zoom) / near, 85, (d) => {
      rect(g, left, H + d, ww, d * 0.022, N, 0.67);
      rect(g, left, H + d + d * 0.022, ww, 1, fog, 0.31);
    });
    for (const j of [-1, 1]) {
      strip(0.846 * j, 0.87 * j, linePaint);
      strip(0.88 * j, 0.99 * j, N, 0.53);
      strip(0.91 * j, 0.918 * j, A, 0.51);
      strip(0.97 * j, 0.976 * j, silver, 0.68);
      objects(distance, 6, 3.6, (F * zoom) / (near + 160), 145, (d, z) => {
        const d2 = min(near, (F * zoom) / max(0.4, z - 2.65));
        if (d2 <= d) return;
        strip(0.289 * j, 0.312 * j, linePaint, 1, d, d2);
        strip(0.292 * j, 0.31 * j, A, 0.21, d2, d2 * (1.025 + burst * 0.095));
        light(g, X(d, 0.3 * j), H + d, max(2.5, d * 0.073), 0.94);
      });
    }
    g.restore();
  }

  function pole(d, j, burst) {
    const x = X(d, j),
      y = H + 0.65 * d,
      k = d * (phone ? 0.93 : 1);
    if (x < -1.8 * d || x > w + 1.8 * d) return;
    const top = y - 2.35 * k,
      dx = -j * k;
    const p = (u, v) => [x + dx * u, top + v * k];
    poly(g, [x - 0.033 * k, y, x - 0.011 * k, top + 0.25 * k, x + 0.011 * k, top + 0.25 * k, x + 0.033 * k, y], N);
    line(g, [x + 0.02 * k, y, x + 0.006 * k, top + 0.25 * k], tint(0.61), max(0.76, k * 0.011));
    line(g, [...p(0, 0.27), ...p(0.035, 0.12), ...p(0.16, 0.02), ...p(0.52, -0.04)], N, max(1.25, k * 0.032));
    line(g, [...p(0, 0.27), ...p(0.035, 0.12), ...p(0.16, 0.02), ...p(0.52, -0.04)], A, max(0.72, k * 0.009), 0.74);
    const [lx, ly] = p(0.59, -0.04);
    poly(g, [...p(0.4, -0.038), ...p(0.48, -0.104), ...p(0.7, -0.12), ...p(0.758, -0.059), ...p(0.7, -0.028)], N);
    poly(g, [...p(0.405, -0.018), ...p(0.743, -0.066), ...p(0.67, -0.013), ...p(0.47, 0.02)], silver);
    poly(
      g,
      [...p(0.45, 0), ...p(0.71, -0.02), ...p(1.25, 2.59), ...p(0.04, 2.59)],
      vertical(g, ly, y, [
        [0, A, 0.25],
        [0.51, A, 0.063],
        [1, A, 0]
      ])
    );
    light(g, lx, ly, max(13, 0.61 * d));
    light(g, lx, ly, max(7, 0.31 * d));
    line(g, [...p(0.46, 0), ...p(0.7, -0.04)], W, max(1.45, k * 0.022));
    if (burst > 0.01) line(g, [lx, ly, lx - j * d * burst * 0.81, ly + 0.22 * d * burst], hot(0.42), 2, 0.46 * burst);
    rect(g, x - 0.034 * k, y - 0.33 * k, 0.068 * k, 0.22 * k, tint(0.36));
    rect(g, x - 0.036 * k, y - 0.24 * k, 0.072 * k, 0.027 * k, silver);
  }
  function barrier(j, distance, burst) {
    const rail = (lower, upper, c, a = 1) => strip(j, j, c, a, 0.05, near, lower, upper);
    rail(1.025, 0.775, bankShade);
    rail(0.92, 0.9, tint(0.56));
    rail(0.8, 0.765, grey(0.41));
    rail(0.78, 0.765, silver);
    rail(0.76, 0.732, N);
    rail(0.681, 0.627, tint(0.12));
    rail(0.664, 0.644, tint(0.78));
    rail(0.645, 0.629, hot(0.65));
    objects(distance, 2, 1, (F * zoom) / near, 135, (d, z) => {
      const x = X(d, j);
      if (x < -40 || x > w + 40) return;
      const len = max(1, d * 0.056),
        y = H + d * 0.63;
      rect(g, x - len * 0.5, y, len, 0.159 * d, N);
      rect(g, x, y, len * 0.3, 0.13 * d, tint(0.45));
      line(g, [x, H + d * 0.82, x, H + d], N, 1.2, 0.88);
      const tail = (F * zoom) / (z + 0.21 + burst * 1.18),
        xt = X(tail, j);
      line(g, [x, y, xt, H + tail * 0.63], A, max(1.1, d * 0.045));
      line(g, [x, y, xt, H + tail * 0.63], silver, max(0.85, d * 0.015));
      light(g, x, y, d * (0.15 + burst * 0.09));
    });
    // Reflective slats on the outside of the bend.
    if (j > 0)
      objects(distance, 6, 1, (F * zoom) / near, 96, (d) => {
        const x = X(d, 1),
          y = H + 0.57 * d,
          s = d * 0.32;
        if (x > w + s) return;
        rect(g, x - 0.023 * d, y - s * 0.57, 0.04 * d, s, N);
        g.save();
        g.translate(x, y - s * 0.5);
        g.transform(1, 0.12, 0, 1, 0, 0);
        rect(g, -s * 0.59, -s * 0.48, s * 1.18, s * 0.96, N);
        rect(g, -s * 0.55, -s * 0.44, s * 1.1, s * 0.88, tint(0.44));
        rect(g, -s * 0.51, -s * 0.4, s * 1.02, s * 0.8, N);
        for (const q of [-0.25, 0.19]) {
          poly(
            g,
            [
              (q + 0.02) * s,
              -s * 0.345,
              (q + 0.26) * s,
              -s * 0.345,
              (q - 0.02) * s,
              0,
              (q + 0.26) * s,
              s * 0.345,
              (q + 0.02) * s,
              s * 0.345,
              (q - 0.251) * s,
              0
            ],
            hot(0.47)
          );
        }
        g.restore();
      });
  }

  // Leave the heading quiet, with the bridge just outside its left edge.
  const veil = sheet(w, h, (c) => {
    c.save();
    c.translate(w * 0.5, phone ? 302 : 301);
    c.scale(w * (phone ? 0.7 : 0.412), phone ? 156 : 207);
    rect(
      c,
      -1,
      -1,
      2,
      2,
      grad(c.createRadialGradient(0, 0, 0, 0, 0, 1), [
        [0, paper, 0.99],
        [0.51, paper, 0.96],
        [0.67, paper, 0.78],
        [0.91, paper, 0.16],
        [1, paper, 0]
      ])
    );
    c.restore();
    rect(
      c,
      0,
      0,
      w,
      h,
      vertical(c, 0, h, [
        [0, N, dark ? 0.21 : 0.06],
        [0.16, N, 0],
        [0.85, N, 0],
        [1, N, 0.26]
      ])
    );
  });

  return function draw(ctx, t, p) {
    const steer = p.dx * p.power,
      pitch = p.dy * p.power;
    let distance = t * 5.7,
      burst = 0;
    for (const tap of p.taps) {
      // The repeat length matches every road marking, even when a tap expires.
      const u = unit(tap.age / 2.1);
      distance += 24 * smooth(u);
      burst += sin(Math.PI * pow(u, 0.66)) ** 2;
    }
    burst = min(1, burst);
    zoom = 1 - 0.118 * burst;
    const sway = sin(t * 0.264);
    drift = (phone ? -0.57 : -0.45) - 0.427 * steer + 0.08 * sin(0.49 * t);
    bend = w * (phone ? 0.405 : 0.346) * zoom * (1 + 0.064 * sway);
    vanishing = w * (0.27 + 0.031 * steer + 0.019 * sin(t * 0.169) + 0.036 * burst);
    lamps.length = 0;
    objects(distance, 24, 9.7, (F * zoom) / near, 146, (d) => lamps.push([d, 1]));
    objects(distance, 24, 21.7, (F * zoom) / near, 146, (d) => lamps.push([d, -1]));
    lamps.sort((a, b) => a[0] - b[0]);
    g.setTransform(stage.width / w, 0, 0, stage.height / h, 0, 0);
    g.save();
    g.translate(w / 2, H + pitch * (phone ? 10 : 17) + 1.55 * sin(t * 0.91) - burst * 4);
    g.rotate((phone ? 0.046 : 0.035) * steer + 0.007 * sin(0.28 * t) - 0.008);
    g.translate(-w / 2, -H);
    const pan = w * (0.011 * sway - 0.022 * steer);
    g.drawImage(sky, pan - pad, -pad);
    for (let i = 0; i < 34; i++) {
      const d = (i * 17.479) % 92;
      const x = SX + pan + R * sin(78 * i) + sin(t * 0.57 + i) * 5;
      rect(g, x, sea + d, 3 + 0.107 * d, 0.9, silver, (0.26 + 0.26 * sin(t * 1.3 + i)) * (1 - d / 94));
    }
    // Thin twin vapour trails in the high sky.
    const tail = phone ? 168 : 351;
    const flight = (0.367 + t * 0.012) % 2.45;
    const ax = pan + w * (1.15 - flight),
      ay = 84 + ((flight - 0.367) * w * 91) / tail;
    const trail = grad(g.createLinearGradient(ax, ay, ax + tail, ay - 91), [
      [0, silver, 0.51],
      [0.17, A, 0.35],
      [0.7, fog, 0.15],
      [1, silver, 0]
    ]);
    for (let i = 0; i < 2; i++) {
      const y = ay + i * 3;
      poly(g, [ax, y, ax + tail, y - 93, ax + tail, y - 88, ax, y + 0.88], trail);
    }
    light(g, ax, ay, 12 + 6 * max(0, sin(t * 4.4)) ** 14);
    causeway();
    const bx = pan + w * (0.006 * sin(t * 0.24) - 0.009 * steer + 0.021 * burst);
    g.drawImage(bridge, bx - pad, -pad);
    for (let i = 0; i < 7; i++) {
      const u = (i * 0.417 + t * 0.039) % 1;
      const x = left + (tx + span * 1.72 - left) * u;
      const y = deck + ((x - tx) * (sea - deck)) / (span * 1.52) - 6 * (1 - u * 0.77);
      light(g, x + bx, y, 13 * (1 - u * 0.63), 0.92);
    }
    for (const [x, y, s] of piers) light(g, x + bx, y, 43 * s, max(0, cos(t * 3.1)) ** 6);
    asphalt(distance, burst);
    for (const [d, j] of lamps) pole(d, j, burst);
    barrier(-1, distance, burst);
    barrier(1, distance, burst);
    glow(g, vanishing + 31, H - 1, phone ? 89 : 161, phone ? 21 : 34, A, 0.5);
    light(g, vanishing + 26, H, phone ? 15 : 24, 0.71);
    g.restore();
    g.drawImage(veil, 0, 0);
    rect(g, 0, 0, w, h, grainPattern);
    ctx.save();
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(stage, 0, 0, w, h);
    ctx.restore();
  };
};

export default riviera;
