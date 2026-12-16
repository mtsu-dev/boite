import { markFeature } from '@boite/contracts';
import { disk, mix, paint, paperGrain, saturate, sheet, softCentre, tau, wrap } from '../drawing';

markFeature('boite-feature:draft-backdrop');

// Rows of moving soundings. The apparent slope is the projected elevation
// of one height field sampled from near to far, with a second bank overhead.
/** @type {import('../drawing').SceneFactory} */
const swell = ({ w, h, paper, ink, accent, phone }) => {
  const s = phone ? 0.72 : 1,
    cols = phone ? 68 : 112,
    rows = 26,
    rowPaint = Array.from({ length: rows }, (_, j) => mix(ink, accent, 0.37 + 0.6 * Math.sin(0.42 * j) ** 2));
  const a = new Float64Array(cols + 1),
    b = new Float64Array(cols + 1);
  const grit = sheet(w, h, (c) => {
    paperGrain(c, w, h, ink, paper, 111, 0.015);
  });
  return function draw(c, t, p) {
    c.drawImage(grit, 0, 0);
    const phase = t * 0.59;
    for (const top of [true, false]) {
      const sign = top ? 1 : -1,
        start = top ? (phone ? 119 : 145) : phone ? 501 : 633;
      for (let j = 0; j < rows; j++) {
        const q = j / (rows - 1),
          depth = q * q * 0.53 + q * 0.47;
        const baseline = start - sign * depth * (phone ? 179 : 224);
        const response = saturate((top ? 1 - p.y / h : p.y / h) * 2 - 0.54);
        const path = new Path2D();
        for (let i = 0; i <= cols; i++) {
          const u = (i / cols - 0.5) * (1 + 0.44 * depth) + 0.5,
            x = u * w;
          const z = depth * 4.6 - 0.42 * phase,
            k = top ? u : 1 - u;
          const relief =
            Math.sin(k * 7.4 + z + phase * 0.95) * 39 + Math.cos(k * 11.7 - z * 0.96 - 0.43 * phase) * 29 + Math.sin(k * 3.4 + phase - z) * 21;
          const d = (x - p.x) / (phone ? 72 : 120),
            g = (depth - 0.42) * 2;
          const bulge = 100 * p.power * response * Math.exp(-d * d - g * g) * (0.8 + 0.24 * Math.cos(phase * 3 - 5 * d));
          const y = baseline + sign * s * (relief + bulge);
          a[i] = x;
          b[i] = y;
          path.lineTo(x, y);
        }
        const tone = rowPaint[j];
        c.strokeStyle = paint(tone, (0.085 + 0.28 * depth) * (j % 6 === 0 ? 1.71 : 0.72));
        c.lineWidth = j % 6 === 0 ? 1.1 : 0.76;
        c.stroke(path);
        c.fillStyle = paint(tone, 0.32 + 0.44 * depth);
        c.beginPath();
        for (let i = 0; i <= cols; i++) {
          if (a[i] < -4 || a[i] > w + 4) continue;
          const size = (0.92 + 1.79 * depth) * (j % 6 === 0 ? 1.22 : 1) * s;
          c.moveTo(a[i] + size, b[i]);
          c.arc(a[i], b[i], size, 0, tau);
        }
        c.fill();
        if (j % 5 === 1) {
          const q = wrap(t * 0.076 + j * 0.32 + 0.36, 1),
            pos = (cols + 16) * (top ? q : 1 - q) - 8,
            size = (1 + 1.6 * depth) * s;
          for (let i = Math.max(0, Math.floor(pos) - 6); i <= Math.min(cols, Math.ceil(pos) + 6); i++) {
            const bright = saturate(1 - Math.abs(i - pos) / 6);
            if (bright) disk(c, a[i], b[i], size * (1 + 0.7 * bright), accent, bright * 0.93);
          }
        }
      }
    }
    softCentre(c, w, paper, phone);
  };
};

export default swell;
