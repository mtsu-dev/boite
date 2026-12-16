import { markFeature } from '@boite/contracts';
import { gradient as grad, mix, paint as rgba, rng, sheet as layer } from '../drawing';

markFeature('boite-feature:draft-backdrop');

// Only the two fixed layouts determine refraction. The picker uses the
// desktop field too, even when it paints a different palette.
const densities = new Map();
function waveDensity(width, height) {
  const key = `${width}x${height}`;
  const cached = densities.get(key);
  if (cached) return cached;

  const step = 0.47, margin = 60;
  const samples = Math.ceil((width + 2 * margin) / step);
  // Split sin(u + v) into column and row terms. Keep the column terms
  // only while building the field, so the inner loop needs no trig calls.
  function wave(amplitude, frequency, phase = 0) {
    const row = new Float64Array(samples);
    const sin = new Float64Array(samples), cos = new Float64Array(samples);
    for (let i = 0, u = -margin; i < samples; i++, u += step) {
      sin[i] = Math.sin(u * frequency + phase);
      cos[i] = Math.cos(u * frequency + phase);
    }
    return (offset) => {
      const c = amplitude * Math.cos(offset), s = amplitude * Math.sin(offset);
      for (let i = 0; i < samples; i++) row[i] = c * sin[i] + s * cos[i];
      return row;
    };
  }
  const swellX = wave(18, 0.042), swellY = wave(4, 0.024, Math.PI / 2);
  const driftX = wave(26, 0.023, Math.PI / 2), driftY = wave(5, 0.065);
  const rippleX = wave(8, 0.091), rippleY = wave(2.4, 0.091);
  const density = new Float32Array(width * height);
  for (let v = -25; v < height + 25; v += 0.42) {
    const sx = swellX(v * 0.083), sy = swellY(v * 0.19);
    const dx = driftX(-v * 0.103), dy = driftY(-v * 0.105);
    const rx = rippleX(v * 0.19), ry = rippleY(v * 0.29);
    for (let i = 0, u = -margin; i < samples; i++, u += step) {
      const x = u + sx[i] + dx[i] + rx[i];
      const y = v + sy[i] + dy[i] + ry[i];
      if (x < 0 || x >= width - 1 || y < 0 || y >= height - 1) continue;
      const ix = x | 0, iy = y | 0;
      const j = iy * width + ix, fx = x - ix, fy = y - iy;
      density[j] += (1 - fx) * (1 - fy);
      density[j + 1] += fx * (1 - fy);
      density[j + width] += (1 - fx) * fy;
      density[j + width + 1] += fx * fy;
    }
  }
  densities.set(key, density);
  return density;
}

