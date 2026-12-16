import { markFeature } from '@boite/contracts';
import { cloud, disk, gradient, mix, paint, paperGrain, rng, saturate, sheet, tau } from '../drawing';

markFeature('boite-feature:draft-backdrop');

// Glass beads tracing a tilted epicycle. Depth controls scale, focus and
// the length of the phosphor trail. The central draft sits in the aperture.
/** @type {import('../drawing').SceneFactory} */
const echoes = ({ w, h, paper, ink, accent, dark, phone }) => {
  const { sin, cos, hypot, max, min, exp, abs } = Math;
  const ice = dark ? mix(ink, accent, 0.07) : paper,
    storm = dark ? paper : mix(ink, accent, 0.53);
  const frost = mix(ice, accent, 0.35);
  const scale = phone ? 0.72 : 1;
  const texture = sheet(242, 242, (c) => {
    c.translate(121, 121);
    cloud(c, 0, 0, 120, 120, accent, 0.24);
    cloud(c, 0, 0, 85, 85, accent, 0.51);
    cloud(c, 0, 0, 50, 50, accent, 0.75);
    cloud(c, 0, 0, 25, 25, ice, 0.65);
  });
  const mist = sheet(w, h, (c) => {
    cloud(c, w * 0.1, h * 0.11, w * 0.88, h * 0.62, accent, dark ? 0.21 : 0.12);
    cloud(c, w * 0.92, h * 0.94, 0.8 * w, h * 0.63, accent, dark ? 0.17 : 0.14);
    const r = rng(3321);
    c.save();
    c.translate(w * 0.57, -18);
    c.rotate(0.38);
    for (let i = 0; i < 38; i++) {
      const x = r() * w * 1.52 - w * 0.76;
      cloud(c, x, 0, r() ** 3 * 80 + 12, 100 + r() * 460, accent, r() * 0.057);
    }
    c.restore();
    for (let j = 0; j < 620; j++) {
      const x = w * r(),
        y = h * r();
      if (r() < 0.1) cloud(c, x, y, 9, 9, accent, 0.22 * r());
      disk(c, x, y, r() ** 3 * 1.02 + 0.31, ink, r() * 0.22);
    }
  });
  const sphere = sheet(192, 192, (c) => {
    c.translate(96, 96);
    function fill(a) {
      c.fillStyle = a;
      c.beginPath();
      c.arc(0, 0, 84, 0, tau);
      c.fill();
    }
    fill(
      gradient(c.createRadialGradient(7, 11, 0, 0, 0, 84), [
        [0, frost, 0.91],
        [0.27, accent, 0.92],
        [0.58, accent, 0.98],
        [0.82, storm, 0.87],
        [0.93, accent, 0.91],
        [1, frost, 0.97]
      ])
    );
    fill(
      gradient(c.createRadialGradient(-23, 33, 2, 0, 0, 86), [
        [0, ice, 0.96],
        [0.32, frost, 0.65],
        [0.63, accent, 0.03],
        [0.84, ice, 0.06],
        [1, ice, 0.4]
      ])
    );
    c.beginPath();
    c.arc(0, 0, 81, 0, tau);
    c.clip();
    cloud(c, 33, 61, 64, 28, ice, 0.93);
    for (let i = 0; i < 6; i++) {
      c.beginPath();
      c.ellipse(0, -32, 102, 69 + i * 1.6, -0.36, 0.74, 2.4);
      c.strokeStyle = paint(ice, 0.19 - i * 0.024);
      c.lineWidth = 1.6;
      c.stroke();
    }
    c.save();
    c.translate(-27, -46);
    c.rotate(-0.53);
    c.scale(1, 0.52);
    c.fillStyle = gradient(c.createLinearGradient(0, -44, 0, 45), [
      [0, ice, 0.93],
      [0.26, ice, 0.79],
      [1, ice, 0.02]
    ]);
    c.beginPath();
    c.ellipse(0, 0, 54, 46, 0, 0, tau);
    c.fill();
    c.restore();
    cloud(c, -43, -52, 21, 21, ice, 0.89);
    disk(c, -49, -51, 6, ice, 0.97);
    disk(c, 55, -32, 4, ice, 0.91);
  });
  const spark = rng(1379);
  const dust = Array.from({ length: phone ? 35 : 100 }, () => [spark(), spark(), spark(), spark(), spark()]);
  const shade = sheet(w, h, (c) => {
    c.save();
    c.translate(w * 0.5, phone ? 328 : 379);
    c.scale(phone ? 249 : 550, phone ? 194 : 213);
    c.fillStyle = gradient(c.createRadialGradient(0, 0, 0, 0, 0, 1.1), [
      [0, paper, 0.99],
      [0.56, paper, 0.98],
      [0.75, paper, 0.73],
      [0.99, paper, 0]
    ]);
    c.fillRect(-1.1, -1.1, 2.2, 2.2);
    c.restore();
    paperGrain(c, w, h, ink, paper, 730, 0.02);
  });
  const phase = [0.08, 0.55, 0.91, 1.39, 1.95, 2.95, 3.8, 4.27, 4.65, 5.25, 5.88];
  const sizes = [15, 20, 11, 43, 20, 14, 24, 12, 16, 30, 9];
  const arc = phone ? 187 : 500,
    rise = phone ? 250 : 276,
    mid = phone ? 322 : 360;
  const heads = [],
    traces = phase.map(() => Array.from({ length: 32 }, () => new Float32Array(4)));
  return function draw(c, t, p) {
    c.drawImage(mist, 0, 0);
    const yaw = 0.24 * sin(t * 0.4) + 0.47 * p.power * p.dx;
    const lean = 0.06 * cos(t * 0.27) + 0.14 * p.power * p.dy;
    const wave = sin(t * 0.19),
      spin = t * 0.44 + 0.15 * sin(t * 0.66);
    function point(f, i, past, out) {
      const a = f - past,
        theta = a * 2 + t * 0.38 + i * 0.12;
      const depth = sin(a + 0.23) + 0.27 * cos(theta);
      const rho = 1 + 0.101 * sin(theta + 0.31 * i) + 0.11 * wave * sin(3 * a + 0.18 * t);
      const scale3D = 1 + 0.06 * depth;
      const dx = cos(a) * arc * rho,
        dy = sin(a) * rise + (phone ? 22 : 47) * cos(theta + 1.3);
      let x = w * 0.5 + dx * scale3D + dy * yaw * 0.2,
        y = mid + dy * scale3D + dx * lean;
      const dist = hypot(p.x - x, p.y - y);
      const magnet = exp((-dist * dist) / (phone ? 17046 : 40800)) * p.power * 0.79;
      x += (p.x - x) * magnet;
      y += (p.y - y) * magnet;
      let force = 0;
      for (const tap of p.taps) {
        const u = x - tap.x,
          v = y - tap.y,
          d = hypot(u, v) + 1;
        const dt = tap.age - d / (490 * scale);
        if (dt > 0) {
          const energy = sin(5.5 * dt) * exp(-2.44 * dt - d / (w * 1.45));
          x += ((u / d) * 102 - (v / d) * 78) * scale * energy;
          y += ((v / d) * 102 + (u / d) * 78) * scale * energy;
          force += abs(energy);
        }
      }
      out[0] = x;
      out[1] = y;
      out[2] = (1 + depth * 0.26 + magnet * 0.22 + force * 0.44) * scale;
      out[3] = depth;
    }
    heads.length = 0;
    for (let i = 0; i < phase.length; i++) {
      const a = phase[i] + spin + 0.15 * sin(t * 0.63 + 0.51 * i);
      const trace = traces[i];
      for (let j = 0; j < trace.length; j++) point(a, i, j * 0.017, trace[j]);
      heads.push(i);
      const [x, y, z] = trace[0],
        s = sizes[i] * z;
      c.save();
      // Space the soft halos further apart to avoid accumulating rounding
      // errors in pale trails. Preserve their integrated opacity.
      for (let j = trace.length - 1; j > 0; j -= 5) {
        const [u, v] = trace[j];
        const energy = (1 - j / trace.length) ** 1.54;
        const radius = (0.57 + energy) * s * 3;
        c.globalAlpha = 1 - (1 - energy * (dark ? 0.36 : 0.22)) ** 2.5;
        c.drawImage(texture, u - radius, v - radius, radius * 2, radius * 2);
      }
      c.globalAlpha = 1;
      const [tx, ty] = trace.at(-1);
      function tail(width, tint, opacity) {
        c.beginPath();
        c.fillStyle = gradient(c.createLinearGradient(x, y, tx, ty), [
          [0, tint, opacity],
          [0.6, tint, opacity * 0.41],
          [1, tint, 0]
        ]);
        for (const sign of [1, -1]) {
          for (let j = 0; j < trace.length; j++) {
            const n = sign > 0 ? j : trace.length - 1 - j,
              prev = trace[max(0, n - 1)],
              next = trace[min(trace.length - 1, n + 1)];
            const dx = next[0] - prev[0],
              dy = next[1] - prev[1];
            const d = (sign * width * (1 - n / trace.length)) / max(1, hypot(dx, dy));
            c.lineTo(trace[n][0] - dy * d, trace[n][1] + dx * d);
          }
        }
        c.closePath();
        c.fill();
      }
      tail(s * 0.65, accent, 0.54);
      tail(s * 0.11 + 0.9, frost, 0.66);
      c.restore();
    }
    for (const [a, b, v, n, q] of dust) {
      const f = spin * (0.47 + q * 0.5) + a * tau,
        dx = cos(f) * (arc + 160 * (v - 0.5) * scale);
      const x = w / 2 + dx,
        y = mid + sin(f) * (rise + 173 * (n - 0.5) * scale) + dx * lean + 21 * cos(t * 0.24 + q * 7);
      const s = (1.34 + 0.87 * sin(t * 1.75 + q * 17)) * b * scale;
      disk(c, x, y, 0.36 + s, n > 0.6 ? accent : ink, 0.6);
      if (n > 0.7) cloud(c, x, y, 10, 10, accent, 0.52 * b);
    }
    heads.sort((i, j) => traces[i][0][3] - traces[j][0][3]);
    for (const i of heads) {
      const [x, y, z, depth] = traces[i][0],
        r = sizes[i] * z;
      const a = r * (3.46 + 0.33 * sin(0.89 * t + i));
      c.globalAlpha = 0.9 + 0.08 * depth;
      c.drawImage(texture, x - a, y - a, 2 * a, 2 * a);
      c.drawImage(sphere, x - r, y - r, 2 * r, 2 * r);
      const flare = 0.5 + 0.5 * cos(0.7 * t + i * 1.7);
      if (r > 14) {
        cloud(c, x - 0.17 * r, y - 0.25 * r, 3.7 * r, 1.3, ice, 0.36 * flare * saturate((r - 14) / 6));
        cloud(c, x - 0.17 * r, y - 0.25 * r, 3.1, 1.3 * r, ice, 0.31 * flare * saturate((r - 14) / 6));
      }
      c.globalAlpha = 1;
    }
    for (const tap of p.taps)
      if (tap.age < 1.46) {
        const radius = tap.age * scale * 490;
        c.beginPath();
        c.arc(tap.x, tap.y, radius, 0, tau);
        c.strokeStyle = paint(accent, 0.56 * (1 - tap.age / 1.46) ** 3);
        c.lineWidth = 2;
        c.stroke();
        c.strokeStyle = paint(accent, 0.105 * (1 - tap.age / 1.46) ** 3);
        c.lineWidth = 13;
        c.stroke();
      }
    c.drawImage(shade, 0, 0);
  };
};

export default echoes;
