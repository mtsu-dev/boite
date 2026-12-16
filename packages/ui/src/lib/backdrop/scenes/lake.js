import { markFeature } from '@boite/contracts';
import { cloud, disk, gradient, mix, paint, paperGrain, rng, sheet, tau, wrap } from '../drawing';

markFeature('boite-feature:draft-backdrop');

// The shore is engraved once. Each row of water looks at the opposite bank
// through two waves travelling in different directions.
/** @type {import('../drawing').SceneFactory} */
const lake = ({ w, h, paper, ink, accent, dark, phone }) => {
  const r = rng(4139),
    shore = phone ? 553 : 650,
    sx = w * (phone ? 0.715 : 0.735),
    sy = shore - (phone ? 72 : 84);
  const houseX = w * (phone ? 0.244 : 0.31),
    houseY = shore - (phone ? 9 : 16),
    sunR = phone ? 33 : 51;
  const light = mix(accent, ink, 0.42),
    cold = mix(accent, ink, 0.36),
    tone = (f) => mix(paper, cold, f);
  const silhouette = dark ? paper : mix(ink, accent, 0.24);
  const stone = (f) => (dark ? tone(f) : mix(paper, mix(ink, accent, 0.37), 0.86 - 1.42 * f));
  const cabinLight = dark ? light : mix(paper, accent, 0.25);
  const bank = sheet(w, shore, (c) => {
    const rect = (x, y, b, d, v, a = 1) => {
      c.fillStyle = paint(v, a);
      c.fillRect(x, y, b, d);
    };
    function path(arr, v, a = 1) {
      c.beginPath();
      for (const [x, y] of arr) c.lineTo(x, y);
      c.closePath();
      c.fillStyle = paint(v, a);
      c.fill();
    }
    c.fillStyle = gradient(c.createLinearGradient(0, 0, 0, shore), [
      [0, tone(0.1)],
      [0.31, paper],
      [0.7, paper],
      [0.81, tone(0.075)],
      [0.96, mix(paper, accent, 0.53)],
      [1, tone(0.83)]
    ]);
    c.fillRect(0, 0, w, shore);
    cloud(c, w * 0.17, 0, w * 0.5, 195, accent, 0.09);
    cloud(c, sx, sy, sunR * 5, sunR * 2.7, accent, 0.23);
    for (let j = 0; j < (phone ? 85 : 180); j++) {
      const x = r() * w,
        y = r() ** 1.5 * 205;
      disk(c, x, y, 0.3 + r() * 0.72, ink, r() * 0.34 * (1 - y / 280));
    }
    disk(c, sx, sy, sunR, accent, 0.94);
    disk(c, sx, sy, sunR, ink, dark ? 0.12 : 0.04);
    c.strokeStyle = paint(accent, 0.24);
    c.lineWidth = 0.85;
    c.beginPath();
    c.arc(sx, sy, sunR * 1.12, -2.74, -0.45);
    c.stroke();
    for (let j = 0; j < 20; j++) {
      const y = sy + (r() - 0.23) * sunR * 1.2;
      rect(sx - sunR * 1.45 + r() * sunR * 2.85, y, sunR * (0.1 + r()), 0.6 + r() * 1.25, paper, r() * 0.19);
    }
    function fir(x, y, len, v) {
      c.save();
      c.translate(x, y);
      c.rotate((r() - 0.5) * 0.084);
      rect(-0.011 * len, -len, 0.022 * len, len + 2, v);
      for (const side of [-1, 1]) {
        c.beginPath();
        c.moveTo(0, -len * 1.04);
        for (let j = 0; j < 23; j++) {
          const f = 0.07 + j * 0.039,
            q = side * (0.018 + f * 0.139) * (0.57 + r() * 0.68) * len,
            Y = len * (f - 1);
          c.lineTo(q * 0.27, Y - len * 0.074);
          c.lineTo(q, Y + len * 0.025);
          c.lineTo(q * 0.42, Y + 0.008 * len);
          c.lineTo(q * 0.68, Y + 0.031 * len);
          c.lineTo(0, Y);
        }
        c.lineTo(0, 0);
        c.fillStyle = paint(v);
        c.fill();
      }
      c.restore();
    }
    function rock(points, brightness, bump, trees = 0, crags = false) {
      const pts = points.map(([x, y]) => [x * w, shore - y * (phone ? 0.77 : 1)]),
        ridge = [];
      function halve(a, b) {
        const gap = b[0] - a[0];
        if (gap < 2) {
          ridge.push(a);
          return;
        }
        const h = [a[0] + gap * 0.5, (a[1] + b[1]) * 0.5 + (r() - 0.5) * Math.pow(gap, 0.74) * bump];
        halve(a, h);
        halve(h, b);
      }
      for (let i = 1; i < pts.length; i++) halve(pts[i - 1], pts[i]);
      ridge.push(pts.at(-1));
      const mount = new Path2D();
      mount.moveTo(-2, shore);
      for (const [x, y] of ridge) mount.lineTo(x, y);
      mount.lineTo(w + 1, shore);
      mount.closePath();
      c.fillStyle = gradient(c.createLinearGradient(0, shore - 132, 0, shore), [
        [0, stone(brightness * 0.72)],
        [1, stone(brightness * 1.1)]
      ]);
      c.fill(mount);
      if (crags) {
        c.save();
        c.clip(mount);
        for (let j = 5; j < ridge.length - 6; j += 3) {
          const [x, y] = ridge[j],
            sign = x < sx ? 1 : -1;
          if ((ridge[j + 4][1] - ridge[j - 4][1]) * sign < 1) continue;
          const z = r() * (shore - y) * 0.57;
          path(
            [
              [x - 3, y - 2],
              [x + 6, y - 2],
              [x - sign * 5, y + z * 0.33],
              [x + sign * 3, y + z * 0.22],
              [x - sign * (z * 0.5), y + z]
            ],
            cabinLight,
            0.03 + r() * 0.09
          );
        }
        c.restore();
      }
      if (trees)
        for (const [x, y] of ridge) {
          if (r() > 0.12 && y < shore - 1) fir(x, y + 3, (4 + (shore - y) * (0.16 + 0.48 * r())) * trees, stone(brightness * 0.81));
        }
    }
    rock(
      [
        [0, 161],
        [0.104, 117],
        [0.21, 135],
        [0.29, 102],
        [0.432, 122],
        [0.49, 94],
        [0.606, 110],
        [0.73, 45],
        [0.8, 61],
        [0.895, 129],
        [0.934, 121],
        [1, 158]
      ],
      0.405,
      0.97,
      0,
      true
    );
    rock(
      [
        [0, 114],
        [0.082, 134],
        [0.146, 90],
        [0.268, 64],
        [0.36, 88],
        [0.46, 74],
        [0.51, 84],
        [0.63, 52],
        [0.743, 31],
        [0.82, 61],
        [0.92, 84],
        [1, 126]
      ],
      0.284,
      0.88,
      0.15,
      true
    );
    rock(
      [
        [0, 118],
        [0.185, 69],
        [0.243, 74],
        [0.381, 41],
        [0.474, 55],
        [0.616, 24],
        [0.687, 22],
        [0.74, 9],
        [0.858, 52],
        [0.908, 59],
        [1, 84]
      ],
      0.175,
      0.55,
      0.44
    );
    rock(
      [
        [0, 69],
        [0.11, 43],
        [0.222, 32],
        [0.41, 16],
        [0.58, 0],
        [0.698, 0],
        [0.808, 18],
        [0.936, 50],
        [1, 57]
      ],
      0.082,
      0.36,
      0.78
    );
    const cx = houseX,
      cy = houseY;
    c.save();
    c.translate(cx, cy);
    if (phone) c.scale(0.69, 0.69);
    const wall = stone(0.045);
    rect(-37, -22, 65, 25, wall);
    rect(-9, -42, 6, 17, silhouette);
    path(
      [
        [-43, -19],
        [-21, -38],
        [16, -38],
        [36, -19]
      ],
      silhouette
    );
    path(
      [
        [-41, -20],
        [-21, -38],
        [16, -38],
        [-1, -20]
      ],
      stone(0.112)
    );
    path(
      [
        [-5, -20],
        [16, -39],
        [36, -20],
        [32, -20],
        [16, -34],
        [0, -20]
      ],
      stone(0.21)
    );
    rect(-20, -38, 37, 1.3, accent, 0.58);
    for (const x of [-32, -25, -14, -7, 7, 15, 23]) {
      rect(x, -16, 4.4, 9, cabinLight, 0.98);
      rect(x, -12, 4.4, 1, silhouette, 0.4);
    }
    rect(14, -26, 4, 5, accent, 0.69);
    rect(-39, 0, 72, 5, silhouette);
    for (let i = 0; i < 6; i++) rect(-36 + i * 13, 3, 2, 16, silhouette);
    cloud(c, 7, -10, 62, 27, accent, 0.19);
    c.restore();
    rock(
      [
        [0, 42],
        [0.096, 23],
        [cx / w - 0.055, shore - cy + 1],
        [cx / w + 0.045, shore - cy - 1],
        [cx / w + 0.083, 6],
        [0.51, 0],
        [0.75, 0],
        [0.866, 3],
        [0.952, 12],
        [1, 28]
      ],
      0.018,
      0.12
    );
    for (const [u, L] of [
      [0.009, 183],
      [0.048, 95],
      [0.073, 136],
      [0.108, 85],
      [0.155, 58],
      [0.18, 68],
      [0.87, 55],
      [0.915, 96],
      [0.956, 132],
      [0.99, 169]
    ]) {
      const a = phone ? 0.49 : 1;
      fir(w * u, shore - 3, L * a, silhouette);
      fir(w * u - 12, shore - 3, L * 0.57 * a, silhouette);
    }
    for (let j = 0; j < 110; j++) {
      const x = r() * w;
      rect(x, shore - 1 - r() * 2, 4 + r() * 24, 1, tone(0.28), r() * 0.5);
    }
    paperGrain(c, w, shore, ink, paper, 321, 0.038);
  });
  const spark = Array.from({ length: phone ? 198 : 520 }, () => [r(), r() ** 1.4, r(), r(), r()]);
  const stars = Array.from({ length: phone ? 6 : 14 }, () => [r() * w, 15 + r() * 169, r(), r()]);
  const birds = phone
    ? [
        [0, 0, 6],
        [34, -16, 10],
        [66, -5, 6],
        [84, 6, 4],
        [114, 12, 4]
      ]
    : [
        [0, 0, 9],
        [39, -17, 13],
        [80, -25, 17],
        [128, -12, 10],
        [164, 1, 7],
        [194, 15, 6],
        [245, 21, 5]
      ];
  const sp = phone ? 76 : 169,
    deep = h - shore;
  const shade = sheet(w, deep, (c) => {
    c.fillStyle = gradient(c.createLinearGradient(0, 0, 0, deep), [
      [0, paper, 0.18],
      [0.22, paper, 0.31],
      [0.69, paper, 0.62],
      [1, paper, 0.81]
    ]);
    c.fillRect(0, 0, w, deep);
    paperGrain(c, w, deep, ink, paper, 891, 0.02);
  });
  const rows = Array.from({ length: deep }, () => r() - 0.5);
  return function draw(c, t, p) {
    c.drawImage(bank, 0, 0);
    for (const [x, y, a, b] of stars) {
      const glint = (0.5 + 0.5 * Math.sin(a * 50 + t * 1.4)) ** 6;
      disk(c, x, y, 0.9 + b, accent, 0.08 + glint * 0.79);
      if (b > 0.5) {
        c.fillStyle = paint(accent, glint * 0.36);
        c.fillRect(x - 4, y - 0.5, 8, 1);
        c.fillRect(x - 0.5, y - 4, 1, 8);
      }
    }
    const lead = wrap(sp + 315 + t * (phone ? 10 : 21), w + 380) - 315;
    for (let i = 0; i < birds.length; i++) {
      const [off, row, size] = birds[i],
        x = lead + off - 24,
        y = (phone ? 112 : 129) + row + Math.sin(0.023 * x + 0.3 * t) * 6;
      const dy = Math.sin(t * (3.25 + i * 0.23) + i * 2) * 0.36 - 0.19;
      const react = Math.exp(-((p.x - x) ** 2 + (p.y - y) ** 2) / 11400) * p.power;
      c.save();
      c.translate(x, y - react * 23);
      c.rotate(0.15 * Math.cos(i * 3 + 0.4 * t) - 0.28 * react);
      c.scale(size, size);
      c.fillStyle = paint(cold, 0.49 + size * 0.018);
      c.beginPath();
      c.moveTo(-1, dy);
      c.quadraticCurveTo(-0.45, dy - 0.14, 0, -0.045);
      c.quadraticCurveTo(0.47, dy - 0.25, 1, dy + 0.036);
      c.quadraticCurveTo(0.5, dy - 0.04, 0.08, 0.15);
      c.lineTo(-0.08, 0.15);
      c.quadraticCurveTo(-0.56, dy - 0.01, -1, dy);
      c.fill();
      c.restore();
    }
    for (let i = 0; i < 26; i++) {
      const f = wrap(i / 26 + t * 0.13, 1),
        k = phone ? 0.69 : 1;
      const x = houseX - 6 * k + f * 32 * k + Math.sin(7 * f + t) * f * 5;
      disk(c, x, houseY - k * (42 + f * 49), (0.7 + f * 5) * k, ink, 0.06 * (1 - f));
    }
    const clicks = p.taps.filter((a) => a.y >= shore - 32);
    for (let y = 0; y < deep; y++) {
      const z = y / deep,
        swirl = Math.sin(y * 0.34 + 1.12 * t) + Math.cos(y * 1.32 - 0.79 * t) * 0.46 + Math.sin(y * 0.131 - 1.6 * t) * 0.38;
      const a = (swirl + rows[y]) * (1.9 + z * 13);
      const at = Math.round(Math.max(0, y * (0.86 + 0.018 * swirl) + (2 + z * 6) * (swirl + rows[y])));
      c.drawImage(bank, 0, shore - 1 - at, w, 1, a - 30, shore + y, w + 60, 1);
    }
    c.drawImage(shade, 0, shore);
    for (const [u, d, q, b, s] of spark) {
      const y = shore + deep * d;
      const glint = (0.5 + 0.5 * Math.sin(t * (0.7 + q * 1.6) + b * 38)) ** 2;
      const x = w * u + Math.sin(t + q * 78) * (2 + d * 6);
      const path = Math.exp(-Math.pow((x - sx) / (sunR * (0.55 + d * 1.3)), 2));
      c.fillStyle = paint(path > 0.3 ? light : accent, (0.06 + 0.34 * glint) * (0.56 + path * 1.9) * (1 - d * 0.8));
      c.fillRect(x, y, 1 + q * (14 + 12 * d), 0.42 + s * 1.16);
    }
    for (const [i, x] of [sx, houseX].entries()) {
      for (let j = 0; j < 44; j++) {
        const z = (j / 44) ** 1.37,
          scale = phone ? 0.68 : 1;
        const alpha = (0.5 + 0.5 * Math.sin(t * (0.6 + (j % 4) * 0.4) + j * 13.9)) ** 2;
        c.fillStyle = paint(i ? cabinLight : light, alpha * 0.65 * (1 - z));
        c.fillRect(x + (Math.sin(74 * j + 0.6 * t) * (0.54 + z) * 25 - 6) * scale, shore + z * deep * 0.95, scale * (4 + alpha * 13), 1.2);
      }
    }
    c.save();
    c.beginPath();
    c.rect(0, shore, w, deep);
    c.clip();
    if (p.power > 0.01 && p.y > shore) {
      for (let i = 0; i < 2; i++) {
        const phase = wrap(t * 0.72 + i / 2, 1);
        const span = (phone ? 31 : 47) * phase + 3;
        c.strokeStyle = paint(light, 0.54 * p.power * Math.sin(Math.PI * phase));
        c.lineWidth = 1.3;
        c.beginPath();
        c.ellipse(p.x, p.y, span, span * 0.24, 0, 0, tau);
        c.stroke();
      }
    }
    for (const a of clicks) {
      for (let i = 0; i < 4; i++) {
        const e = a.age - 0.21 * i;
        if (e <= 0 || e >= 3) continue;
        const size = 86 * Math.pow(e, 0.72) * (phone ? 0.52 : 1);
        c.strokeStyle = paint(light, 0.78 * (1 - e / 3) ** 2);
        c.lineWidth = 1.6;
        c.beginPath();
        c.ellipse(a.x, a.y, size, size * 0.24, 0, 0, tau);
        c.stroke();
      }
    }
    c.restore();
  };
};

export default lake;