/** @type {import('../drawing').SceneFactory} */
const aqua = ({ w, h, paper, ink, accent, dark, phone }) => {
  const { sin, cos, PI, abs, pow, exp, max, min } = Math,
    tau = 2 * PI;
  const clamp = (n, lo = 0, hi = 1) => max(lo, min(hi, n));
  const white = dark ? ink : paper,
    black = dark ? paper : ink,
    blue = accent;
  const ice = mix(blue, white, 0.72),
    sky = mix(blue, white, 0.33);
  const deep = mix(black, blue, 0.36),
    midnight = mix(black, blue, 0.13);
  const rand = rng(38127);
  const linear = (c, x, y, X, Y, ...stops) => grad(c.createLinearGradient(x, y, X, Y), stops);
  const radial = (c, x, y, r, ...stops) => grad(c.createRadialGradient(x, y, 0, x, y, r), stops);
  function oval(c, x, y, rx, ry, col, angle = 0) {
    c.fillStyle = col;
    c.beginPath();
    c.ellipse(x, y, rx, ry, angle, 0, tau);
    c.fill();
  }
  function haze(c, x, y, rx, ry, col, alpha, angle = 0) {
    c.save();
    c.translate(x, y);
    c.rotate(angle);
    c.scale(rx, ry);
    c.fillStyle = radial(c, 0, 0, 1, [0, col, alpha], [0.48, col, alpha * 0.42], [1, col, 0]);
    c.fillRect(-1, -1, 2, 2);
    c.restore();
  }
  function path(c, d, fill, edge, width = 1) {
    const p = typeof d === 'string' ? new Path2D(d) : d;
    if (fill) {
      c.fillStyle = fill;
      c.fill(p);
    }
    if (edge) {
      c.strokeStyle = edge;
      c.lineWidth = width;
      c.stroke(p);
    }
    return p;
  }
  function jewel(c, x, y, r, a) {
    haze(c, x, y, r * 3.2, r * 3.2, sky, a * 0.42);
    oval(c, x, y, r * 0.2, r * 1.7, rgba(white, a * 0.67));
    oval(c, x, y, r * 1.6, r * 0.18, rgba(white, a * 0.73));
    oval(c, x, y, r * 0.48, r * 0.48, rgba(white, a));
  }

  // Bulbous flank, clear dorsal lens and silvered underside.
  const body = layer(450, 264, (c) => {
    c.scale(2, 2);
    c.translate(106, 66);
    c.lineCap = 'round';
    const fill = (d, col) => path(c, d, col);
    const line = (d, col, width) => path(c, d, null, col, width);
    const shape = new Path2D(
      'M-91 -1 Q-93 -6 -87 -8 C-69 -20 -57 -40 -23 -46 C28 -56 49 -11 94 -12 Q102 -2 96 10 C52 5 41 45 -14 46 C-50 47 -72 26 -82 11 Q-88 9 -89 5 L-86 2Z'
    );
    c.save();
    c.clip(shape);
    c.fillStyle = linear(
      c,
      0,
      -49,
      5,
      49,
      [0, white],
      [0.045, ice],
      [0.12, blue],
      [0.29, deep],
      [0.51, blue, 0.8],
      [0.71, sky, 0.9],
      [0.87, ice],
      [0.95, white],
      [1, blue]
    );
    c.fillRect(-98, -52, 205, 106);
    haze(c, -25, -17, 84, 48, sky, 0.88);
    haze(c, 27, 19, 64, 32, deep, 0.92, -0.42);
    haze(c, 76, 6, 46, 16, ice, 0.92, -0.28);
    // Tilted refracted bands wrap around the shoulder.
    const bands = [
      'M-65 -36 Q-34 -40 -34 -44 C-24 -22 -40 -1 -48 24 Q-49 -1 -65 -36',
      'M-21 -48 Q-9 -52 6 -51 C36 -11 -4 3 -2 40 C-24 13 3 -15 -21 -48',
      'M17 -46 L36 -44 Q63 -19 25 21 Q36 -8 17 -46',
      'M56 -28 L67 -26 Q80 -9 55 6 Q62 -7 56 -28'
    ];
    for (const band of bands)
      path(c, band, linear(c, 0, -47, 0, 37, [0, midnight, 0.07], [0.28, midnight, 0.86], [0.6, deep, 0.61], [1, sky, 0]), rgba(ice, 0.22), 0.7);
    haze(c, -16, 5, 68, 31, blue, 0.32);
    for (let i = -9; i <= 9; i++) {
      const y = 40 * sin(i * 0.157);
      for (let j = 0; j < 20; j++) {
        const x = -35 + j * 6.8 + 3.4 * (i & 1);
        const yy = y * (1 - 0.007 * max(0, x)) + 2 * sin(x * 0.044) - 2;
        const light = 0.5 + 0.5 * cos(i * 0.54 + j * 0.58);
        c.beginPath();
        c.ellipse(x, yy, 4.2, 3.8 - 0.22 * abs(i), -0.18, -1.07, 1.34);
        c.strokeStyle = rgba(ice, (0.02 + rand() * 0.28) * light + 0.038);
        c.lineWidth = 0.85;
        c.stroke();
        if (rand() < 0.38) oval(c, x + 3, yy + 0.7, rand() * 0.94 + 0.22, rand() * 0.5 + 0.15, rgba(white, 0.13 + rand() * 0.56), -0.54);
      }
    }
    fill('M-79 -12 Q-29 -80 45 -21 C1 -45 -16 -12 -79 -12', linear(c, -13, -45, -9, -12, [0, white, 0.81], [0.52, ice, 0.35], [1, white, 0.04]));
    fill('M-48 18 C-3 36 56 -5 102 -4 C51 -7 -12 58 -48 18', linear(c, -27, 34, 48, 5, [0, white, 0.12], [0.37, ice, 0.72], [1, sky, 0.07]));
    line('M-31 31 C30 34 48 -12 98 -7', rgba(ice, 0.63), 0.88);
    fill('M-86 9 Q-32 84 57 21 Q-13 57 -86 9', rgba(white, 0.53));
    haze(c, -18, 40, 44, 5, white, 0.93, -0.03);
    // Gill plate, cheek and lower lip
    fill(
      'M-94 -4 C-73 -30 -42 -40 -32 -24 Q-23 0 -43 26 Q-72 41 -94 -4',
      radial(c, -64, -6, 39, [0, ice, 0.91], [0.41, blue, 0.87], [0.82, deep, 0.87], [1, sky, 0.96])
    );
    haze(c, -54, 16, 25, 11, ice, 0.65, -0.42);
    fill('M-47 -27 Q-13 -6 -48 28 Q-22 -8 -47 -27', rgba(white, 0.72));
    line('M-39 -24 Q-26 -6 -41 18', rgba(white, 0.66), 1.2);
    line('M-47 21 Q-34 10 -36 -7', rgba(deep, 0.8), 2.1);
    line('M-87 -4 C-81 -14 -72 -17 -65 -18', rgba(ice, 0.93), 1.6);
    fill('M-91 1 Q-80 5 -72 1 Q-81 8 -91 4', rgba(midnight, 0.87));
    line('M-91 -1 L-87 -1 M-87 6 L-82 6.8', rgba(white, 0.93), 1.5);
    c.restore();
    path(c, shape, null, linear(c, 0, -46, 0, 45, [0, white], [0.31, ice], [0.58, blue, 0.48], [1, white]), 1.45);
    line('M-63 -28 C-28 -56 8 -48 29 -33', rgba(white, 0.75), 2.2);
    fill('M-51 -29 Q-26 -49 5 -39 Q-26 -40 -37 -30 Q-43 -27 -51 -29', rgba(white, 0.9));
    fill('M-25 -27 Q-5 -43 28 -25 Q13 -32 -5 -24 T-25 -27', rgba(ice, 0.45));
    haze(c, -26, -39, 31, 9, white, 0.47, -0.25);
    for (let i = 0; i < 38; i++) {
      const x = -45 + rand() * 99,
        y = -27 + rand() * 10 + 0.006 * (x + 18) ** 2;
      oval(c, x, y, rand() * 1.45 + 0.2, rand() * 0.75 + 0.18, rgba(ice, 0.38 + rand() * 0.61), x * 0.01);
    }
    c.save();
    c.translate(-66, -6);
    c.scale(0.79, 0.79);
    c.translate(66, 5);
    oval(c, -66, -5, 9.7, 9.3, rgba(midnight));
    oval(c, -66, -5, 8.7, 8.5, linear(c, -67, -14, -65, 3, [0, white], [0.3, sky], [0.64, deep], [1, white]));
    oval(c, -66.9, -5, 6.1, 6.2, rgba(black));
    oval(c, -68.4, -7.75, 2.1, 1.66, rgba(white), -0.4);
    oval(c, -63.7, -3.3, 0.99, 0.74, rgba(ice, 0.78));
    c.restore();
    // The thin silver crescents break up the reflection on the gill.
    fill('M-80 -2 Q-73 15 -52 14 Q-69 19 -80 -2', rgba(ice, 0.59));
    fill('M-56 -19 Q-36 -19 -45 2 Q-42 -12 -56 -19', rgba(ice, 0.75));
    line('M-75 -6 Q-77 8 -58 5', rgba(deep, 0.45), 0.86);
    for (let i = 0; i < 32; i++) {
      const u = i * 0.194,
        x = -57 + 11 * cos(u * 3.1),
        y = 8 + 8 * sin(u * 2.7);
      oval(c, x, y, 1 - 0.36 * sin(i), 0.48, rgba(ice, 0.27 + 0.19 * cos(i)), 0.31 * sin(i));
    }
    jewel(c, -34, -39, 2.6, 0.91);
    jewel(c, 9, 34, 1.75, 0.9);
  });

  // Each row defines one rib, from the joint to the trailing edge.
  function fin(rows, n, amplitude) {
    const ribs = [];
    for (let i = 0; i <= n; i++) {
      const v = (i / n) * (rows.length - 1),
        k = min(rows.length - 2, Math.floor(v)),
        u = v - k;
      const rib = rows[k].map((b, j) => {
        const a = rows[max(k - 1, 0)][j],
          d = rows[min(rows.length - 1, k + 2)][j],
          e = rows[k + 1][j];
        return b + 0.5 * u * (e - a + u * (2 * a - 5 * b + 4 * e - d + u * (3 * (b - e) + d - a)));
      });
      rib[6] += sin(i * 1.72) * amplitude * 0.085;
      ribs.push(rib);
    }
    const contour = new Float64Array((n + 1) * 8);
    const rim = rgba(dark ? ice : deep, 0.58),
      spark = rgba(white, 0.94);
    const bright = ribs.map((_, i) => rgba(i % 3 === 0 ? white : dark ? sky : blue, 0.15 + 0.36 * rand()));
    return function (c, phase, shimmer, detail = true) {
      const o = contour;
      for (let i = 0; i <= n; i++) {
        const r = ribs[i],
          m = i * 8,
          l = i / n;
        const wave = phase + l * 0.87,
          spread = cos(wave - 3.1) * (l - 0.48);
        o[m] = r[0];
        o[m + 1] = r[1];
        o[m + 2] = r[2];
        o[m + 3] = r[3] + amplitude * 0.31 * sin(wave);
        o[m + 4] = r[4] + amplitude * 0.5 * sin(wave - 1.42);
        o[m + 5] = r[5] + amplitude * (0.71 * sin(wave - 1.85) + spread);
        o[m + 6] = r[6] + amplitude * (0.73 * cos(wave - 2.95) + 0.25 * sin(phase * 1.14 + l * 15));
        o[m + 7] = r[7] + amplitude * (sin(wave - 3.52) + spread + 0.21 * sin(phase + l * 18));
      }
      const curve = (p, i) => p.bezierCurveTo(o[i + 2], o[i + 3], o[i + 4], o[i + 5], o[i + 6], o[i + 7]);
      function section(i, j) {
        const p = new Path2D();
        p.moveTo(o[i], o[i + 1]);
        curve(p, i);
        for (let l = i + 8; l <= j; l += 8) p.lineTo(o[l + 6], o[l + 7]);
        p.bezierCurveTo(o[j + 4], o[j + 5], o[j + 2], o[j + 3], o[j], o[j + 1]);
        for (let l = j - 8; l >= i; l -= 8) p.lineTo(o[l], o[l + 1]);
        p.closePath();
        return p;
      }
      const film = linear(
        c,
        o[0],
        o[1],
        o[6],
        o[7],
        [0, deep, 0.95],
        [0.14, blue, 0.82],
        [0.28, sky, 0.65],
        [0.38, ice, 0.56],
        [0.46, blue, 0.32],
        [0.56, blue, 0.19],
        [0.71, sky, 0.42],
        [0.79, ice, 0.31],
        [0.91, blue, 0.27],
        [1, sky, 0.09]
      );
      path(c, section(0, n * 8), film, rim, 1);
      // A curved reflection across the thin film, following the ribs as they flex.
      if (detail) {
        const at = (m, u) => {
          const v = 1 - u;
          return v * v * v * o[m] + 3 * u * v * v * o[m + 2] + 3 * u * u * v * o[m + 4] + u * u * u * o[m + 6];
        };
        for (let band = 0; band < 3; band++) {
          const gleam = new Path2D();
          for (let k = 0; k <= n * 2; k++) {
            const l = k > n ? 2 * n - k : k,
              v = l / n;
            const u = 0.29 + band * 0.26 + 0.039 * cos(v * 9 + phase * 0.57 + band) + (k > n ? 0.054 : 0) * sin(PI * v) ** 2;
            gleam.lineTo(at(l * 8, u), at(l * 8 + 1, u));
          }
          gleam.closePath();
          path(c, gleam, rgba(white, 0.21 - 0.045 * band));
        }
      }
      const step = detail ? 2 : 4;
      for (let i = 0; i < n; i += step) {
        const f = sin((i / n) * 22 + shimmer) + cos((i / n) * 42 - 0.3 * shimmer) * 0.32;
        path(c, section(i * 8, min(n, i + step) * 8), f < 0 ? rgba(dark ? deep : blue, -f * 0.36) : rgba(ice, f * 0.27));
      }
      for (let i = 0; i <= n; i += detail ? 1 : 2) {
        const j = i * 8;
        c.beginPath();
        c.moveTo(o[j], o[j + 1]);
        curve(c, j);
        const outer = i === 0 || i === n;
        c.strokeStyle = outer ? spark : bright[i];
        c.lineWidth = outer ? 1.65 : i % 5 === 0 ? 1.18 : 0.54;
        c.stroke();
        if (detail && i % 4 === 0) {
          const u = 0.67 + sin(i * 21.6) * 0.18,
            v = 1 - u;
          const at = (m) => v * v * v * o[m] + 3 * u * v * v * o[m + 2] + 3 * u * u * v * o[m + 4] + u * u * u * o[m + 6];
          oval(c, at(j), at(j + 1), 1.25, 1, rgba(white, 0.5 + 0.28 * sin(shimmer + i)));
          if (n >= 32 && i % 8 === 0) {
            const glow = pow(0.5 + 0.5 * cos(shimmer * 1.72 + i * 0.84), 4);
            if (glow > 0.24) jewel(c, at(j), at(j + 1), 1.94, glow);
          }
        }
      }
    };
  }
  const caudal = fin(
    [
      [79, -9, 151, -17, 140, -130, 282, -83],
      [83, -8, 144, -11, 159, -123, 251, -82],
      [85, -6, 131, -4, 168, -106, 244, -66],
      [86, -5, 149, -5, 191, -94, 231, -44],
      [88, -3, 151, -8, 171, -54, 208, -30],
      [89, 0, 146, -8, 161, -26, 196, -6],
      [87, 3, 155, 8, 183, 16, 221, -4],
      [84, 5, 157, 12, 197, 47, 247, 11],
      [82, 7, 148, 19, 202, 79, 253, 26],
      [78, 8, 146, 20, 186, 115, 268, 42],
      [78, 8, 147, 22, 187, 131, 284, 38]
    ],
    64,
    18
  );
  const dorsal = fin(
    [
      [-35, -40, 4, -94, 77, -131, 176, -59],
      [-24, -41, 18, -100, 84, -110, 141, -71],
      [0, -42, 45, -99, 90, -84, 134, -53],
      [22, -31, 68, -65, 86, -42, 112, -39],
      [45, -18, 79, -32, 90, -17, 106, -28],
      [54, -13, 82, -17, 86, -14, 101, -22]
    ],
    32,
    10
  );
  const anal = fin(
    [
      [-33, 39, 4, 91, 93, 142, 178, 77],
      [-16, 36, 23, 87, 84, 108, 148, 74],
      [8, 31, 37, 75, 111, 62, 130, 49],
      [30, 24, 66, 55, 115, 31, 118, 36],
      [51, 13, 71, 31, 99, 15, 113, 24]
    ],
    32,
    11
  );
  const wing = fin(
    [
      [-34, 5, -12, 6, 8, 2, 43, 20],
      [-34, 10, -20, 22, 17, 21, 36, 33],
      [-33, 13, -21, 38, 10, 37, 29, 44],
      [-35, 14, -33, 45, 7, 50, 24, 56]
    ],
    16,
    6
  );
  function fish(c, x, y, scale, dir, angle, alpha, phase, beat, kind = 0) {
    c.save();
    c.globalAlpha = alpha;
    c.translate(x, y);
    c.scale(dir * scale, scale);
    c.rotate(angle);
    c.scale(1 - 0.036 * (1 + sin(beat)), kind === 1 ? 0.86 : 1);
    if (scale > 0.37) {
      haze(c, 25, 5, 201, 133, blue, dark ? 0.18 : 0.14);
      haze(c, -27, -29, 115, 88, sky, 0.15);
    }
    const sway = 0.065 * sin(beat - 0.8);
    c.save();
    c.translate(83, 0);
    c.rotate(sway * 1.68);
    c.scale(kind === 1 ? 0.75 : 1, 1);
    c.translate(-83, 0);
    caudal(c, beat - 1.55, phase, scale > 0.45);
    c.restore();
    c.save();
    c.scale(kind === 1 ? 0.85 : 1, kind === 1 ? 0.71 : 1);
    dorsal(c, beat + 0.12, phase + 0.87, scale > 0.45);
    anal(c, beat - 0.51, phase + 0.2, scale > 0.45);
    c.restore();
    // Two pelvic streamers with staggered waves.
    for (let i = 0; i < 2; i++) {
      const v = beat - 0.87 * i,
        b = -49 - i * 6;
      c.beginPath();
      c.moveTo(b, 28);
      c.bezierCurveTo(b + 7, 80 + 10 * sin(v), 40 - i * 34, 114 + 9 * sin(v - 1.3), 135 - i * 47, 115 + 11 * sin(v - 2.6));
      c.bezierCurveTo(36 - i * 33, 114 + 9 * sin(v - 1.3), b + 15, 72 + 10 * sin(v), b + 13, 32);
      c.fillStyle = linear(c, -42, 44, 95, 98, [0, blue, 0.9], [0.35, ice, 0.76], [1, blue, 0.11]);
      c.fill();
      c.lineWidth = 0.85;
      c.strokeStyle = rgba(dark ? ice : blue, 0.79);
      c.stroke();
    }
    c.drawImage(body, -106, -66, 225, 132);
    c.save();
    c.translate(-34, 10);
    c.rotate(0.116 * sin(beat * 1.55));
    c.scale(0.89 + 0.1 * cos(beat * 1.55), 0.91 + 0.1 * sin(beat * 1.55));
    c.translate(34, -10);
    wing(c, beat * 1.55 - 0.9, phase, scale > 0.4);
    c.restore();
    if (scale > 0.37) {
      jewel(c, -31 + 13 * sin(phase), -40 - 3 * sin(phase), 2.65, 0.5 + 0.37 * cos(phase));
      jewel(c, 6 - 6 * sin(phase), 34, 1.9, 0.52 - 0.38 * cos(phase));
      // A broken specular streak on the rolls of the flank.
      for (let j = 0; j < 14; j++) {
        const px = j * 5.2 - 15,
          py = -13 + 9 * sin(j * 0.26 + phase * 0.91);
        const intensity = pow(0.5 + 0.5 * cos(j * 0.64 - phase * 1.72), 5);
        if (intensity > 0.08) oval(c, px, py, 1.9, 0.97, rgba(white, 0.83 * intensity), -0.36);
      }
    }
    c.restore();
  }

  // A refracted wave field compressed into a strip of water overhead.
  const source = phone ? w * 0.33 : w * 0.68;
  const surface = layer(w + 96, 132, (c) => {
    const ww = c.canvas.width,
      hh = c.canvas.height;
    const density = waveDensity(ww, hh);
    const field = c.createImageData(ww, hh);
    for (let j = 0; j < density.length; j++) {
      const v = density[j],
        x = (j % ww) - 48,
        y = (j / ww) | 0;
      const light = 0.21 + 0.79 * exp(-(((x - source + y * 0.5) / (w * 0.25)) ** 2));
      const alpha = clamp(v * 0.051 - 0.08) * light * pow(1 - y / hh, 2.4);
      const col = dark ? mix(blue, white, clamp((v - 4) * 0.033)) : mix(blue, white, clamp(v * 0.015));
      for (let i = 0; i < 3; i++) field.data[j * 4 + i] = col[i];
      field.data[j * 4 + 3] = 255 * alpha * (dark ? 0.96 : 0.92);
    }
    c.putImageData(field, 0, 0);
  });
  const beams = layer(w + 160, 364, (c) => {
    for (let i = 0; i < 64; i++) {
      const offset = (rand() + rand() - 1) * (phone ? 208 : 453),
        x = source + offset + 80;
      const width = 3 + pow(rand(), 3) * 75;
      const tilt = (phone ? 0.28 : -0.49) + offset * 0.0012;
      const strength = exp(-((offset / (phone ? 135 : 277)) ** 2));
      c.save();
      c.transform(1, 0, tilt, 1, x, -8);
      haze(c, 0, 0, width, 150 + rand() * 249, dark ? (i % 4 ? sky : white) : blue, (0.037 + 0.083 * rand()) * strength);
      c.restore();
    }
  });
  const sea = layer(w, h, (c) => {
    c.fillStyle = linear(
      c,
      0,
      0,
      0,
      h,
      [0, blue, dark ? 0.27 : 0.24],
      [0.14, blue, 0.078],
      [0.3, paper, 0],
      [0.57, paper, 0],
      [0.83, blue, dark ? 0.09 : 0.11],
      [1, blue, dark ? 0.29 : 0.26]
    );
    c.fillRect(0, 0, w, h);
    haze(c, source, 0, phone ? 225 : 496, phone ? 194 : 244, blue, dark ? 0.43 : 0.22);
    haze(c, source, -24, phone ? 160 : 281, 112, ice, dark ? 0.37 : 0.69);
    haze(c, w * 0.1, h, w * 0.52, 206, blue, dark ? 0.17 : 0.16);
    haze(c, w * 0.32, h - 66, w * 0.31, 133, blue, dark ? 0.17 : 0.11);
    haze(c, w * 0.34, h - 71, w * 0.21, 47, ice, dark ? 0.057 : 0.19);
    haze(c, w * 0.96, h * 0.82, w * 0.32, 261, blue, 0.116);
    // Diffuse silhouettes along the sand.
    for (let i = 0; i < 3; i++) {
      const p = new Path2D();
      p.moveTo(0, h);
      for (let x = 0; x <= w + 10; x += 7) {
        const y = h - 41 + 18 * i + 19 * sin(x * 0.016 + i) + 5 * cos(x * 0.075 - i) - 48 * pow(abs(1 - (x * 2) / w), 3);
        p.lineTo(x, y);
      }
      p.lineTo(w, h);
      p.closePath();
      path(c, p, rgba(dark ? midnight : blue, dark ? 0.42 : 0.073));
    }
    for (let i = 0; i < (phone ? 350 : 900); i++) {
      const x = w * rand(),
        y = h * rand();
      const f = clamp(abs(y / h - 0.45) * 2.2);
      const s = 0.16 + 0.72 * rand();
      oval(c, x, y, s, s, rgba(i % 4 ? ink : blue, f * f * (0.05 + 0.28 * rand())));
    }
    for (let i = 0; i < 50; i++) {
      const x = rand() * w,
        y = h - 10 - rand() * 49;
      haze(c, x, y, rand() * 69, rand() * 2.2, sky, rand() * 0.16);
    }
  });
  // Long blades with curled tips and a narrow, silvered midrib.
  function grass(width, height, near) {
    return layer(width, height, (c) => {
      c.translate(0, height);
      for (let i = 0; i < (near ? 15 : 31); i++) {
        const root = width * (rand() * 0.76 - 0.08);
        const heightFactor = (0.26 + 0.73 * rand()) * (1 - (0.82 * root) / width);
        const length = height * heightFactor,
          ex = length * (rand() - 0.37) * 0.87;
        const bend = length * (rand() - 0.47) * 0.62,
          thick = (0.5 + rand()) * length * (near ? 0.061 : 0.043);
        const side = rand() < 0.52 ? -1 : 1;
        const tip = ex + 0.28 * bend;
        c.save();
        c.translate(root, 6);
        const a = [0, 0, ex * 0.65 + bend, -length * 0.54, ex - bend, -length * 0.7, tip, -length];
        const point = (u, d) => {
          const v = 1 - u,
            sz = sin(PI * u) ** 0.78 * thick;
          return [
            v * v * v * a[0] + 3 * v * v * u * a[2] + 3 * v * u * u * a[4] + u * u * u * a[6] + d * sz * (1 + 0.28 * cos(u * 9)),
            3 * v * v * u * a[3] + 3 * v * u * u * a[5] + u * u * u * a[7] + d * sz * 0.48 * sin(u * 6)
          ];
        };
        const blade = (left, right) => {
          const p = new Path2D();
          p.moveTo(0, 0);
          for (let j = 1; j <= 30; j++) p.lineTo(...point(j / 30, left));
          if (right != null) {
            for (let j = 29; j >= 0; j--) p.lineTo(...point(j / 30, right));
            p.closePath();
          }
          return p;
        };
        const op = near ? 0.92 : 0.48;
        path(
          c,
          blade(-1, 1),
          linear(
            c,
            0,
            0,
            tip,
            -length,
            [0, dark ? black : deep, op],
            [0.44, dark ? midnight : blue, op],
            [0.78, dark ? deep : sky, op * 0.86],
            [1, blue, op * 0.7]
          )
        );
        path(
          c,
          blade(side, -0.11 * side),
          linear(c, 0, 0, tip, -length, [0, blue, 0.06], [0.4, blue, 0.27], [0.6, ice, near ? 0.21 : 0.07], [0.73, blue, 0.15], [1, ice, 0.29])
        );
        path(c, blade(-side), null, linear(c, 0, 0, tip, -length, [0, sky, 0], [0.7, blue, near ? 0.55 : 0.21], [1, ice, 0.55]), 1.25);
        if (near) {
          path(c, blade(0.07), null, rgba(sky, 0.36), 0.79);
          for (let j = 0; j < 8; j++) {
            const [x, y] = point(rand(), rand() * 1.6 - 0.8);
            oval(c, x, y, 0.54, rand() * 1.6, rgba(ice, rand() * 0.53));
          }
        }
        c.restore();
      }
    });
  }
  const plants = [
    grass(phone ? 185 : 394, phone ? 253 : 281, false),
    grass(phone ? 148 : 330, phone ? 232 : 260, true),
    grass(phone ? 145 : 253, phone ? 248 : 230, false),
    grass(phone ? 112 : 234, phone ? 249 : 169, true)
  ];
  const bubble = layer(144, 144, (c) => {
    c.translate(72, 72);
    haze(c, 0, 2, 70, 69, blue, 0.2);
    oval(
      c,
      0,
      0,
      49,
      49,
      radial(
        c,
        -3,
        -6,
        57,
        [0, blue, 0.012],
        [0.52, blue, 0.05],
        [0.73, blue, 0.16],
        [0.8, midnight, 0.32],
        [0.87, blue, 0.57],
        [0.94, ice, 0.89],
        [1, white, 0.84]
      )
    );
    const ball = new Path2D();
    ball.arc(0, 0, 49, 0, tau);
    path(c, ball, null, linear(c, -11, -49, 17, 49, [0, white], [0.23, ice, 0.8], [0.54, blue, 0.54], [0.8, ice], [1, white]), 2.3);
    path(
      c,
      'M-41 -9 C-36 -43 1 -54 27 -32 C0 -38 -22 -23 -41 -9',
      linear(c, -12, -43, -3, -10, [0, white, 0.95], [0.42, white, 0.49], [1, white, 0.05])
    );
    path(c, 'M-35 21 Q0 57 37 15 Q23 48 -11 43 Q-28 39 -35 21', rgba(ice, 0.59));
    haze(c, -16, -29, 27, 17, white, 0.6, -0.6);
    oval(c, -20, -30, 13, 5.7, rgba(white, 0.99), -0.6);
    oval(c, -34, -16, 3.8, 5.4, rgba(white, 0.95), 0.39);
    oval(c, 23, 32, 8, 2.6, rgba(white, 0.86), -0.65);
    oval(c, 38, -9, 2.1, 6.6, rgba(ice, 0.79), -0.28);
    oval(c, 8, -33, 3.7, 2.8, rgba(ice, 0.75));
    path(c, 'M-45 0 Q-44 27 -17 40 Q-38 34 -45 0', rgba(white, 0.88));
    jewel(c, -26, -35, 7, 0.98);
  });

  // Anchors keep the illuminated bands above and below the writing area.
  const shoal = phone
    ? [
        [146, 105, 0.737, 1, 0.028, 1, 0, 0],
        [92, 569, 0.263, -1, 0.14, 0.67, 2, 1],
        [227, 515, 0.465, -1, 0.098, 0.94, 2.4, 0]
      ]
    : [
        [109, 202, 0.339, -1, 0.24, 0.71, 0.75, 1],
        [355, 114, 0.637, -1, 0.055, 0.92, 0.3, 0],
        [409, 590, 0.301, 1, -0.114, 0.71, 2, 1],
        [779, 634, 1.095, 1, 0.073, 1, 0, 0]
      ];
  const fry = layer(144, 70, (c) => {
    c.translate(5, 35);
    path(
      c,
      'M1 0 C19 -24 42 -26 76 -6 Q92 1 124 -21 Q108 -3 127 17 Q99 7 80 5 C42 13 27 30 1 0 M33 -14 Q56 -30 75 -5 M46 10 Q66 19 75 4',
      linear(c, 0, -18, 0, 18, [0, dark ? ice : deep], [0.66, blue], [1, dark ? sky : deep])
    );
  });
  const shoalBack = Array.from({ length: phone ? 5 : 12 }, (_, i) => {
    const x = ((i % 6) - 2.5) * 43 + rand() * 22;
    return [
      (phone ? 250 : i < 6 ? 853 : 387) + x * (phone ? 0.65 : 1),
      (phone ? 575 : i < 6 ? 125 : 664) + 34 * sin(i * 0.88) + rand() * 28,
      14 + rand() * 32,
      rand() * tau
    ];
  });
  const specs = phone
    ? [
        [55, 144, 14],
        [39, 78, 5],
        [64, 104, 3.2],
        [32, 172, 4],
        [351, 210, 8],
        [370, 289, 4],
        [289, 477, 6],
        [330, 514, 13],
        [307, 443, 2.5],
        [47, 542, 4],
        [73, 607, 7]
      ]
    : [
        [112, 422, 21],
        [78, 462, 7],
        [84, 391, 3.5],
        [124, 344, 6],
        [396, 87, 9],
        [434, 59, 3],
        [459, 144, 6],
        [412, 119, 4],
        [599, 623, 21],
        [622, 565, 8],
        [627, 591, 4],
        [565, 667, 6],
        [576, 652, 3],
        [1085, 370, 22],
        [1046, 266, 6],
        [1112, 424, 5],
        [1071, 323, 3],
        [1013, 156, 12],
        [1065, 103, 4],
        [281, 585, 8],
        [247, 516, 4],
        [322, 721, 3],
        [169, 612, 4]
      ];
  const bubbles = specs.map(([x, y, r]) => [x, y, r, 13 + r * 0.94, rand() * tau]);
  const dust = Array.from({ length: phone ? 55 : 159 }, () => [rand() * w, rand() * h, rand() ** 3 * 1.63 + 0.37, rand() * tau]);
  function clearance(x, y) {
    const lower = clamp((y - (phone ? 438 : 489)) / 63) * (phone ? clamp((639 - y) / 44) : 1);
    const upper = clamp(((phone ? 216 : 234) - y) / 63);
    const border = clamp((abs(x - w * 0.5) - (phone ? 172 : 416)) / (phone ? 27 : 74));
    return max(upper, lower, border);
  }
  function orb(c, x, y, r, alpha) {
    if (alpha <= 0.005) return;
    const s = r * 1.46;
    c.globalAlpha = clamp(alpha);
    c.drawImage(bubble, x - s, y - s, 2 * s, 2 * s);
  }
  return function draw(ctx, t, p) {
    const c = ctx;
    c.save();
    c.drawImage(sea, 0, 0);
    let power = p.power,
      tx = p.x,
      ty = p.y;
    for (const tap of p.taps) {
      const f = (1 - exp(-tap.age * 6)) * clamp((3.5 - tap.age) / 2.6) ** 2;
      if (f > 0) {
        const share = f / (f + power * (1 - f));
        tx += (tap.x - tx) * share;
        ty += (tap.y - ty) * share;
        power += f * (1 - power);
      }
    }
    const drift = p.dx * p.power,
      lift = p.dy * p.power;
    c.globalAlpha = 0.88 + 0.12 * sin(0.56 * t);
    c.drawImage(beams, -80 + sin(t * 0.19) * 23 + drift * 28, -11 + 7 * lift);
    c.globalAlpha = 0.95;
    c.drawImage(surface, -48 + sin(t * 0.32) * 23 + drift * 13, -9 + sin(t * 0.53) * 4 + 3 * lift);
    c.globalAlpha = 0.34;
    c.drawImage(surface, -56 + 17 * cos(t * 0.44), -32 + 7 * cos(t * 0.3), w + 118, 167);
    c.save();
    c.translate(0, h);
    c.scale(1, -1);
    c.globalAlpha = dark ? 0.24 : 0.31;
    c.drawImage(surface, -53 + sin(0.22 * t) * 18, -6, w + 112, 77);
    c.restore();
    for (let i = 0; i < 4; i++) {
      const grass = plants[i],
        side = i < 2 ? 1 : -1;
      c.save();
      c.translate(side === 1 ? 0 : w, h);
      c.scale(side, 1);
      const bend = sin(t * 0.65 + i * 1.5) * 0.032 + drift * 0.056 * side;
      c.transform(1, 0, bend, 1, 0, 0);
      c.globalAlpha = i % 2 ? 0.91 : 0.69;
      c.drawImage(grass, -7, -grass.height);
      c.restore();
    }
    for (let i = 0; i < shoalBack.length; i++) {
      const [x, y, size, q] = shoalBack[i];
      c.save();
      c.translate(x + sin(0.22 * t + q * 0.17) * 31 + drift * 17, y + sin(0.7 * t + q) * 6 + lift * 9);
      c.scale(!phone && i < 6 ? 1 : -1, 1);
      c.rotate(0.1 * sin(t + q) + (i < 6 ? -0.13 : 0.08));
      c.globalAlpha = 0.15 + 0.17 * sin(q) ** 2;
      c.drawImage(fry, -size / 2, -size / 4, size * (1 + 0.07 * sin(5 * t + q)), size / 2);
      c.restore();
    }
    for (const [x, y, r, q] of dust) {
      const X = x + 7 * sin(q + 0.47 * t) + drift * 5,
        Y = (y - (((4 + r * 4) * t) % h) + h) % h;
      const v = clearance(X, Y);
      if (v < 0.05) continue;
      c.globalAlpha = v * (0.29 + 0.17 * cos(q + t * 1.3));
      oval(c, X, Y, r, r, rgba(q < 3 ? ink : blue));
    }
    c.globalAlpha = 1;
    for (const [ax, ay, s, dir, angle, a, q, kind] of shoal) {
      const reach = phone ? 32 : 96,
        depth = phone ? 10 : s > 1 ? 14 : 20;
      const time = t * (0.84 + 0.19 * (1 - s));
      const glide = time * 0.39 + q,
        beat = 2.39 * time + 0.32 * sin(glide * 2) + q;
      const x = ax - dir * (phone ? 20 : 52) * sin(glide) + dir * 3 * cos(beat);
      const y = ay + (phone ? 6 : s > 1 ? 10 : 12) * sin(0.59 * time + q) + 1.2 * sin(beat - 0.4);
      const focus = power * (0.35 + 0.65 * exp(-(((ty - y) / (phone ? 235 : 335)) ** 2)));
      const dx = Math.tanh(((tx - x + dir * s * 86) / reach) * 0.64) * focus;
      const dy = Math.tanh(((ty - y) / depth) * 0.53) * focus;
      let X = x + dx * reach;
      const Y = y + dy * depth;
      // Leave space for the trailing fins as the school follows the pointer.
      if (!phone && ax < 160) X = ax + 70 * Math.tanh((X - ax) / 70);
      if (s > 1 && X > ax) X = ax + 72 * Math.tanh((X - ax) / 72);
      if (phone && s > 0.6) X = ax + 30 * Math.tanh((X - ax) / 30);
      const pitch = angle - 0.053 * cos(0.59 * time + q) + 0.017 * sin(beat) - dy * (s > 0.6 ? 0.087 : 0.136);
      fish(c, X, Y, s, dir, pitch, a, time + q, beat, kind);
    }
    for (const [x, y, r, speed, q] of bubbles) {
      const Y = ((y + 34 - ((t * speed) % (h + 68)) + h + 68) % (h + 68)) - 34;
      const X = x + 11 * sin(0.98 * t + q) + drift * 12;
      const dx = X - tx,
        dy = Y - ty;
      const pull = power * exp(-(dx * dx + dy * dy) / 10600);
      const bx = X + dx * 0.49 * pull,
        by = Y + dy * 0.49 * pull;
      const br = r * (1 + 0.039 * sin(q + 1.9 * t));
      orb(c, bx, by, br, 0.95 * clearance(bx, by));
      if (br > 9) {
        c.globalAlpha = clearance(bx, by) * pow(0.5 + 0.5 * cos(1.38 * t + q), 3);
        jewel(c, bx - br * 0.55, by - br * 0.73, br * 0.25, 0.94);
      }
    }
    for (const { x, y, age } of p.taps) {
      if (age < 1.1) {
        c.globalAlpha = (1 - age / 1.1) ** 2 * 0.56;
        c.strokeStyle = rgba(blue);
        c.lineWidth = 1.5;
        c.beginPath();
        c.arc(x, y, 8 + 73 * age, 0, tau);
        c.stroke();
      }
      for (let j = 0; j < 11; j++) {
        const u = age - j * 0.036;
        if (u <= 0 || u > 3.5) continue;
        const q = j * 2.39996,
          rad = (26 + 7 * (j % 5)) * (1 - exp(-u * 2.8));
        const X = x + rad * cos(q) + 9 * sin(2.4 * u + q),
          Y = y + rad * sin(q) - u * (33 + 9 * (j % 7));
        const radius = (2 + ((j * 7) % 11)) * clamp(8 * u);
        orb(c, X, Y, radius, clamp((3.5 - u) * 0.74) * (0.4 + 0.57 * clearance(X, Y)));
      }
    }
    c.restore();
  };
};

export default aqua;
