import { markFeature } from '@boite/contracts';
import { cloud, disk, gradient, mix, paint, paperGrain, rng, saturate, sheet, tau } from '../drawing';

markFeature('boite-feature:draft-backdrop');

// Inflated four-ray emblems. Normals are baked once from a curved surface.
// The environment reflected by each pixel slides with the light and pointer.
/** @type {import('../drawing').SceneFactory} */
const chrome = ({ w, h, paper, ink, accent, dark, phone }) => {
  const { sin, cos, sqrt, hypot, max, exp, PI } = Math;
  const r = rng(332),
    lo = dark ? paper : ink,
    hi = dark ? ink : paper,
    k = phone ? 0.65 : 1;
  const silver = (f, a = 0) => mix(mix(lo, hi, f), accent, a);
  const glint = silver(0.98, 0.12),
    edge = silver(0.67, 0.24);
  const studio = [
    [0, 0.16, 0.29],
    [0.065, 0.76, 0.12],
    [0.107, 0.99, 0.1],
    [0.14, 0.28, 0.45],
    [0.16, 0.05, 0.19],
    [0.24, 0.29, 0.72],
    [0.29, 0.99, 0.12],
    [0.31, 0.95, 0.04],
    [0.327, 0.51, 0.25],
    [0.36, 0.45, 0.24],
    [0.43, 0.97, 0.014],
    [0.463, 1, 0.005],
    [0.471, 0.52, 0.45],
    [0.49, 0.18, 0.42],
    [0.503, 0.03, 0.07],
    [0.56, 0.1, 0.08],
    [0.612, 0.18, 0.52],
    [0.624, 0.68, 0.67],
    [0.64, 1, 0.064],
    [0.659, 0.98, 0.14],
    [0.687, 0.34, 0.22],
    [0.755, 0.09, 0.14],
    [0.823, 0.41, 0.42],
    [0.846, 0.85, 0.67],
    [0.875, 0.99, 0],
    [0.897, 0.59, 0.22],
    [0.98, 0.12, 0.19],
    [1, 0.16, 0.29]
  ];
  const lut = new Uint32Array(1024);
  const bytes = new Uint8ClampedArray(lut.buffer);
  for (let i = 1; i < studio.length; i++) {
    const [start, a, b] = studio[i - 1],
      [end, g, v] = studio[i];
    for (let j = Math.round(start * 1024); j < Math.round(end * 1024); j++) {
      const f = (j / 1024 - start) / (end - start),
        col = silver(a + (g - a) * f, b + (v - b) * f);
      bytes.set([...col, 255], j * 4);
    }
  }
  function metal(R, shape) {
    const n = 2 * R + 2;
    const obj = sheet(n, n),
      mat = obj.getContext('2d');
    const pic = mat.createImageData(n, n),
      dst = new Uint32Array(pic.data.buffer);
    const id = [],
      d = [],
      du = [],
      dv = [],
      e = [],
      rim = [];
    const height = (x, y) => {
      const X = hypot(x, 0.041),
        Y = hypot(y, 0.04);
      if (!shape) return sqrt(max(0, 1 - x * x - y * y));
      const f = (X + 0.252) * (Y + 0.232);
      const z = 0.302 - f;
      if (z <= 0) return 0;
      const bulge = exp(-6 * (x * x + y * y));
      return sqrt(z) * (0.28 + 0.26 * bulge + 0.095 * cos(x * 9 - y * 2.8) * sin(3 * y + 1)) + z * (0.12 + bulge * 0.4);
    };
    for (let j = 0; j < n; j++)
      for (let i = 0; i < n; i++) {
        let x = (i - R - 0.5) / R,
          y = (j - R - 0.5) / R;
        // Off-axis ridges catch long strips of light like folded foil.
        if (shape) {
          x -= 0.235 * y;
          y += 0.095 * x * x;
        }
        const z = height(x, y);
        if (!z) continue;
        const s = 0.012;
        const a = (height(x - s, y) - height(x + s, y)) / (2 * s),
          b = (height(x, y - s) - height(x, y + s)) / (2 * s);
        const nz = 1 / sqrt(a * a + b * b + 1),
          nx = a * nz,
          ny = b * nz;
        const u = 2 * nz * nx,
          v = 2 * nz * ny,
          q = 2 * nz * nz - 1;
        const flare = sin(3.43 * u + 1.6 * v - 0.2) * 0.034 + 0.058 * q - 0.032 * u + 0.025 * cos(6 * v + 2 * u);
        id.push(j * n + i);
        d.push((0.474 + v * 0.391 + flare) * 1024);
        du.push(172 * u + q * 59);
        dv.push(179 * q + v * 45);
        e.push(26 * cos(v * 5.4 - 3.1 * u));
        if (z < (shape ? 0.019 : 0.115)) rim.push(j * n + i);
      }
    const index = Int32Array.from(id),
      line = Float32Array.from(d),
      ux = Float32Array.from(du),
      vy = Float32Array.from(dv),
      eddy = Float32Array.from(e);
    return (a, b, t) => {
      const jitter = sin(0.96 * t);
      for (let j = 0; j < index.length; j++) dst[index[j]] = lut[Math.floor(line[j] + a * ux[j] + b * vy[j] + eddy[j] * jitter) & 1023];
      for (const j of rim) dst[j] = lut[327];
      mat.putImageData(pic, 0, 0);
      return obj;
    };
  }
  const star = metal(phone ? 139 : 204, true),
    ball = metal(phone ? 49 : 79, false),
    pearl = metal(27, false);
  const things = phone
    ? [
        [229, 527, 108, -0.23, 1],
        [114, 101, 68, -0.44, -1]
      ]
    : [
        [837, 641, 189, -0.32, 1],
        [251, 126, 140, -0.43, -1]
      ];
  const grains = Array.from({ length: phone ? 22 : 47 }, () => [r(), r(), r(), r()]);
  function ring(c, x, y, rx, ry, angle, tone, width, alpha, from = 0, to = tau) {
    c.strokeStyle = paint(tone, alpha);
    c.lineWidth = width;
    c.beginPath();
    c.ellipse(x, y, rx, ry, angle, from, to);
    c.stroke();
  }
  function sweep(c, x, y, sign, u, size, alpha) {
    c.save();
    c.translate(x, y);
    c.scale(size, sign * size);
    c.rotate(-0.16);
    c.beginPath();
    c.moveTo(-433, 13);
    c.bezierCurveTo(-207, -44, 4, -86, 261, -76);
    c.bezierCurveTo(552, -65, 219, -2, -135, 41);
    c.bezierCurveTo(206, -22, 436, -65, 186, -67);
    c.bezierCurveTo(-42, -70, -230, -31, -433, 13);
    c.fillStyle = paint(u, alpha);
    c.fill();
    c.restore();
  }
  const backdrop = sheet(w, h, (c) => {
    for (const [x, y, a, , sg] of things) {
      cloud(c, x, y, a * 2.55, a * 1.52, accent, dark ? 0.165 : 0.19);
      cloud(c, x + a * 0.24, y, a * 0.91, a * 0.8, ink, 0.095);
      const m = a / 195;
      sweep(c, x, y, 1, accent, m * 1.21, 0.68);
      sweep(c, x + 39 * m, y - 19 * m, 1, ink, m * 1.09, 0.51);
      for (const side of [-1, 1]) {
        for (let j = 0; j < 24; j++)
          for (let i = 0; i < 42; i++) {
            const px = (i - 20) * 7.6,
              py = (j - 11) * 7.6;
            const fade = 1 - ((px * px) / 25000 + (py * py) / 8300);
            const z = fade * (0.68 + 0.46 * sin(i * 0.157 - j * 0.18));
            if (z > 0) disk(c, x + m * (px + side * 220), y + m * (py - side * 68 - 0.2 * px), m * z * 3.1, sg > 0 ? accent : ink, 0.43);
          }
      }
      c.save();
      c.translate(x, y);
      c.scale(m, m);
      c.rotate(-0.26);
      // A pair of broken fan-shaped tracks, cut from one disc.
      for (let j = 0; j < 57; j++) {
        const start = j * 0.021 - 1.48;
        const length = 146 + (j % 8 === 0 ? 10 : 0);
        ring(c, 0, 0, length, length, 0, ink, j % 5 === 0 ? 9 : 4, 0.36, start, start + 0.008);
      }
      for (const [a0, a1, size, width] of [
        [0.06, 0.87, 154, 2.1],
        [-1.71, -0.6, 163, 1.3],
        [2.43, 3.8, 177, 0.86],
        [2.81, 3.32, 188, 11],
        [2.23, 3.64, 200, 1.2],
        [-1.7, -1.47, 151, 8]
      ]) {
        ring(c, 0, 0, size, size, 0, accent, width, 0.54, a0, a1);
      }
      for (let i = 0; i < 5; i++) ring(c, 0, 0, 222 + i * 27, 127 + i * 5, -0.05, ink, 0.94, 0.34, i * 0.094 - 0.1, 2.94 - i * 0.034);
      c.restore();
    }
    for (const [x, y, a, b] of grains) {
      const u = x * w,
        v = y * h;
      if (v > 0.235 * h && v < 0.69 * h) continue;
      disk(c, u, v, 0.57 + b * 1.5, ink, 0.36);
      if (a > 0.58) ring(c, u, v, 3 + b * 4, 3 + b * 4, 0, accent, 1, 0.58);
    }
    paperGrain(c, w, h, ink, paper, 674, 0.027);
  });
  function shine(c, x, y, a, u, alpha) {
    c.save();
    c.translate(x, y);
    c.rotate(-0.18);
    c.globalAlpha = alpha;
    cloud(c, 0, 0, a, a * 0.93, accent, 0.54);
    for (let i = 0; i < 2; i++) {
      c.scale(1, i ? -0.5 : 1);
      const len = i ? 0.42 : 1;
      c.beginPath();
      c.moveTo(-a * len, 0);
      c.quadraticCurveTo(-1, -1, 0, -0.72 * a * len);
      c.quadraticCurveTo(1, -1, a * len, 0);
      c.quadraticCurveTo(1, 1, 0, 0.72 * a * len);
      c.quadraticCurveTo(-1, 1, -a * len, 0);
      c.fillStyle = paint(u);
      c.fill();
      c.rotate(0.78);
    }
    c.restore();
  }
  function put(c, img, x, y, a, b, angle) {
    c.save();
    c.translate(x, y);
    c.rotate(angle);
    c.drawImage(img, -a, -b, a * 2, b * 2);
    c.restore();
  }
  const shade = sheet(w, h, (c) => {
    c.fillStyle = gradient(c.createLinearGradient(0, 0, 0, h), [
      [0, paper, 0],
      [0.224, paper, 0],
      [0.3, paper, 0.78],
      [0.37, paper, 0.995],
      [0.51, paper, 0.995],
      [0.59, paper, 0.47],
      [0.682, paper, 0],
      [1, paper, 0]
    ]);
    c.fillRect(0, 0, w, h);
  });
  return function draw(c, t, p) {
    c.drawImage(backdrop, 0, 0);
    const dx = p.dx * p.power,
      dy = p.dy * p.power;
    const kick = p.taps.reduce((q, a) => q + sin(5 * a.age) * exp(-a.age * 2.2), 0);
    const shineX = 0.32 * sin(0.51 * t) + dx * 0.43 + 0.29 * kick,
      shineY = 0.21 * cos(0.72 * t) + dy * 0.53;
    const jewel = star(shineX, shineY, t),
      sphere = ball(-shineX, shineY, t),
      bead = pearl(shineX, -shineY, t);
    for (const [x0, y0, R, spin, sg] of things) {
      const m = R / 195,
        tt = t * 0.37 * sg;
      const x = x0 + m * (8 * sin(0.64 * t) + 24 * dx),
        y = y0 + m * (12 * sin(tt) + 16 * dy);
      const a = spin + 0.088 * sin(tt + 0.9) + 0.09 * dy + 0.09 * kick;
      c.save();
      c.translate(x, y);
      c.rotate(a);
      c.scale(m, m);
      const orbital = gradient(c.createLinearGradient(-327, 0, 334, 0), [
        [0, edge, 0.24],
        [0.168, glint, 0.98],
        [0.27, accent],
        [0.39, lo],
        [0.48, glint],
        [0.64, edge],
        [0.71, hi],
        [0.83, lo],
        [0.85, accent],
        [0.974, glint],
        [1, ink, 0.33]
      ]);
      const depth = 56 + 14 * cos(tt + 0.8) + dy * 10;
      function halo(front) {
        const part = new Path2D();
        const b = front ? 0.072 : PI + 0.06;
        part.ellipse(0, 0, 324, depth, 0.073, b, b + PI);
        part.ellipse(0, 0, 324, depth - 12, 0.073, b + PI, b, true);
        part.closePath();
        c.fillStyle = orbital;
        c.fill(part);
        c.strokeStyle = paint(glint, 0.7);
        c.lineWidth = 1.35;
        c.stroke(part);
        ring(c, 0, 0, 348, depth + 6, 0.073, accent, 1.8, 0.93, b, b + PI);
      }
      halo(false);
      if (sg > 0) {
        put(c, jewel, 0, 0, 246 * (1 + kick * 0.05), 160, 0.035 + 0.07 * sin(tt * 1.1));
        put(c, jewel, -218, -116, 52, 48, 0.46 + tt * 0.4);
      } else {
        put(c, sphere, -23, 0, 112, 112, 0);
        put(c, jewel, 134, -24, 98, 93, 0.31 + tt * 0.37);
      }
      halo(true);
      for (let j = 0; j < 5; j++) {
        const phase = tt * 0.84 + j * 1.34 + 0.42;
        c.globalAlpha = saturate((sin(phase) + 0.36) * 3);
        if (!c.globalAlpha) continue;
        const radius = 284 + 18 * sin(phase * 1.8 + j),
          size = 9 + 9 * (sin(j * 3.2 + phase) + 1);
        put(c, bead, radius * cos(phase), 112 * sin(phase), size, size, 0);
      }
      c.restore();
      const f = sin(t * 1.43 + sg * 3) ** 6;
      shine(c, x + R * (sg > 0 ? 0.29 : -0.47), y - R * 0.29, m * (23 + 49 * f), glint, 0.72 + f * 0.28);
      shine(c, x - R * 0.64, y + R * 0.21, m * (42 - 18 * f), glint, 0.96);
    }
    c.drawImage(shade, 0, 0);
    for (const a of p.taps) {
      if (a.age >= 1.35) continue;
      for (let i = 0; i < 7; i++) {
        const t = (i * tau) / 7,
          r = (1 - exp(-a.age * 4)) * k * (46 + 10 * (i % 3));
        shine(c, a.x + r * cos(t), a.y + r * sin(t), (1 - a.age / 1.35) * k * 18, ink, 1 - a.age / 1.35);
      }
    }
  };
};

export default chrome;
