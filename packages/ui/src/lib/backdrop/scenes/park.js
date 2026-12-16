import { markFeature } from '@boite/contracts';
import { mix, paint as col, rng } from '../drawing';

markFeature('boite-feature:draft-backdrop');

/** @type {import('../drawing').SceneFactory} */
const park = ({ w, h, paper, ink, accent, dark, phone }) => {
  const { sin, cos, abs, atan2, hypot, min, max, PI, floor } = Math;
  const tau = PI * 2,
    unit = phone ? 0.57 : 1;
  const rand = rng(19841017);
  const range = (a, b) => a + rand() * (b - a);
  const clip = (x) => min(1, max(0, x));
  const ease = (x) => ((x = clip(x)), x * x * (3 - 2 * x));
  const shadow = dark ? paper : ink,
    light = dark ? ink : paper;
  const tone = (v, s = 0) => mix(paper, mix(ink, accent, s), v);
  const sheet = (x = w, y = h) => {
    const canvas = document.createElement('canvas');
    canvas.width = x;
    canvas.height = y;
    const c = canvas.getContext('2d');
    c.lineCap = c.lineJoin = 'round';
    return c;
  };
  const paint = (c, color, a = 1) => {
    c.fillStyle = col(color, a);
    c.fill();
  };
  const stroke = (c, color, a = 1, l = 1) => {
    c.strokeStyle = col(color, a);
    c.lineWidth = l;
    c.stroke();
  };
  function curve(c, x, y, u, v, X, Y, color, a, l) {
    c.beginPath();
    c.moveTo(x, y);
    c.quadraticCurveTo(u, v, X, Y);
    stroke(c, color, a, l);
  }
  function dot(c, x, y, r, color, a = 1) {
    c.beginPath();
    c.arc(x, y, r, 0, tau);
    paint(c, color, a);
  }
  function grad(g, ...stops) {
    for (const [p, color, alpha] of stops) g.addColorStop(p, col(color, alpha));
    return g;
  }
  function pool(c, x, y, r, s, color, a, angle = 0) {
    c.save();
    c.translate(x, y);
    c.rotate(angle);
    c.scale(r, s);
    c.fillStyle = grad(c.createRadialGradient(0, 0, 0, 0, 0, 1), [0, color, a], [0.56, color, a * 0.52], [1, color, 0]);
    c.fillRect(-1, -1, 2, 2);
    c.restore();
  }

  // A field guide in miniature. Two halves share a midrib and can fold independently.
  const plates = [];
  function specimen(fan, dye) {
    const c = sheet(224, 224);
    c.translate(112, 112);
    c.scale(2, 2);
    const rim = dark ? mix(dye, light, 0.48) : mix(dye, shadow, 0.38);
    const base = mix(dye, shadow, dark ? 0.82 : 0.13);
    const tip = mix(dye, light, dark ? 0.06 : 0.46);
    const y = fan ? 20 : 8;
    curve(c, 0, y, 1, 35, -8, 49, shadow, 0.65, 1.8);
    curve(c, 0, y, 1, 35, -8, 49, rim, 0.97, 1.05);
    const ribs = [];
    c.beginPath();
    if (fan) {
      const edge = (u) => {
        const a = u * 1.04;
        const r =
          65 -
          14 * u * u -
          19 * Math.exp(-abs(u + 0.04) * 15) -
          4 * Math.exp(-abs(u - 0.48) * 40) -
          5 * Math.exp(-abs(u + 0.66) * 32) +
          1.1 * sin(57 * u) +
          0.62 * sin(119 * u) +
          1.4 * cos(16 * u);
        return [r * sin(a), y - r * cos(a)];
      };
      c.moveTo(0, y);
      c.bezierCurveTo(-4, 7, -24, 0, ...edge(-1));
      for (let j = 0; j <= 180; j++) c.lineTo(...edge(j / 90 - 1));
      c.bezierCurveTo(25, 2, 6, 9, 0, y);
      for (let j = 0; j <= 48; j++) ribs.push(edge(j / 24 - 1));
    } else {
      // Serrations point out along each of the seven palmately arranged lobes.
      const dirs = [-2.06, -1.47, -0.74, 0, 0.73, 1.45, 2.06];
      const lengths = [24, 39, 50, 59, 48, 42, 27];
      const notches = [-2.86, -1.76, -1.1, -0.38, 0.36, 1.08, 1.79, 2.85];
      const depths = [5, 11, 15, 16, 15, 13, 10, 5];
      c.moveTo(0, y);
      for (let j = 0; j < 7; j++) {
        const a = dirs[j],
          r = lengths[j];
        const point = (u, v) => [u * sin(a) + v * cos(a), y - u * cos(a) + v * sin(a)];
        const notch = (k) => [depths[k] * sin(notches[k]), y - depths[k] * cos(notches[k])];
        const width = r * 0.205;
        const outline = [
          [0.41, 1],
          [0.48, 1.05],
          [0.6, 1.23],
          [0.565, 0.82],
          [0.71, 0.89],
          [0.674, 0.56],
          [0.825, 0.54],
          [0.79, 0.31],
          [1, 0]
        ];
        c.lineTo(...notch(j));
        for (const [u, v] of outline) c.lineTo(...point(r * u, -width * v));
        for (let i = 7; i >= 0; i--) {
          const [u, v] = outline[i];
          c.lineTo(...point(r * (u - 0.024), width * v));
        }
        c.lineTo(...notch(j + 1));
        ribs.push(point(r, 0));
      }
    }
    c.closePath();
    c.fillStyle = grad(c.createLinearGradient(-18, 20, 12, -42), [0, base], [0.33, mix(base, dye, 0.47)], [0.82, tip], [1, dye]);
    c.fill();
    stroke(c, rim, 0.94, 1.15);
    c.save();
    c.clip();
    for (let i = 0; i < ribs.length; i++) {
      const [x, z] = ribs[i];
      if (fan) {
        const u = (i - 24) / 24;
        curve(c, 0, y, x * 0.31 + 1, -9 + u * u * 14, x, z, i % 3 ? rim : shadow, i % 3 ? 0.58 : 0.34, i % 3 ? 0.63 : 1.35);
        curve(c, x * 0.403, y * 0.34 + 0.56 * z + 2, x * 0.7, z * 0.82, x + 1.6, z, rim, 0.44, 0.44);
      } else {
        const len = hypot(x, z - y);
        c.save();
        c.translate(0, y);
        c.rotate(atan2(x, y - z));
        c.beginPath();
        c.moveTo(0, 0);
        c.lineTo(0, -len);
        c.lineTo(len * 0.39, -0.5 * len);
        c.lineTo(5, 0);
        paint(c, shadow, 0.24);
        for (let j = 1; j <= 9; j++)
          for (const side of [-1, 1]) {
            const u = j * 0.071 + 0.11;
            curve(c, 0, -len * u, side * len * 0.13, -len * (u + 0.062), side * len * 0.32, -len * (u + 0.29), rim, 0.38, j % 2 ? 0.44 : 0.71);
          }
        curve(c, 0.8, 0, 0.7, -len * 0.6, 0, -len, shadow, 0.45, 1.2);
        curve(c, 0, 0, -0.4, -len * 0.6, 0, -len, rim, 0.93, 1.14);
        c.restore();
      }
    }
    for (let j = 0; j < 170; j++) dot(c, range(-43, 43), range(-44, 23), range(0.18, 0.86), j % 3 ? shadow : light, rand() * 0.31);
    c.restore();
    const silhouette = sheet(224, 224);
    silhouette.drawImage(c.canvas, 0, 0);
    silhouette.globalCompositeOperation = 'source-in';
    silhouette.fillStyle = col(shadow);
    silhouette.fillRect(0, 0, 224, 224);
    const soft = sheet(112, 112);
    soft.filter = 'blur(4px)';
    soft.drawImage(silhouette.canvas, 0, 0, 112, 112);
    return { image: c.canvas, mask: silhouette.canvas, soft: soft.canvas };
  }
  for (const dye of [mix(accent, ink, 0.12), tone(0.63, 0.82), tone(0.42, 0.43), tone(0.27, 0.75), tone(0.13, 0.74)]) {
    plates.push(specimen(false, dye), specimen(true, dye));
  }
  function stamp(c, img, x, y, size, angle, a = 1, aspect = 1) {
    c.save();
    c.translate(x, y);
    c.rotate(angle);
    c.globalAlpha *= a;
    c.drawImage(img, (-size * aspect) / 2, -size / 2, size * aspect, size);
    c.restore();
  }
  function fallen(c, x, y, size, angle, i, a) {
    const leaf = plates[i];
    stamp(c, leaf.soft, x + size * 0.06, y + size * 0.1, size * 1.12, angle, a * 0.7);
    stamp(c, leaf.mask, x + 1, y + 1.6, size, angle, a * 0.8);
    stamp(c, leaf.image, x, y, size, angle, a);
  }

  // Arc length keeps the courses evenly spaced through both bends.
  const g = sheet();
  const path = (u) => (phone ? [172 + 0.61 * u - 64 * sin(u / 110), 318 - u] : [585 + u, 376 - 0.55 * u + 112 * sin(u / 175)]);
  const stations = [];
  let distance = 0;
  let [px, py] = path(-1000);
  for (let u = -999; u <= 1000; u++) {
    const [x, y] = path(u),
      dx = x - px,
      dy = y - py,
      d = hypot(dx, dy);
    for (; stations.length < distance + d;) {
      const f = (stations.length - distance) / d;
      stations.push([px + dx * f, py + dy * f, -dy / d, dx / d]);
    }
    distance += d;
    px = x;
    py = y;
  }
  function pos(s, q) {
    const [x, y, nx, ny] = stations[floor(s)];
    return [x + nx * q + ny * (s % 1), y + ny * q - nx * (s % 1)];
  }
  const span = phone ? 103 : 191,
    edge = span + unit * 33;
  const start = distance * 0.5 - (phone ? 570 : 925),
    end = distance - start;
  g.fillStyle = col(tone(0.048, 0.48));
  g.fillRect(0, 0, w, h);
  for (let i = 0; i < (phone ? 60 : 120); i++)
    pool(g, rand() * w, rand() * h, range(40, 200), range(35, 90), i % 3 ? accent : shadow, i % 3 ? 0.054 : 0.26, rand() * PI);
  const ribbon = (width, color, a) => {
    g.beginPath();
    for (let s = start; s <= end; s += 3) g.lineTo(...pos(s, -width));
    for (let s = end; s >= start; s -= 3) g.lineTo(...pos(s, width));
    g.closePath();
    paint(g, color, a);
  };
  ribbon(edge + 3, shadow, 0.54);
  ribbon(edge, tone(dark ? 0.026 : 0.34, 0.23), 1);

  // The cut faces are inset from chipped joints. Draw each lit bevel separately.
  function stone(map, s0, s1, q0, q1, kind) {
    const [cx, cy] = map((s0 + s1) * 0.5, (q0 + q1) * 0.5);
    if (cx < -65 || cx > w + 65 || cy < -65 || cy > h + 65) return;
    const pad = unit * 0.77;
    const pts = [];
    for (const [s, q] of [
      [s0 + pad, q0 + pad],
      [s1 - pad, q0 + pad],
      [s1 - pad, q1 - pad],
      [s0 + pad, q1 - pad]
    ]) {
      const [x, y] = map(s, q);
      pts.push([x + range(-0.55, 0.55) * unit, y + range(-0.55, 0.55) * unit]);
    }
    const cut = [];
    for (let i = 0; i < 4; i++) {
      const [x, y] = pts[i],
        [X, Y] = pts[(i + 1) % 4];
      const d = hypot(X - x, Y - y),
        a = min(0.18, (unit * range(1, 4)) / d),
        b = min(0.16, (unit * range(1, 3)) / d);
      const n = range(0.25, 0.72);
      cut.push(
        [x + (X - x) * a, y + (Y - y) * a],
        [x + (X - x) * n + range(-0.63, 0.63), y + (Y - y) * n + range(-0.63, 0.63)],
        [X + (x - X) * b, Y + (y - Y) * b]
      );
    }
    const sat = range(0.18, 0.66);
    const v = (kind === 1 ? 0.29 : kind === 2 ? 0.11 : 0.178) + range(-0.044, 0.051);
    g.beginPath();
    for (const pt of cut) g.lineTo(...pt);
    g.closePath();
    g.fillStyle = grad(
      g.createLinearGradient(cx - 9, cy - 14, cx + 8, cy + 18),
      [0, tone(v + (dark ? 0.039 : -0.052), sat)],
      [0.44, tone(v, sat)],
      [1, tone(v + (dark ? -0.045 : 0.045), sat)]
    );
    g.fill();
    g.save();
    g.clip();
    for (let i = 0; i < 11; i++) {
      const x = cx + range(-24, 24) * unit,
        y = cy + range(-18, 18) * unit;
      g.beginPath();
      g.ellipse(x, y, range(0.4, 6) * unit, range(0.3, 1.7) * unit, range(-1, 0.4), 0, tau);
      paint(g, i % 3 ? shadow : light, i % 3 ? 0.093 : 0.042);
    }
    g.restore();
    for (let i = 0; i < cut.length; i++) {
      const [x, y] = cut[i],
        [X, Y] = cut[(i + 1) % cut.length],
        l = (Y - y) * 0.62 - (X - x);
      g.beginPath();
      g.moveTo(x, y);
      g.lineTo(X, Y);
      stroke(g, l < 0 ? light : shadow, l < 0 ? range(0.07, 0.22) : 0.38, unit * range(0.8, 2.2));
    }
  }
  const arch = (s, q) => pos(s + unit * 80 * (1 - (q / span) ** 2), q);
  let row = 0;
  for (let s = start; s < end;) {
    const next = s + unit * range(23, 31);
    for (let q = -span; q < span;) {
      let Q = q + range(38, 54) * unit * (q === -span && row % 2 ? 0.5 : 1);
      if (Q > span - unit * 20) Q = span;
      stone(arch, s, next, q, Q, 0);
      q = Q;
    }
    s = next;
    row++;
  }
  for (const side of [-1, 1]) {
    for (const [offset, width, length, kind] of [
      [0, 12, 15, 2],
      [13, 20, 52, 1]
    ]) {
      const q = side * (span + offset * unit);
      for (let s = start; s < end;) {
        const S = s + length * unit * range(0.84, 1.19);
        stone(pos, s, S, min(q, q + side * width * unit), max(q, q + side * width * unit), kind);
        s = S;
      }
    }
  }

  // Low planting beside the kerb. Reuse a few tufts, ferns and seed heads.
  function plant(index) {
    const c = sheet(156, 156);
    c.translate(78, 78);
    const blade = tone(range(0.24, 0.37), range(0.18, 0.86));
    const bright = mix(blade, light, 0.25);
    pool(c, 5, 6, 56, 48, shadow, 0.7);
    function leaflet(x, y, a, l, r, color) {
      c.save();
      c.translate(x, y);
      c.rotate(a);
      c.beginPath();
      c.moveTo(0, 0);
      c.quadraticCurveTo(-r * 0.8, -l * 0.66, 0, -l);
      c.quadraticCurveTo(r, -l * 0.46, 0, 0);
      paint(c, color);
      stroke(c, shadow, 0.75, 0.66);
      c.beginPath();
      c.moveTo(0, 0);
      c.quadraticCurveTo(-r * 0.8, -l * 0.66, 0, -l);
      stroke(c, bright, 0.6, 0.75);
      curve(c, 0, 0, r * 0.08, -l * 0.4, 0, -l * 0.85, light, 0.28, 0.7);
      c.restore();
    }
    for (let i = 0; i < 13; i++) {
      const a = sin(i * 2.4) * 1.13 + i * 0.27,
        l = range(22, 67),
        sway = range(-18, 18);
      const color = mix(blade, shadow, range(0.12, 0.75));
      if (index === 0 || index === 3) {
        leaflet(12 * sin(2 * i), 6 * cos(i), a * 0.68, l, index ? range(19, 31) : range(3, 9), color);
        continue;
      }
      c.save();
      c.rotate(a);
      curve(c, 0, 0, sway * 0.1, -l * 0.5, sway, -l, blade, 0.9, 1);
      const n = index === 1 ? 10 : 4;
      for (let j = 1; j <= n; j++) {
        const t = j / n,
          x = sway * t * t,
          y = -t * l;
        if (index === 4) {
          dot(c, x, y, 2, shadow, 0.8);
          dot(c, x - 0.5, y - 0.7, range(0.8, 2.1), i % 3 ? bright : accent, 0.85);
        } else {
          for (const d of [-1, 1]) leaflet(x, y, d * (1.3 - 0.72 * t) + sway / 36, (1.22 - t) * l * 0.31 + 4, index === 1 ? 4 : 11, color);
        }
      }
      c.restore();
    }
    return c.canvas;
  }
  const plants = Array.from({ length: 5 }, (_, i) => plant(i));
  for (let i = 0; i < (phone ? 175 : 205); i++) {
    const side = rand() < 0.5 ? 1 : -1;
    const [x, y] = pos(range(start, end), side * (edge + range(25, 390) * unit));
    if (x < -100 || x > w + 100 || y < -100 || y > h + 100) continue;
    stamp(g, plants[i % 5], x, y, range(89, 209) * unit, rand() * tau, range(0.31, 0.78));
  }
  for (const side of [-1, 1]) {
    for (let s = start; s < end; s += range(7, 22) * unit) {
      const [x, y] = pos(s, side * (edge + range(6, 23) * unit));
      stamp(g, plants[rand() < 0.6 ? 0 : floor(rand() * 5)], x, y, range(20, 69) * unit, rand() * tau, 0.94);
      for (let i = 0; i < 7; i++) dot(g, x + range(-16, 16), y + range(-16, 16), rand() * 1.5, rand() < 0.4 ? light : shadow, rand() * 0.32);
    }
    for (let k = 0; k < 11; k++) {
      const center = range(start + 50, end - 50);
      for (let i = 0; i < 4; i++) {
        const [x, y] = pos(center + range(-54, 54), side * (edge - range(-14, 28) * unit));
        fallen(g, x, y, unit * range(15, 35), rand() * tau, floor(range(1, 9)), range(0.43, 0.85));
      }
    }
  }
  for (let i = 0; i < (phone ? 12 : 24); i++) {
    const [x, y] = pos(range(start, end), range(-1, 1) * span);
    fallen(g, x, y, range(21, 46) * unit, rand() * tau, floor(range(0, 8)), range(0.37, 0.84));
  }

  // Slatted seat with cast iron arms. Its high back casts a separate comb of shadows.
  function bench(x, y, angle, z) {
    g.save();
    g.translate(x, y);
    g.rotate(angle);
    g.scale(z, z);
    const rect = (x, y, w, h, r, fill, line, alpha = 1) => {
      g.beginPath();
      g.roundRect(x, y, w, h, r);
      g.fillStyle = fill;
      g.fill();
      if (line) stroke(g, line, alpha, 0.9);
    };
    const metal = mix(shadow, light, 0.135),
      steel = mix(accent, light, 0.54);
    const bevel = (x, y, u, v, base) =>
      grad(g.createLinearGradient(x, y, u, v), [0, shadow], [0.13, steel], [0.28, base], [0.62, metal], [0.91, shadow], [1, base]);
    pool(g, 5, 12, 174, 79, shadow, 0.85);
    for (let i = 0; i < 6; i++) rect(-110 + 16, -30 + 12 * i + 20, 220, 10, 2, col(shadow, dark ? 0.68 : 0.31));
    for (const dir of [-1, 1]) {
      const x = dir * 91;
      rect(x - 5, -35, 11, 79, 4, col(shadow), metal);
      for (const y of [-27, 30]) {
        dot(g, x, y, 9, shadow);
        dot(g, x, y, 6, metal);
      }
    }
    for (let i = 0; i < 6; i++) {
      const y = -32 + i * 11;
      const wood = tone(range(0.46, 0.57), range(0.45, 0.83));
      rect(-114, y, 228, 11, 2, col(shadow));
      rect(
        -113,
        y,
        226,
        9.5,
        2,
        grad(
          g.createLinearGradient(0, y, 0, y + 10),
          [0, steel],
          [0.14, wood],
          [0.66, mix(wood, shadow, 0.22)],
          [0.91, mix(wood, shadow, 0.5)],
          [1, shadow]
        ),
        shadow
      );
      for (let j = 0; j < 18; j++) {
        const x = range(-110, 87),
          v = range(y + 1, y + 8);
        curve(g, x, v, x + 6, v + range(-2, 2), min(111, x + range(12, 66)), v, rand() < 0.4 ? light : shadow, range(0.19, 0.36), range(0.29, 0.91));
      }
      for (const x of [-91, 91]) {
        dot(g, x, y + 5, 1.9, shadow);
        dot(g, x - 0.32, y + 4.57, 1.27, steel);
        dot(g, x + 0.11, y + 4.75, 0.71, metal);
      }
    }
    for (const dir of [-1, 1]) {
      g.save();
      g.scale(dir, 1);
      rect(95, -33, 8, 66, 4, col(shadow, 0.7));
      rect(92, -36, 8, 69, 4, bevel(92, 0, 100, 0, steel), shadow);
      for (const y of [-33, 28]) {
        dot(g, 96, y, 6, shadow);
        dot(g, 96, y, 4.7, metal);
        dot(g, 96, y, 3, steel);
        dot(g, 96, y, 2, shadow);
        dot(g, 95, y - 1, 1.25, steel);
      }
      for (const y of [-22, 17]) {
        g.beginPath();
        g.arc(101, y, 5, -1.7, 3.8);
        stroke(g, shadow, 1, 3.6);
        stroke(g, steel, 0.8, 1.1);
      }
      g.restore();
    }
    rect(-116, 36, 232, 13, 4, bevel(0, 36, 0, 49, tone(0.4, 0.6)), shadow);
    rect(-111, 37, 222, 6, 2, col(tone(0.37, 0.64)), steel, 0.68);
    for (const x of [-105, -92, 92, 105]) {
      dot(g, x, 40, 2.5, shadow);
      dot(g, x - 0.5, 39.6, 1.54, steel);
    }
    fallen(g, -55, -9, 34, 0.74, 0, 1);
    fallen(g, -69, 5, 22, -0.55, 3, 0.94);
    g.restore();
  }
  const seat = phone ? [282, 541, -1.09, 0.58] : [783, 653, -0.165, 1.02];
  bench(...seat);

  if (dark) {
    pool(g, 0.17 * w, 0.85 * h, 212 * unit, 103 * unit, accent, 0.093, -0.86);
    pool(g, 0.85 * w, 0.15 * h, 241 * unit, 96 * unit, accent, 0.087, -0.74);
  }
  // Branches break up the light on the paving, with softer shadows at the tips.
  const shade = sheet(Math.ceil(w / 2), Math.ceil(h / 2));
  shade.scale(0.5, 0.5);
  function cast(x, y, a, l, d) {
    const X = x + l * cos(a),
      Y = y + l * sin(a);
    curve(shade, x, y, (x + X) / 2 + sin(a) * l * 0.16, (y + Y) / 2 - cos(a) * l * 0.16, X, Y, shadow, 0.93, d * d * 0.88);
    if (d > 1) {
      cast(X, Y, a + range(-0.55, 0.09), l * range(0.6, 0.9), d - 1);
      cast(X, Y, a + range(0.23, 1.08), l * range(0.55, 0.93), d - 1);
    } else
      for (let j = 0; j < 12; j++) {
        const s = range(26, 104) * unit;
        stamp(shade, plates[0].mask, X + range(-60, 60) * unit, Y + range(-60, 60) * unit, s, rand() * tau, 0.82);
      }
  }
  if (phone) {
    cast(-20, -10, 0.6, 83, 5);
    cast(w + 24, 388, 2, 77, 5);
  } else {
    cast(-15, 12, 0.54, 174, 6);
    cast(758, -44, 0.35, 123, 5);
    cast(w + 20, 440, 2.3, 133, 5);
    cast(349, h + 10, -2.3, 96, 5);
  }
  g.save();
  g.globalAlpha = dark ? 0.59 : 0.16;
  g.filter = 'blur(' + (phone ? 4 : 7) + 'px)';
  g.drawImage(shade.canvas, 0, 0, w, h);
  g.restore();

  // A stippled wash, then a soft reserve around the composing area.
  const grain = sheet(192, 192);
  const texture = grain.createImageData(192, 192);
  for (let j = 0; j < texture.data.length; j += 4) {
    const a = rand(),
      rgb = a < 0.56 ? shadow : light;
    texture.data[j] = rgb[0];
    texture.data[j + 1] = rgb[1];
    texture.data[j + 2] = rgb[2];
    texture.data[j + 3] = floor(rand() ** 2 * (a < 0.56 ? (dark ? 62 : 32) : 15));
  }
  grain.putImageData(texture, 0, 0);
  g.fillStyle = g.createPattern(grain.canvas, 'repeat');
  g.fillRect(0, 0, w, h);
  function reserve(x, y) {
    const a = phone ? abs(x - 195) / 288 : abs(x - 585) / 608;
    const b = phone ? abs(y - 326) / 186 : abs(y - 360) / 269;
    const r = (a ** 4 + b ** 4) ** 0.25;
    const bottom = phone ? ease((y - 601) / 82) : 0;
    return (1 - 0.96 * (1 - ease((r - 0.41) / 0.65))) * (1 - bottom * 0.83);
  }
  const veil = sheet(Math.ceil(w / 4), Math.ceil(h / 4));
  const mask = veil.createImageData(veil.canvas.width, veil.canvas.height);
  for (let j = 0; j < mask.data.length; j += 4) {
    const x = ((j / 4) % mask.width) * 4,
      y = floor(j / 4 / mask.width) * 4;
    mask.data[j] = paper[0];
    mask.data[j + 1] = paper[1];
    mask.data[j + 2] = paper[2];
    mask.data[j + 3] = 255 * (1 - reserve(x, y) * (dark ? 0.99 : 0.86));
  }
  veil.putImageData(mask, 0, 0);
  g.drawImage(veil.canvas, 0, 0, w, h);

  // The nearest two boughs turn as one piece in the wind. Coordinates follow
  // the stems out from the corner, with each petiole anchored to its twig.
  function bough(fan) {
    const c = sheet(450, 340);
    const bark = tone(0.42, 0.52),
      shine = mix(accent, ink, 0.5);
    function branch(x, y, u, v, X, Y, d) {
      c.beginPath();
      c.moveTo(x, y + d);
      c.quadraticCurveTo(u, v + d * 0.42, X, Y);
      c.quadraticCurveTo(u, v - d * 0.62, x, y - d);
      paint(c, mix(bark, shadow, 0.71));
      curve(c, x, y - d, u, v - d * 0.62, X, Y, bark, 0.95, max(0.75, d * 0.14));
      curve(c, x, y + d, u, v + d * 0.42, X, Y, shine, 0.63, 0.77);
    }
    const leaves = [];
    function spray(x, y, u, v, X, Y, l, angles, shade) {
      branch(x, y, u, v, X, Y, 1.9);
      const theta = atan2(Y - v, X - u);
      curve(c, X, Y, X + cos(theta + 0.34) * 16, Y + sin(theta + 0.34) * 16, X + cos(theta - 0.1) * 24, Y + sin(theta - 0.1) * 24, bark, 0.89, 1);
      dot(c, X, Y, 2, shine, 0.77);
      for (const a of angles) {
        const s = l * range(0.75, 1.16);
        const xx = X + ((8 * cos(a) + 49 * sin(a)) * s) / 112;
        const yy = Y + ((8 * sin(a) - 49 * cos(a)) * s) / 112;
        leaves.push([xx, yy, s, a, shade + (fan ? 1 : 0), range(0.73, 1)]);
      }
    }
    branch(-18, 19, 97, 103, 269, -16, 10);
    branch(10, 38, 27, 84, 38, 164, 5);
    branch(139, 44, 174, 49, 260, 76, 3);
    branch(35, 128, 54, 164, 108, 177, 2);
    spray(45, 48, 28, 63, 59, 119, 108, [1.32, 2.4, 3.8], 8);
    spray(67, 50, 91, 26, 121, 22, 121, [0.6, 1.83, 2.62], 8);
    spray(38, 163, 36, 195, 14, 213, 82, [1.3, 2.24, 3.4], 6);
    spray(185, 31, 206, 16, 243, 40, 86, [1.14, 2.27], 6);
    spray(229, 68, 257, 72, 303, 56, 70, [0.76, 1.71], 4);
    spray(226, 8, 234, 5, 280, 0, 85, [0.76, 2.18], 8);
    spray(39, 155, 60, 189, 92, 198, 75, [1.97, 2.96], 4);
    spray(29, 91, 10, 110, 14, 143, 120, [2, 3.12], 8);
    spray(64, 49, 94, 55, 105, 90, 120, [1.13, 2.25, 3.58], 6);
    spray(196, 57, 230, 70, 234, 96, 98, [1.94, 2.96], 2);
    spray(77, 47, 114, 49, 121, 12, 123, [0.8, 1.77], 4);
    spray(34, 112, 36, 127, 68, 132, 107, [1.84, 2.9], 2);
    spray(6, 34, 41, 46, 66, 34, 136, [0.67, 1.75, 2.72], 6);
    spray(15, 35, 3, 53, 18, 85, 106, [1.37, 2.25], 4);
    for (const [x, y, l, a, i, k] of leaves) {
      const leaf = plates[i];
      stamp(c, leaf.soft, x + 5, y + 7, l * 1.1, a, dark ? 0.84 : 0.19);
      stamp(c, leaf.image, x, y, l, a, k * (dark ? 0.88 : 0.81));
    }
    if (phone && fan) {
      c.globalCompositeOperation = 'destination-in';
      c.fillStyle = grad(c.createLinearGradient(0, 0, 0, 126), [0, ink, 0], [0.38, ink, 0.12], [1, ink]);
      c.fillRect(0, 0, 450, 340);
    }
    return c.canvas;
  }
  const maple = bough(false),
    maidenhair = bough(true);

  // The sun grazes the path from the upper left. A falling leaf shrinks
  // towards its contact shadow. Its foreshortening comes from two tilted
  // planes meeting along a flexible midrib, then a spin about the view axis.
  function fly(c, f) {
    const { x, y, z, size, a, roll, pitch, opacity, kind } = f;
    const plate = plates[kind];
    const l = size / (1 - 0.729 * z),
      co = cos(pitch),
      si = sin(pitch);
    c.save();
    c.translate(x, y);
    c.rotate(a);
    c.globalAlpha = opacity;
    for (const side of [-1, 1]) {
      const r = roll + side * (0.14 + 0.27 * z);
      c.save();
      c.transform(cos(r), si * sin(r), 0, co, 0, 0);
      const sideLight = sin(r) * 0.62 + si * 0.38;
      const left = side < 0 ? -l / 2 : -0.23,
        src = side < 0 ? 0 : 112;
      c.drawImage(plate.image, src, 0, 112, 224, left, -l / 2, l / 2 + 0.23, l);
      if (sideLight > 0.05) {
        c.globalAlpha *= sideLight * (dark ? 0.62 : 0.29);
        c.drawImage(plate.mask, src, 0, 112, 224, left, -l / 2, l / 2 + 0.23, l);
      }
      c.restore();
    }
    c.restore();
  }
  // Start with a spread of altitudes, including a few large leaves near
  // the viewer. The wind varies in strength and direction on every descent.
  const layout = phone
    ? [
        [256, 82, 0.12, 33, 0],
        [61, 160, 0.52, 29, 3],
        [364, 209, 0.3, 25, 2],
        [128, 528, 0.22, 29, 1],
        [42, 577, 0.67, 33, 0],
        [365, 476, 0.57, 28, 4],
        [166, 68, 0.79, 28, 1],
        [318, 141, 0.94, 29, 4],
        [178, 574, 0.6, 30, 2]
      ]
    : [
        [213, 590, 0.11, 51, 0],
        [846, 113, 0.21, 51, 1],
        [1054, 256, 0.58, 39, 0],
        [500, 90, 0.52, 43, 0],
        [74, 355, 0.3, 39, 3],
        [577, 694, 0.42, 47, 2],
        [966, 561, 0.16, 41, 0],
        [324, 157, 0.75, 34, 3],
        [88, 744, 0.78, 45, 2],
        [1112, 66, 0.05, 36, 4],
        [396, 617, 0.84, 42, 1],
        [656, 172, 0.83, 33, 4],
        [307, 698, 0.64, 42, 3],
        [80, 486, 0.92, 38, 1],
        [1090, 315, 0.73, 47, 1]
      ];
  const flights = layout.map(([x, y, phase, size, kind], i) => ({
    x,
    y,
    phase,
    size,
    kind,
    duration: range(8.7, 14),
    angle: range(-2.7, 2.7),
    rock: i % 3 === 2 ? 1.95 : 0.53 + 0.1 * (i % 4),
    freq: range(1.5, 2.9),
    wind: range(0.63, 1.35),
    twist: (i % 2 ? 1 : -1) * range(0.5, 1.35)
  }));
  const settle = (v) => (v < 0.73 ? v : 0.73 + 0.09 * (1 - (1 - clip((v - 0.73) / 0.18)) ** 2));
  const air = [],
    wake = [];
  let last = null,
    debt = 0;
  function gust(x, y, dx, dy, t) {
    const dist = hypot(dx, dy) || 1;
    const swirl = range(-1.16, 1.16),
      r = range(65, 145) * unit;
    wake.push({
      x,
      y,
      vx: (r * (swirl * dy - dx * 0.4)) / dist,
      vy: (r * (-swirl * dx - dy * 0.4)) / dist,
      birth: t,
      spin: range(-4.2, 4.2),
      angle: range(-PI, PI),
      lift: range(0.38, 0.72),
      size: range(24, 41) * (phone ? 0.75 : 1),
      kind: floor(rand() * 4),
      life: range(1.6, 2.6)
    });
    if (wake.length > 21) wake.shift();
  }
  return function draw(ctx, t, p) {
    ctx.drawImage(g.canvas, 0, 0);
    const wind = sin(t * 0.72) * 0.65 + sin(t * 1.37) * 0.29;
    const scale = phone ? 0.49 : 1;
    ctx.save();
    ctx.translate(-9, -12);
    ctx.rotate(0.014 * wind + p.dy * p.power * 0.016);
    ctx.scale(scale, scale);
    ctx.drawImage(maple, 0, 0);
    ctx.restore();
    ctx.save();
    ctx.translate(w + (phone ? 30 : 0), phone ? 658 : h + 11);
    ctx.rotate(0.023 * wind - p.dx * p.power * 0.021);
    const fanScale = phone ? 0.445 : scale;
    ctx.scale(-fanScale, -fanScale);
    ctx.drawImage(maidenhair, 0, 0);
    ctx.restore();
    air.length = 0;
    for (const f of flights) {
      const cycle = t / f.duration + f.phase,
        n = floor(cycle),
        u = cycle - n;
      const s = (settle(u) - settle(f.phase)) * f.duration,
        a = f.angle + n * 7.64;
      const sway = (v) => sin(v * f.freq * 0.84 + a) * 26 + sin(v * 0.56 + a) * 44;
      const speed = (0.86 + 0.47 * cos(a + 2.6)) * f.wind;
      const z = 1 - ease(u / 0.91);
      const drift = unit * (s * 9 * speed + (sway(s) - sway(0)) * 0.69 * f.wind + 38 * sin(4 * n) + wind * 16 * z);
      let x = f.x + drift + 22 * p.dx * p.power * z * unit;
      let y = f.y + unit * (s * (6 + 4 * sin(a)) + (cos(s * f.freq + a) - cos(a)) * 16 + sin(n * 1.46) * 26) + p.dy * p.power * 20 * z;
      const d = hypot(x - p.x, y - p.y);
      if (d < 155 * unit && p.power > 0) {
        const lift = ease(1 - d / (155 * unit)) * p.power * (0.25 + 0.75 * z);
        const dir = atan2(y - p.y, x - p.x) + 0.43;
        x += cos(dir) * lift * 84 * unit;
        y += sin(dir) * lift * 84 * unit;
      }
      const opacity = reserve(x, y) * ease(u / 0.065) * ease((1 - u) / 0.104);
      if (opacity < 0.023) continue;
      air.push({
        x,
        y,
        z,
        a: a + f.twist * s * 0.77 + 0.47 * sin(s * f.freq + a),
        roll: (f.rock * sin(s * f.freq * 0.81 + a * 0.31) + 0.17 * sin(a + s * 0.65)) * min(1, z * 4),
        pitch: (0.65 * sin(s * f.freq * 1.27 + a * 0.24) + 0.2 * cos(a + s * 0.64)) * min(1, z * 5),
        opacity,
        size: f.size * (1 + 0.11 * sin(n * 6.86)),
        kind: f.kind
      });
    }
    if (last && last.gesture === p.gesture && t > last.t && t - last.t < 0.25 && p.power > 0.13 && last.power > 0.1) {
      const dx = p.x - last.x,
        dy = p.y - last.y,
        dist = hypot(dx, dy);
      const step = phone ? 21 : 34;
      if (dist > 0 && dist < 0.45 * w) {
        for (let i = step - debt; i <= dist; i += step) gust(last.x + (dx * i) / dist, last.y + (dy * i) / dist, dx, dy, t);
        debt = (debt + dist) % step;
      }
    }
    if (last && t < last.t) wake.length = 0;
    last = { x: p.x, y: p.y, t, power: p.power, gesture: p.gesture };
    for (let i = wake.length - 1; i >= 0; i--) {
      const f = wake[i],
        dt = t - f.birth,
        u = dt / f.life;
      if (u >= 1) {
        wake.splice(i, 1);
        continue;
      }
      const z = f.lift * sin(PI * Math.sqrt(u)),
        k = 1 - (1 - u) ** 3;
      const x = f.x + k * f.vx + unit * 22 * sin(f.angle + dt * 4) * z,
        y = f.y + k * f.vy + unit * 32 * u;
      air.push({
        x,
        y,
        z,
        a: f.angle + f.spin * k + dt,
        roll: sin(dt * 5 + f.angle) * z * 2.1,
        pitch: cos(f.angle + dt * 3) * z * 1.5,
        opacity: ease(dt / 0.14) * ease((1 - u) / 0.52) * (0.15 + 0.85 * reserve(x, y)),
        size: f.size,
        kind: f.kind
      });
    }
    for (const tap of p.taps) {
      for (let i = 0; i < 8; i++) {
        const u = (tap.age - i * 0.035) / (2.9 + 0.5 * sin(i));
        if (u <= 0 || u >= 1) continue;
        const z = sin(PI * Math.sqrt(u)) * (0.45 + 0.23 * cos(i * 7)),
          a = i * 2.4 + u * 1.38;
        const r = (14 + (1 - (1 - u) ** 3) * (144 + 47 * sin(i * 8))) * unit;
        const x = tap.x + r * cos(a) + u * 60 * unit,
          y = tap.y + r * 0.77 * sin(a);
        air.push({
          x,
          y,
          z,
          a: a + sin(i) * u * 9,
          roll: sin(a + u * 8) * z * 3,
          pitch: cos(i + u * 7) * z * 1.8,
          opacity: ease(u * 12) * ease((1 - u) * 3) * (0.17 + 0.83 * reserve(x, y)),
          size: (34 + 11 * sin(i)) * (phone ? 0.72 : 1),
          kind: i % 5
        });
      }
    }
    air.sort((a, b) => a.z - b.z);
    for (const f of air) {
      const off = unit * (2 + f.z * 108),
        l = f.size * (1 + f.z * 0.57);
      const k = ease(f.z * 5),
        opacity = f.opacity * (dark ? 0.96 : 0.32) * (1 - 0.32 * f.z);
      const aspect = 0.68 + 0.32 * abs(cos(f.roll));
      if (k > 0) stamp(ctx, plates[f.kind].soft, f.x + 0.66 * off, f.y + off, l, f.a, opacity * k, aspect);
      if (k < 1) stamp(ctx, plates[f.kind].mask, f.x + 0.66 * off, f.y + off, l, f.a, opacity * (1 - k), aspect);
    }
    for (const f of air) fly(ctx, f);
  };
};

export default park;
