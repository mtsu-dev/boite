import { markFeature } from '@boite/contracts';
import { cloud, disk, gradient, mix, paint, paperGrain, rng, saturate, sheet, tau, wrap } from '../drawing';

markFeature('boite-feature:draft-backdrop');

// A field of memory blocks seen from a drifting camera. Distances are
// measured on the ground, so highlights travel from one tower to the next.
/** @type {import('../drawing').SceneFactory} */
const memory = ({ w, h, paper, ink, accent, dark, phone }) => {
  const { abs, sin, cos, min, max, exp, PI, floor, hypot } = Math;
  const random = rng(1902),
    k = phone ? 0.59 : 1,
    cy = phone ? 579 : 662;
  const frost = mix(ink, accent, dark ? 0.42 : 0.65),
    light = dark ? mix(ink, accent, 0.13) : paper;
  const slate = mix(ink, accent, 0.33);
  const towers = [],
    floaters = [];
  const pitch = 83,
    focus = 1100;
  for (let j = -16; j <= 9; j++)
    for (let i = -16; i <= 15; i++) {
      const x = i * pitch,
        z = j * pitch;
      const gap = (sin(i * 1.27 + 0.41 * j) * cos(0.78 * j) + 0.9) * 0.22;
      if (random() < 0.43 - gap) continue;
      const a = random(),
        distance = x * 0.82 - z * 0.57;
      const tall = abs(distance) > 470 ? 0.41 : 0.1;
      const height = 26 + random() * 54 + a ** 3 * (125 + 220 * tall) + (random() < tall ? random() * 181 : 0);
      towers.push({ x, z, r: 10 + random() * 19, height, shine: random(), phase: random() * tau, wait: random() });
    }
  for (let i = 0; i < 53; i++) floaters.push([random(), random(), random(), random(), random(), random()]);
  // Repeating cloud layers use smooth lattice noise with narrow, bright ridges.
  function mist(seed, n, m, density, tint) {
    const rnd = rng(seed),
      s = 384,
      l = 212,
      noise = new Float32Array(s * l);
    for (let p = 0; p < 6; p++) {
      const nx = n << p,
        ny = m << p,
        r = new Float32Array(nx * ny);
      for (let i = 0; i < r.length; i++) r[i] = rnd() - 0.5;
      let j = 0;
      for (let y = 0; y < l; y++) {
        const v = (y * ny) / l,
          iy = floor(v),
          b = iy * nx,
          d = ((iy + 1) % ny) * nx;
        let fy = v - iy;
        fy *= fy * (3 - 2 * fy);
        for (let x = 0; x < s; x++) {
          const u = (x * nx) / s,
            i = floor(u),
            a = (i + 1) % nx;
          let fx = u - i;
          fx *= fx * (3 - 2 * fx);
          const u0 = r[b + i] * (1 - fx) + r[b + a] * fx,
            u1 = r[d + i] * (1 - fx) + r[d + a] * fx;
          noise[j++] += ((1 - fy) * u0 + fy * u1) * 0.52 ** p;
        }
      }
    }
    const img = sheet(s, l, (c) => {
      const src = c.createImageData(s, l);
      for (let i = 0, j = 0; i < noise.length; i++, j += 4) {
        const f = saturate((noise[i] + 0.37) * 1.14);
        src.data[j] = tint[0];
        src.data[j + 1] = tint[1];
        src.data[j + 2] = tint[2];
        src.data[j + 3] = 255 * density * f * f;
      }
      c.putImageData(src, 0, 0);
    });
    return (c, tx, ty, W, H) => {
      const x = -wrap(tx, W);
      c.drawImage(img, x, ty, W + 1, H);
      c.drawImage(img, x + W, ty, W + 1, H);
    };
  }
  const far = mist(6543, 6, 3, 0.43, accent),
    plume = mist(345, 5, 4, 0.33, slate);
  const smoke = mist(533, 4, 4, 0.44, accent);
  const ether = sheet(w, h, (c) => {
    cloud(c, w * 0.48, h * 0.75, w * 0.79, 385, accent, dark ? 0.48 : 0.35);
    cloud(c, w * 0.76, h * 0.87, w * 0.55, 188, frost, 0.24);
    cloud(c, w * 0.19, h * 0.18, w * 0.53, 320, accent, 0.17);
    for (let i = 0; i < 80; i++) {
      const x = random() * w;
      cloud(c, x, cy, random() ** 2 * 37 + 3, 130 + random() ** 2 * 609, accent, random() * 0.086);
    }
    for (let j = 0; j < 310; j++) disk(c, random() * w, random() * h, 0.29 + random() * 0.92, ink, random() * 0.35);
  });
  const front = sheet(w, h, (c) => {
    const high = phone ? 0.28 : 0.285,
      bottom = phone ? 0.557 : 0.614;
    c.fillStyle = gradient(c.createLinearGradient(0, 0, 0, h), [
      [0, paper, 0.08],
      [0.17, paper, 0.016],
      [high, paper, 0.8],
      [0.382, paper, 0.88],
      [bottom - 0.092, paper, 0.89],
      [bottom, paper, 0.66],
      [bottom + 0.11, paper, 0],
      [1, paper, 0.04]
    ]);
    c.fillRect(0, 0, w, h);
    paperGrain(c, w, h, ink, paper, 891, 0.023);
  });
  const glow = sheet(124, 124, (c) => {
    cloud(c, 62, 62, 62, 62, accent, 0.51);
    cloud(c, 62, 62, 35, 35, accent, 0.96);
    cloud(c, 62, 62, 21, 21, light, 0.72);
    disk(c, 62, 62, 4.7, light, 0.97);
  });
  const bright = mix(light, accent, 0.26);
  function polygon(c, a, b, d, e, color) {
    c.fillStyle = color;
    c.beginPath();
    c.moveTo(...a);
    c.lineTo(...b);
    c.lineTo(...d);
    c.lineTo(...e);
    c.closePath();
    c.fill();
  }
  function confetti(c, t, p, inFront) {
    for (const [u, v, s, m, n, b] of floaters) {
      if (m > 0.45 !== inFront) continue;
      const speed = (0.61 + m) * 0.026;
      const age = wrap(v + t * speed, 1);
      const phase = b * 6.28 + 0.58 * t;
      let x = w * (u + 0.04 * sin(phase) + p.dx * 0.038 * p.power * m),
        y = h * (1.12 - 1.23 * age);
      const near = p.power * exp(-((x - p.x) ** 2 + (y - p.y) ** 2) / 15588);
      x += 26 * cos(phase) * near;
      y -= 52 * near;
      const intensity = min(1, (1 - age) * 8, age * 12);
      const size = (5 + k * (3 + 30 * s ** 2)) * (1 + near) * (0.95 + 0.22 * sin(phase * 1.46));
      c.globalAlpha = (0.42 + 0.41 * sin(phase * 0.82) ** 2) * intensity;
      if (n > 0.36) {
        c.drawImage(glow, x - size, y - size, size * 2, size * 2);
        if (n > 0.82) {
          c.fillStyle = paint(bright, 0.6);
          c.fillRect(x - 0.54, y + 4, 1, size);
        }
      } else {
        const r = size * 0.28;
        c.save();
        c.translate(x, y);
        c.rotate(-0.08 + 0.31 * sin(phase * 0.39));
        c.scale(0.5 + 0.5 * abs(cos(phase)), 1);
        c.strokeStyle = paint(frost, 0.78);
        c.lineWidth = 0.9;
        c.fillStyle = paint(accent, 0.24);
        c.fillRect(-r, -r, r * 2, r * 2);
        c.strokeRect(-r, -r, 2 * r, 2 * r);
        c.fillStyle = paint(bright, 0.84);
        c.fillRect(-r, -r, 0.53 * r, 0.53 * r);
        c.restore();
      }
    }
    c.globalAlpha = 1;
  }
  return function draw(c, t, p) {
    c.drawImage(ether, 0, 0);
    far(c, t * 9, 0, w * 1.43, h);
    plume(c, -t * 5 + 208, -30, w * 1.56, h + 50);
    confetti(c, t, p, false);
    const yaw = 0.592 + 0.21 * sin(0.19 * t) + 0.18 * p.dx * p.power,
      cs = cos(yaw),
      sn = sin(yaw);
    const tilt = 0.718 + 0.092 * sin(t * 0.27) - 0.078 * p.dy * p.power,
      ch = cos(tilt),
      sh = sin(tilt);
    const drift = 48 * sin(t * 0.36) + p.dx * p.power * 57,
      slide = 63 * cos(0.22 * t) + p.dy * p.power * 42;
    const lens = 827 * k,
      center = w / 2;
    const screen = (x, z, y) => {
      const projected = lens / max(10, focus - z * ch - y * sh);
      return [center + x * projected, cy + (z * sh - y * ch) * projected];
    };
    const visible = [];
    for (const obj of towers) {
      const x = obj.x * cs - obj.z * sn - drift,
        z = obj.x * sn + obj.z * cs - slide;
      if (z > 829 || z < -1240) continue;
      const pos = screen(x, z, 0);
      if (pos[0] < -96 || pos[0] > w + 96) continue;
      const front = saturate((z + 1240) / 1000);
      const wave = t * 0.72 + obj.phase;
      const level = 0.76 + 0.11 * cos(wave) + 0.11 * sin(t * 0.5 + 0.003 * x);
      const [tx, ty] = screen(x, z, obj.height * level);
      let power = p.power * exp(-((tx - p.x) ** 2 + (ty - p.y) ** 2) / (16400 * k));
      for (const tap of p.taps) {
        const d = hypot(tx - tap.x, ty - tap.y) - tap.age * 451 * k;
        power += exp((-d * d) / (8192 * k) - tap.age * 0.93);
      }
      const value = saturate(power);
      const cap = (obj.height * level + value * 72) * saturate((830 - z) / 200);
      if (screen(x, z, cap)[1] > h + 90) continue;
      visible.push({ x, z, obj, front, value, cap });
    }
    visible.sort((a, b) => a.z - b.z);
    const steel = mix(paper, slate, 0.21);
    for (const { x, z, obj, front, value, cap } of visible) {
      const { r, shine, phase } = obj;
      const top = (a, b, y) => screen(x + (cs * a - sn * b) * r, z + (sn * a + cs * b) * r, y);
      const A = top(-1, -1, cap),
        B = top(1, -1, cap),
        C = top(1, 1, cap),
        D = top(-1, 1, cap);
      const B0 = top(1, -1, 0),
        C0 = top(1, 1, 0),
        D0 = top(-1, 1, 0);
      const energy = (0.5 + 0.5 * cos(t * 1.36 + phase)) ** 6 * shine;
      const side = shine * 0.14;
      const age = wrap(obj.wait + t * 0.195, 1);
      const active = value + 0.34 * energy;
      c.globalAlpha = saturate(0.07 + 0.84 * front + 0.5 * value);
      const face = gradient(c.createLinearGradient(C[0], C[1], C0[0], C0[1]), [
        [0, mix(steel, accent, 0.18 + active * 0.51), 0.83],
        [0.097, paper, 0.78],
        [0.72, paper, 0.49],
        [1, accent, 0.21]
      ]);
      polygon(c, C, D, D0, C0, face);
      polygon(c, C, B, B0, C0, paint(paper, 0.46 + side));
      polygon(c, A, B, C, D, paint(mix(slate, accent, 0.3 + energy * 0.46), 0.28 + side + 0.38 * value));
      c.lineWidth = 0.85;
      c.beginPath();
      c.moveTo(...D0);
      c.lineTo(...D);
      c.lineTo(...A);
      c.lineTo(...B);
      c.lineTo(...B0);
      c.strokeStyle = paint(frost, 0.2 + 0.39 * value);
      c.stroke();
      c.beginPath();
      c.moveTo(...B);
      c.lineTo(...C);
      c.lineTo(...D);
      c.strokeStyle = paint(bright, 0.26 + 0.36 * active);
      c.stroke();
      c.beginPath();
      c.moveTo(...C);
      c.lineTo(...C0);
      c.strokeStyle = paint(accent, 0.33 + 0.38 * value);
      c.stroke();
      if (shine > 0.68) {
        c.strokeStyle = paint(bright, 0.58 * sin(PI * age));
        c.beginPath();
        c.moveTo(...top(-1, 1, age * cap));
        c.lineTo(...top(1, 1, age * cap));
        c.stroke();
      }
      if (active > 0.14 || shine > 0.92) {
        const m = k * (41 + 63 * active);
        c.globalAlpha *= saturate((active - 0.14) * 1.5 + (shine > 0.92 ? 0.39 : 0));
        c.drawImage(glow, C[0] - m, C[1] - m, m * 2, m * 2);
      }
      if (shine > 0.9) {
        c.globalAlpha = 0.21 * front;
        cloud(c, C[0], C[1], 10 * front + 0.2, 217, accent, 0.83);
      }
    }
    c.globalAlpha = 1;
    smoke(c, 33 + t * 23, 0, w * 1.54, h);
    confetti(c, t, p, true);
    c.drawImage(front, 0, 0);
  };
};

export default memory;
