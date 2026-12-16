import { markFeature } from '@boite/contracts';
import { cloud, disk, gradient, mix, paint, rng, sheet, softCentre, tau } from '../drawing';

markFeature('boite-feature:draft-backdrop');

// A mobile astronomical chart. A satellite's dark hemisphere always
// faces away from the aperture, even as the orbit tips towards the cursor.
/** @type {import('../drawing').SceneFactory} */
const dial = ({ w, h, paper, ink, accent, phone }) => {
  const r = rng(179),
    k = phone ? 0.75 : 1,
    cy = phone ? 321 : 367,
    cx = w / 2;
  const minor = mix(accent, ink, 0.45);
  function scratch(c, x, y, v, b) {
    c.fillStyle = paint(v, b);
    c.fillRect(x - 1, y - 1, 2, 2);
    c.fillRect(x - 4, y - 0.5, 8, 1);
    c.fillRect(x - 0.5, y - 4, 1, 8);
  }
  const sky = sheet(w, h, (c) => {
    cloud(c, cx, cy, 520 * k, 473, accent, 0.085);
    for (let j = 0; j < (phone ? 295 : 685); j++) {
      const x = r() * w,
        y = r() * h;
      if (((x - cx) / (w * 0.39)) ** 2 + ((y - cy) / 167) ** 2 < 1) continue;
      if (j % 29 === 0) scratch(c, x, y, accent, 0.24 + r() * 0.4);
      else disk(c, x, y, 0.36 + r() * 0.85, j % 7 === 0 ? accent : ink, 0.08 + r() * 0.38);
    }
    for (let i = 0; i < 2; i++)
      for (let j = 0; j < 90; j++) {
        const a = r() * tau,
          z = (i ? 485 : 301) + (r() * 2 - 1) * r() * 29;
        disk(c, cx + Math.cos(a) * z * k, cy + Math.sin(a) * z, 0.7 + r() * 0.8, accent, 0.22 + r() * 0.36);
      }
  });
  function pointer(c, x, y, s, val) {
    c.save();
    c.translate(x, y);
    c.rotate(s);
    c.strokeStyle = paint(val, 0.68);
    c.lineWidth = 1;
    c.beginPath();
    c.moveTo(-4, -7);
    c.lineTo(1, 0);
    c.lineTo(-4, 7);
    c.stroke();
    c.restore();
  }
  function gear(radius, steps, spacing, strength) {
    const b = Math.ceil(radius + 28);
    const img = sheet(2 * b, 2 * b, (c) => {
      c.translate(b, b);
      c.strokeStyle = paint(ink, 0.16);
      c.lineWidth = 0.85;
      c.beginPath();
      c.arc(0, 0, radius, 0, tau);
      c.stroke();
      for (let i = 0; i < steps; i++) {
        c.rotate(tau / steps);
        const key = i % (spacing * 3) === 0,
          mid = i % spacing === 0;
        c.fillStyle = paint(mid ? accent : ink, strength * (key ? 0.94 : mid ? 0.74 : 0.33));
        c.fillRect(radius + 3, -0.48, key ? 14 : mid ? 9 : 4, key ? 1.6 : 1);
        if (key) disk(c, radius + 22, 0, 1.3, minor, 0.8);
      }
      for (let i = 0; i < 4; i++) {
        c.rotate(tau * 0.25);
        c.strokeStyle = paint(accent, 0.68);
        c.lineWidth = 1.27;
        c.beginPath();
        c.arc(0, 0, radius - 5, i * 0.11, 0.26 + i * 0.11);
        c.stroke();
      }
    });
    return (c, a) => {
      c.save();
      c.rotate(a);
      c.drawImage(img, -b, -b);
      c.restore();
    };
  }
  const small = gear(234, 216, 6, 1),
    large = gear(314, 324, 9, 0.84);
  function moon(c, x, y, radius, angle, v, phase) {
    c.save();
    c.translate(x, y);
    c.rotate(angle);
    cloud(c, 0, 0, radius * 2.7, radius * 2.7, v, 0.13);
    disk(c, 0, 0, radius, paper);
    c.beginPath();
    c.arc(0, 0, radius, 0, tau);
    c.fillStyle = gradient(c.createRadialGradient(-radius * 0.73, -radius * 0.49, 1, 0, 0, radius * 1.72), [
      [0, v, 0.86],
      [0.48, v, 0.27],
      [0.73, v, 0.04],
      [1, v, 0]
    ]);
    c.fill();
    c.strokeStyle = paint(v, 0.72);
    c.lineWidth = 1.3;
    c.stroke();
    c.beginPath();
    c.arc(0, 0, radius, -Math.PI / 2, Math.PI / 2);
    c.ellipse(0, 0, Math.abs(phase) * radius, radius, 0, Math.PI / 2, -Math.PI / 2, phase < 0);
    c.fillStyle = paint(paper, 0.85);
    c.fill();
    c.restore();
  }
  const tracks = [
    [531, 241, -0.49, 3.98, 0.166, 13],
    [464, 295, 0.38, -1.02, -0.122, 27],
    [354, 347, 0, 1.89, 0.12, 7]
  ];
  const rim = sheet(502, 502, (c) => {
    c.translate(251, 251);
    c.fillStyle = gradient(c.createRadialGradient(0, 0, 173, 0, 0, 250), [
      [0, paper, 0.99],
      [0.42, paper, 0.94],
      [0.49, accent, 0.32],
      [0.56, accent, 0.085],
      [1, accent, 0]
    ]);
    c.fillRect(-251, -251, 502, 502);
    disk(c, 0, 0, 208, paper);
    c.beginPath();
    c.arc(0, 0, 208, 0, tau);
    c.strokeStyle = paint(accent, 0.67);
    c.lineWidth = 1.3;
    c.stroke();
  });
  return function draw(c, t, p) {
    const ax = p.dx * p.power,
      ay = p.dy * p.power;
    c.drawImage(sky, 0, 0);
    c.save();
    c.translate(cx, cy);
    c.scale(phone ? 0.637 : 1, phone ? 0.86 : 1);
    c.save();
    c.transform(1 + ax * 0.02, ay * 0.16, ax * 0.08, 1 + ay * 0.05, ax * 9, ay * 10);
    large(c, t * 0.042);
    small(c, -t * 0.073);
    for (let i = 0; i < 6; i++) {
      const a = (i / 6) * tau + t * 0.042;
      c.strokeStyle = paint(ink, 0.12);
      c.lineWidth = 1;
      c.beginPath();
      c.moveTo(251 * Math.cos(a), 251 * Math.sin(a));
      c.lineTo(307 * Math.cos(a), 307 * Math.sin(a));
      c.stroke();
      pointer(c, 306 * Math.cos(a), 306 * Math.sin(a), a, accent);
    }
    c.restore();
    for (const [i, [rx, ry, s, a, v, b]] of tracks.entries()) {
      c.save();
      c.rotate((phone ? s * 1.73 : s) + 0.05 * Math.sin(0.28 * t + i) + 0.102 * ay);
      const z = a + t * v + 0.17 * ax;
      c.strokeStyle = paint(i === 1 ? accent : ink, i === 1 ? 0.37 : 0.2);
      c.lineWidth = 1.1;
      c.setLineDash(i === 2 ? [2, 6] : []);
      c.beginPath();
      c.ellipse(0, 0, rx, ry, 0, 0, tau);
      c.stroke();
      c.setLineDash([]);
      const x = rx * Math.cos(z),
        y = ry * Math.sin(z);
      for (let j = 0; j < 14; j++) {
        const a0 = z - j * 0.039 * Math.sign(v);
        c.beginPath();
        c.ellipse(0, 0, rx, ry, 0, a0, a0 - 0.042 * Math.sign(v), v > 0);
        c.strokeStyle = paint(accent, 0.8 * (1 - j / 14));
        c.lineWidth = 1.35;
        c.stroke();
      }
      const size = b * (phone ? 1.15 : 1);
      moon(c, x, y, size, Math.atan2(y, x), i ? accent : minor, 0.31 + 0.4 * Math.sin(z));
      if (b > 20) {
        c.translate(x, y);
        c.rotate(-0.8 + Math.sin(t * 0.38) * 0.17);
        c.strokeStyle = paint(minor, 0.91);
        c.lineWidth = 1.55;
        c.beginPath();
        c.ellipse(0, 0, size * 1.64, size * 0.33, 0, -0.8, Math.PI + 0.8);
        c.stroke();
        c.strokeStyle = paint(accent, 0.48);
        c.lineWidth = 1;
        c.beginPath();
        c.ellipse(0, 0, size * 1.86, size * 0.37, 0, -0.86, Math.PI + 0.86);
        c.stroke();
      }
      c.restore();
    }
    c.drawImage(rim, -251, -251);
    const a = t * 0.148 - 1.3 + ax * 0.38,
      x = 208 * Math.cos(a),
      y = 208 * Math.sin(a);
    cloud(c, x, y, 65, 56, accent, 0.47);
    c.strokeStyle = paint(minor, 0.86);
    c.lineWidth = 2;
    c.beginPath();
    c.arc(0, 0, 208, a - 0.28, a + 0.28);
    c.stroke();
    disk(c, x, y, 3.7, minor);
    c.restore();
    softCentre(c, w, paper, phone);
  };
};

export default dial;
