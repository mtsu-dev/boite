import { markFeature } from '@boite/contracts';
import { cloud, gradient, mix, paint, paperGrain, rng, sheet, tau } from '../drawing';

markFeature('boite-feature:draft-backdrop');

// A pair of continuous ruled surfaces. The filaments share moving ribs.
// Their density and specular lines come from the twist of the cross-section.
/** @type {import('../drawing').SceneFactory} */
const silk = ({ w, h, paper, ink, accent, phone }) => {
  const r = rng(1134),
    glint = mix(ink, accent, 0.54);
  const threads = Array.from({ length: phone ? 30 : 47 }, () => [r() * 2 - 1, r(), r()]);
  const fog = sheet(w, h, (c) => {
    cloud(c, w * 0.16, 0, w * 0.7, phone ? 225 : 255, accent, 0.108);
    cloud(c, w * 0.84, h * 0.88, w * 0.55, phone ? 145 : 242, accent, 0.12);
    paperGrain(c, w, h, ink, paper, 902, 0.012);
  });
  // Accumulate opacity, then colour the weave once. Low-alpha RGB blends on
  // an eight-bit canvas otherwise drift away from the theme's single hue.
  const fibers = sheet(w, Math.ceil(h * 0.49)),
    matte = fibers.getContext('2d');
  const solid = paint(ink);
  const edges = [-1, -0.988, -0.941, -0.872, -0.42, 0.372, 0.775, 0.91, 0.975, 0.996];
  const n = phone ? 28 : 40;
  const arr = Array.from({ length: n + 1 }, () => new Float64Array(6));
  const gx = new Float64Array(n + 1),
    gy = new Float64Array(n + 1);
  function line(c, q, width, alpha, color) {
    const qq = q * q;
    for (let j = 0; j <= n; j++) {
      const a = arr[j];
      gx[j] = a[0] + q * a[1] + qq * a[2];
      gy[j] = a[3] + q * a[4] + qq * a[5];
    }
    c.globalAlpha = alpha;
    c.lineWidth = width;
    c.strokeStyle = color;
    c.beginPath();
    c.moveTo(gx[0], gy[0]);
    for (let j = 1; j < n; j++) {
      c.quadraticCurveTo(gx[j], gy[j], (gx[j] + gx[j + 1]) * 0.5, (gy[j] + gy[j + 1]) * 0.5);
    }
    c.lineTo(gx[n], gy[n]);
    c.stroke();
  }
  function veil(c, t, p, side, far) {
    const bottom = side === 1,
      scale = phone ? 0.72 : 1;
    const tc = t * 0.23 + far * 2.9 + side * 0.66;
    const base = bottom ? (phone ? 568 : 692) : phone ? 97 : 85;
    const ratio = (phone ? 0.66 : 1) * (far ? 0.92 : 1.08);
    const x0 = bottom ? 1 : 0;
    for (let j = 0; j <= n; j++) {
      const u = (j / n) * 1.31 - 0.155,
        s = u * tau;
      const x = w * (x0 - side * u);
      const turn = 1.19 * s + 0.3 * Math.sin(tc * 1.31 + 0.8 * s) + 0.29 * tc + far * 1.31 + side * 0.84;
      const dy = Math.sin(0.91 * s - 0.73 + Math.sin(tc) * 0.88) * 69 + Math.sin(s * 1.52 + 0.58 * tc + far * 0.87) * 20;
      const y = base + side * ratio * (dy - 13 + (0.5 - u) * 48) + far * side * 20;
      const dist = Math.exp(-(((p.x - x) / (w * 0.186)) ** 2 + ((p.y - y) / (170 * scale)) ** 2));
      const pull = dist * p.power;
      let wave = 0;
      for (const a of p.taps) {
        const d = Math.abs(x - a.x) - a.age * 175;
        wave += Math.sin(0.034 * d) * Math.exp(-((d * d) / 12400 + (a.y - y) ** 2 / 58000 + a.age * 1.6)) * 25;
      }
      const spin = turn - 0.8 * pull,
        span = (70 + 19 * Math.sin(0.63 * s + tc)) * (far ? 0.89 : 1);
      const z = arr[j];
      z[0] = x;
      z[1] = Math.sin(turn * 1.2 + tc * 0.21) * w * 0.042;
      z[2] = Math.cos(turn) * w * 0.016;
      z[3] = y + ((p.y - y) * 0.57 - 24 * side) * pull + wave * ratio;
      z[4] = side * ratio * span * Math.cos(spin) * 1.13;
      z[5] = side * ratio * 44 * Math.sin(0.84 * s + tc * 0.42 + far * 1.86);
    }
    const crest = 0.48 + 0.38 * Math.sin(0.72 * tc + side),
      energy = far ? 0.43 : 1;
    const strand = gradient(c.createLinearGradient(0, 0, w, 0), [
      [0, accent, 0.34],
      [crest * 0.55, accent, 0.7],
      [crest, glint, 0.94],
      [crest + (1 - crest) * 0.45, accent, 0.73],
      [1, accent, 0.36]
    ]);
    const light = gradient(c.createLinearGradient(0, 0, w, 0), [
      [0, ink, 0.18],
      [Math.max(0, crest - 0.13), accent, 0.77],
      [crest, glint, 0.98],
      [Math.min(1, crest + 0.16), accent, 0.72],
      [1, ink, 0.26]
    ]);
    const offset = bottom ? h - fibers.height : 0;
    matte.clearRect(0, 0, w, fibers.height);
    matte.save();
    matte.translate(0, -offset);
    for (let i = 0; i < 72; i++) {
      const q = (i / 71) * 2 - 1,
        shine = (0.5 + 0.5 * Math.cos(q * 8.15 + Math.sin(tc))) ** 8;
      line(matte, q, 4.8 * scale, energy * (0.044 + 0.106 * shine + 0.04 * q * q), solid);
    }
    for (const [q, a, b] of threads) line(matte, q, 0.46 + a * 0.6, energy * (0.064 + b * 0.25), solid);
    matte.globalAlpha = 1;
    matte.globalCompositeOperation = 'source-in';
    matte.fillStyle = strand;
    matte.fillRect(0, offset, w, fibers.height);
    matte.restore();
    c.drawImage(fibers, 0, offset);
    for (const q of edges) {
      const alpha = energy * (0.17 + 0.47 * Math.pow(Math.abs(q), 7));
      line(c, q, 3.7 * scale, alpha * 0.136, strand);
      line(c, q, q === -1 ? 1.35 : 0.84, alpha, light);
    }
    c.globalAlpha = 1;
  }
  const calm = sheet(w, h, (k) => {
    const a = phone ? 0.224 : 0.21,
      b = phone ? 0.627 : 0.656;
    k.fillStyle = gradient(k.createLinearGradient(0, 0, 0, h), [
      [0, paper, 0.05],
      [a - 0.063, paper, 0],
      [a + 0.09, paper, 0.94],
      [0.43, paper, 0.97],
      [b - 0.11, paper, 0.89],
      [b + 0.05, paper, 0],
      [1, paper, 0.015]
    ]);
    k.fillRect(0, 0, w, h);
  });
  return function draw(c, t, p) {
    c.drawImage(fog, 0, 0);
    for (const side of [-1, 1]) {
      veil(c, t, p, side, 1);
      veil(c, t, p, side, 0);
    }
    c.drawImage(calm, 0, 0);
  };
};

export default silk;
