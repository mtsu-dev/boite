import { markFeature } from '@boite/contracts';
import { cloud as halo, gradient as stops, mix, paint as col, rng, sheet } from '../drawing';

markFeature('boite-feature:draft-backdrop');

/** @type {import('../drawing').SceneFactory} */
const minidisc = ({ w, h, paper, ink, accent, dark, phone }) => {
  const TAU = Math.PI * 2,
    { sin, cos, hypot } = Math;
  const white = dark ? ink : paper,
    black = dark ? paper : ink;
  const steel = mix(black, white, 0.58),
    ash = mix(black, white, 0.27);
  const frost = mix(accent, white, 0.61),
    smoke = mix(black, accent, 0.22);
  const deep = mix(black, accent, 0.49),
    ice = mix(accent, white, 0.28);
  const rand = rng(1937580);
  function layer(width, height, offsetX, offsetY, fn, scale = 1) {
    const s = sheet(width * scale, height * scale, (c) => {
      c.scale(scale, scale);
      c.translate(offsetX, offsetY);
      fn(c);
    });
    return (c) => c.drawImage(s, -offsetX, -offsetY, width, height);
  }
  const hi = phone ? 1 : 1.55;
  const grad = (c, x, y, X, Y, list) => stops(c.createLinearGradient(x, y, X, Y), list);
  const metal = [
    [0, black], [0.05, ash], [0.1, white], [0.23, steel], [0.36, ash], [0.45, black], [0.55, steel], [0.57, white],
    [0.68, ash], [0.78, steel], [0.9, white], [0.97, ash], [1, black]
  ];
  function shape(c, path, fill, line, lw = 1) {
    const p = typeof path === 'string' ? new Path2D(path) : path;
    if (fill) {
      c.fillStyle = fill;
      c.fill(p, 'evenodd');
    }
    if (line) {
      c.lineWidth = lw;
      c.strokeStyle = line;
      c.stroke(p);
    }
    return p;
  }
  function box(c, x, y, W, H, r, ...args) {
    const p = new Path2D();
    p.roundRect(x, y, W, H, r);
    return shape(c, p, ...args);
  }
  function circle(c, x, y, r, ...args) {
    const p = new Path2D();
    p.arc(x, y, r, 0, TAU);
    return shape(c, p, ...args);
  }
  function arc(c, r, a, b, color, width = 1) {
    c.beginPath();
    c.arc(0, 0, r, a, b);
    c.lineWidth = width;
    c.strokeStyle = color;
    c.stroke();
  }
  const rim = new Path2D(
    'M-235 -240 H193 Q198 -240 202 -236 L246 -192 Q250 -188 250 -182 V209 L224 235 Q220 239 214 239 H-207 Q-213 239 -217 235 L-246 206 Q-250 202 -250 196 V-225 Q-250 -240 -235 -240 Z'
  );
  function inset(c, f, fill, line, lw) {
    c.save();
    c.scale(f, f);
    shape(c, rim, fill, line, lw);
    c.restore();
  }
  function screw(c, x, y, scale, a) {
    c.save();
    c.translate(x, y);
    c.scale(scale, scale);
    const g = grad(c, -6, -10, 5, 11, metal);
    circle(c, 0, 0, 15, col(smoke, 0.3), col(white, 0.4), 1.2);
    circle(c, 0, 0, 12.5, col(black), g, 2);
    circle(c, 0, -1, 9, g, col(black), 0.9);
    circle(c, 0, -1, 7, col(steel, 0.32), col(white, 0.52), 0.7);
    c.rotate(a);
    shape(c, 'M-1 -6H1L1.7 -2L6 -1V1L2 1.8L1 6H-1L-2 2L-6 1V-1L-1.6 -2Z', col(black), col(white, 0.53), 0.62);
    c.restore();
  }
  const base = layer(
    672,
    664,
    332,
    301,
    (c) => {
      // Deep refractions in the machined edge, below the clear lid.
      c.lineJoin = 'round';
      c.save();
      c.translate(2, phone ? -20 : 27);
      c.shadowBlur = 42;
      c.shadowOffsetY = 16;
      c.shadowColor = col(black, 0.79);
      inset(c, 1, col(black, 0.9));
      c.restore();
      for (let i = 23; i >= 0; i--) {
        c.save();
        c.translate(-i * 0.37, phone ? -i : i);
        const wall = grad(c, -239, 166, 200, -140, [
          [0, deep], [0.04, accent], [0.14, smoke], [0.18, frost], [0.24, deep], [0.7, black], [0.91, accent],
          [1, smoke]
        ]);
        inset(
          c,
          1,
          wall,
          col(i === 20 || i === 7 ? white : i === 10 ? black : accent, i === 20 ? 0.84 : i === 7 ? 0.65 : i === 10 ? 0.9 : 0),
          i === 20 || i === 7 || i === 10 ? 1.4 : 0
        );
        c.restore();
      }
      c.save();
      if (phone) c.rotate(Math.PI);
      for (let i = 0; i < 5; i++) {
        const y = 242 + i * 3;
        box(c, -102 - i, y, 220, 1.3, 0, col(black, 0.49));
        box(c, -190 - i, y, 74, 1.3, 0, col(frost, 0.74));
      }
      for (let j = 0; j < 23; j++) {
        const y = j * 6 - 70;
        shape(c, `M-256 ${y + 15}l6 -13`, null, col(black, 0.68), 2.6);
        shape(c, `M-258 ${y + 18}l6 -13`, null, col(frost, 0.5), 1.6);
      }
      c.restore();
      inset(
        c,
        1,
        grad(c, -210, -210, 150, 230, [
          [0, accent], [0.03, deep], [0.23, smoke], [0.51, deep], [0.67, accent], [0.77, deep], [1, smoke]
        ]),
        col(ice, 0.93),
        2.6
      );
      inset(c, 0.973, col(black, 0.18), col(black, 0.82), 5);
      inset(c, 0.965, null, col(frost, 0.84), 1.3);
      for (const side of [-1, 1]) {
        c.save();
        c.scale(side, 1);
        for (let j = 0; j < 7; j++) {
          const d = 4 * j;
          shape(c, `M${219 + d} -178V-141L${177 + d} -101V95L${218 + d} 136V175`, null, col(j % 2 ? white : accent, 0.46), 1.35);
        }
        for (let j = 0; j < 12; j++) box(c, 227, -55 + j * 9, 13, 5, 1, col(black, 0.6), col(frost, 0.4));
        for (const flip of [-1, 1]) {
          c.save();
          c.scale(1, flip);
          shape(c, 'M140 230L140 205L172 175H220L240 155V198L211 229Z', col(accent, 0.48), col(ice, 0.66), 1.4);
          for (let i = 0; i < 5; i++) {
            const x = 127 + i * 5;
            shape(c, `M${x} 228V${185 + i * 4}L${184 + i * 4} 123H235`, null, col(i % 2 ? white : black, 0.49), 2);
          }
          circle(c, 180, 203, 12, col(black, 0.57), col(frost, 0.68), 2);
          circle(c, 180, 203, 7, col(accent, 0.68), col(black, 0.77), 2);
          c.restore();
        }
        c.restore();
      }
      circle(c, 0, 0, 226, col(smoke), col(black, 0.68), 4);
      circle(c, 0, 0, 223, null, grad(c, -200, -160, 190, 110, metal), 4);
      circle(c, 0, 0, 217, col(black), col(black), 3);
    },
    hi
  );

  const music = layer(
    442,
    442,
    221,
    221,
    (c) => {
      const radial = [
        [0, black], [0.029, smoke], [0.071, steel], [0.093, white], [0.103, frost], [0.142, smoke], [0.173, black],
        [0.2, accent], [0.215, accent], [0.234, white], [0.239, white], [0.242, ice], [0.246, accent],
        [0.262, accent], [0.281, smoke], [0.297, ash], [0.339, black], [0.371, smoke], [0.382, accent],
        [0.39, steel], [0.434, black], [0.46, ash], [0.5, black]
      ];
      const diffract = stops(c.createConicGradient(0, 0, 0), radial.concat(radial.slice(1).map(([v, k]) => [0.5 + v, k])));
      circle(c, 0, 0, 212, diffract, col(white, 0.82), 1.7);
      const band = stops(c.createRadialGradient(0, 0, 0, 0, 0, 212), [
        [0, black], [0.24, black], [0.33, smoke, 0.66], [0.36, black, 0.4], [0.4, white, 0.01], [0.6, black, 0.3],
        [0.8, accent, 0.06], [0.94, white, 0.04], [0.982, black, 0.6], [1, accent, 0.7]
      ]);
      circle(c, 0, 0, 212, band);
      // Fine groove and lead-in patterns catch the two opposing specular fans.
      for (let r = 56; r < 212; r += 0.86) {
        arc(c, r, 0, TAU, col(rand() < 0.5 ? white : black, 0.018 + rand() * 0.19), 0.39 + rand() * 0.43);
        for (let i = 0; i < 3; i++) {
          const u = rand() * TAU;
          arc(c, r, u, u + 0.07 + rand() * 0.55, col(white, rand() * 0.23), 0.75);
        }
      }
      for (const r of [62, 70, 78, 81, 91, 120, 121.8, 149, 167, 191, 201, 204, 208]) {
        arc(c, r, 0, TAU, col(black, 0.63), 1.2);
        arc(c, r + 0.9, 0, TAU, col(white, 0.49), 0.57);
      }
      for (let i = 0; i < 115; i++) {
        const a = rand() * TAU;
        arc(c, 74, a, a + 0.011 * rand(), col(white, 0.8), 5);
      }
      for (let i = 0; i < 90; i++) {
        c.save();
        c.rotate((i % 2) * Math.PI + 1.53 + (rand() - 0.5) * 0.49);
        c.fillStyle = col(rand() < 0.35 ? accent : white, rand() * 0.32);
        c.fillRect(84 + rand() * 40, 0, 74, 0.26 + rand() * 0.95);
        c.restore();
      }
      c.setLineDash([6, 3, 1, 4, 12, 5]);
      arc(c, 206, 0.53, 1.58, col(white, 0.9), 2.4);
      arc(c, 88, 2.1, 4.2, col(accent, 0.8), 2.1);
      c.setLineDash([]);
      circle(c, 0, 0, 57, col(black, 0.62), col(frost, 0.78), 2);
      circle(c, 0, 0, 52, grad(c, -50, -15, 49, 22, metal), col(black), 3);
      circle(c, 0, 0, 47, col(steel, 0.48), col(white, 0.7));
      for (let i = 0; i < 6; i++) {
        c.rotate(TAU / 6);
        circle(c, 41, 0, 2.6, col(black), col(white, 0.78), 0.8);
      }
      circle(c, 0, 0, 33, col(ash), col(black), 2);
      circle(c, 0, 0, 30, null, grad(c, 0, -34, 0, 34, metal), 5);
      circle(c, 0, 0, 26, col(black), col(white, 0.67), 1);
    },
    hi
  );

  // The two flares fade out at x = +/-246, past the recording itself.
  const streak = layer(
    520,
    440,
    260,
    220,
    (c) => {
      // Highlights disperse across the clear land at the edge of the recording.
      for (let i = 0; i < 2; i++) {
        c.rotate(Math.PI);
        const sector = stops(c.createConicGradient(-0.52, 0, 0), [
          [0, accent, 0], [0.021, accent, 0.24], [0.054, accent, 0.64], [0.062, white, 0.84], [0.065, ice, 0.24],
          [0.07, accent, 0.87], [0.079, accent, 0.58], [0.084, white, 0.93], [0.097, frost, 0.53], [0.129, ice, 0],
          [1, accent, 0]
        ]);
        arc(c, 144, -0.52, 0.38, sector, 127);
        arc(c, 208, -0.21, 0.19, sector, 6);
        c.save();
        c.rotate(0.018);
        halo(c, 161, 0, 85, 11, white, 0.71);
        halo(c, 190, 0, 17, 11, white, 0.87);
        c.restore();
      }
    },
    hi
  );
  const lid = layer(
    536,
    536,
    268,
    268,
    (c) => {
      c.lineJoin = 'round';
      const bevel = grad(c, -236, -104, 213, 147, [
        [0, white], [0.07, accent], [0.13, white], [0.18, deep], [0.41, ice], [0.48, white], [0.69, accent],
        [0.89, smoke], [1, white]
      ]);
      inset(
        c,
        1,
        grad(c, 81, -220, -72, 227, [
          [0, white, 0.05], [0.3, accent, 0.12], [0.48, black, 0.13], [0.76, accent, 0.065], [1, deep, 0.27]
        ]),
        bevel,
        2.4
      );
      inset(c, 0.989, null, col(black, 0.7), 2);
      inset(c, 0.978, null, col(frost, 0.74), 1.2);
      inset(c, 0.958, null, col(white, 0.42), 0.9);
      circle(c, 0, 0, 218, null, col(black, 0.79), 4);
      circle(c, 0, 0, 216, null, bevel, 2.3);
      circle(c, 0, 0, 212, null, col(white, 0.35), 1.3);
      for (let i = 0; i < 4; i++) {
        c.rotate(Math.PI / 2);
        arc(c, 221, 0.15, 1.08, col(frost, 0.37), 1.4);
        arc(c, 226, 0.02, 0.78, col(white, 0.47), 1.1);
        arc(c, 223, 0.36, 0.78, col(black, 0.7), 2.2);
        arc(c, 216, 0.18, 0.39, col(white, 0.92), 1.8);
        for (let j = 0; j < 20; j++) {
          c.rotate(0.013);
          box(c, 220, 4, j % 5 === 0 ? 8 : 4, 1.05, 0, col(white, 0.56));
        }
        c.rotate(-0.26);
      }
      // Mould marks, captive fasteners and the notches of the write protect tab.
      for (const [x, y, a] of [
        [-216, -206, 0.54], [193, -193, 0.26], [-210, 197, 0.8], [210, 197, 0.27]
      ]) {
        screw(c, x, y, 1.06, a);
        circle(c, x, y, 21, col(ice, 0.1), col(black, 0.57), 2);
        circle(c, x, y, 23, null, col(frost, 0.63), 1.2);
      }
      for (const side of [-1, 1]) {
        c.save();
        c.scale(side, 1);
        box(c, 233, -80, 13, 135, 4, col(black, 0.47), col(ice, 0.83), 1.3);
        for (let y = -72; y <= 39; y += 7) box(c, 235, y, 9, 3, 1, col(ice, 0.74), col(black, 0.67), 0.9);
        box(c, 225, 129, 19, 32, 3, col(black), col(frost, 0.74), 1.4);
        box(c, 228, 131, 12, 22, 3, col(accent, 0.52), col(white, 0.37));
        shape(c, 'M228 -157H202L170 -132M168 -226V-210L142 -182', null, col(white, 0.64), 1.5);
        circle(c, 223, -139, 6, col(black, 0.57), col(ice, 0.62), 1.4);
        c.restore();
      }
      box(c, -192, -231, 93, 26, 4, col(black, 0.78), col(white, 0.57), 1.1);
      box(c, -189, -228, 54, 19, 3, bevel, col(black, 0.78));
      for (let i = 0; i < 7; i++) box(c, -184 + i * 7, -226, 3, 14, 1, col(black, 0.76));
      shape(c, 'M-128 -218L-115 -224V-212Z', col(frost));
      // Optical opening recessed into the cover. The slider travels along the rail.
      box(c, -75, -237, 230, 18, 3, col(black, 0.88), col(white, 0.6), 1.2);
      box(c, -70, -230, 219, 4, 1, bevel);
      box(c, -40, -222, 80, 155, 8, col(black, 0.14), col(smoke, 0.79), 6);
      box(c, -39, -222, 78, 155, 8, null, col(white, 0.68), 1.2);
      box(c, -35, -214, 70, 143, 6, null, col(black, 0.77), 2);
      for (let i = 0; i < 2; i++) {
        c.save();
        c.scale(i === 1 ? -1 : 1, 1);
        for (let j = 0; j < 10; j++) box(c, 45, -186 + j * 10, 3, 5, 1, col(white, 0.52));
        c.restore();
      }
      // Break the long straight edges with the gate seam, frosted label well and etch.
      box(c, -150, 179, 300, 51, 5, col(black, 0.36), col(white, 0.53), 1.3);
      box(c, -147, 182, 294, 45, 4, col(ice, 0.18), col(black, 0.7), 2);
      for (let j = 0; j < 43; j++) box(c, -137 + j * 2.7, 190, rand() * 1.7 + 0.2, 28, 0, col(white, 0.63));
      for (let j = 0; j < 14; j++) box(c, 68 + j * 5, 190, 3, 28, 1, col(white, 0.42));
      for (let i = 0; i < 300; i++) {
        const x = rand() * 470 - 235,
          y = rand() * 446 - 223;
        if (hypot(x, y) > 214) circle(c, x, y, rand() * 0.95, col(white, rand() * 0.72));
      }
      c.clip(rim);
      halo(c, -221, -235, 147, 57, accent, 0.31);
      halo(c, 215, -212, 89, 109, accent, 0.28);
      halo(c, -236, 118, 20, 78, frost, 0.41);
      halo(c, 221, -186, 51, 82, white, 0.12);
      const glancing = grad(c, -240, -240, -110, -240, [
        [0, white], [0.23, accent], [0.43, frost], [0.74, accent], [1, white]
      ]);
      shape(c, 'M-244 -164V-222 Q-244 -234 -227 -234H-117', null, glancing, 2.1);
      shape(c, 'M145 -234H193L244 -183V-121', null, glancing, 1.8);
      shape(c, 'M-245 151V198L-211 233H-115', null, glancing, 1.7);
      shape(c, 'M-236 -200 L-236 -118 M-225 -184L-225 -159 M-131 -227 H-94', null, col(white, 0.9), 1.2);
      c.fillStyle = grad(c, -237, -73, 188, 119, [
        [0, white, 0.11], [0.21, white, 0.04], [0.213, white, 0.24], [0.24, white, 0.09], [0.39, white, 0],
        [0.5, black, 0.03], [0.71, white, 0.09], [0.715, white, 0.21], [0.727, white, 0], [0.737, white, 0],
        [0.75, white, 0.36], [0.82, white, 0], [1, black, 0.09]
      ]);
      c.fillRect(-250, -240, 500, 480);
    },
    hi
  );
  const blade = layer(
    196,
    282,
    98,
    266,
    (c) => {
      const door = new Path2D('M-51 -243H51Q55 -243 55 -239V-65Q55 -57 47 -57H-47Q-55 -57 -55 -65V-239Q-55 -243 -51 -243Z');
      c.save();
      c.shadowBlur = 13;
      c.shadowOffsetX = 4;
      c.shadowOffsetY = 9;
      c.shadowColor = col(black, 0.87);
      shape(c, door, col(black));
      c.restore();
      c.save();
      c.translate(0, 4);
      shape(c, door, col(ash), col(black, 0.91), 1.8);
      c.restore();
      shape(
        c,
        door,
        grad(c, -59, -210, 65, -139, [
          [0, ash], [0.1, steel], [0.19, white], [0.37, steel], [0.65, ash], [0.91, steel], [1, white]
        ]),
        col(white, 0.89),
        1.2
      );
      c.clip(door);
      for (let j = 0; j < 990; j++) {
        c.fillStyle = col(rand() < 0.48 ? black : white, rand() * 0.25);
        c.fillRect(-58 + rand() * 105, -244 + rand() * 190, 4 + rand() * 62, 0.64);
      }
      box(
        c,
        -53,
        -244,
        106,
        7,
        0,
        grad(c, 0, -243, 0, -236, [
          [0, white], [0.32, steel], [0.87, ash], [1, white]
        ])
      );
      for (const x of [-52, 51]) box(c, x, -242, 1.5, 178, 0, col(black, 0.55));
      for (let j = 0; j < 6; j++) {
        const x = -38 + 5 * j;
        box(c, x, -226, 2.8, 27, 1.4, col(black, 0.68), col(white, 0.72), 0.86);
      }
      box(c, 20, -225, 19, 8, 2, col(black), col(white, 0.88));
      box(c, 21, -224, 17, 3, 1, col(ash));
      // Die-cut graphic crossed by two elliptical sweeps.
      c.save();
      c.translate(0, -153);
      c.rotate(-0.46);
      c.transform(1, 0, -0.32, 1, 0, 0);
      for (let i = 0; i < 2; i++) {
        c.beginPath();
        c.ellipse(0, 0, 43 - i * 6, 15 - i * 2.4, 0, 0, TAU);
        c.strokeStyle = col(black, 0.74);
        c.lineWidth = i ? 1 : 2.6;
        c.stroke();
      }
      shape(c, 'M-37 0Q-5 -3 0 -33Q4 -4 37 0Q6 1 0 34Q-3 3 -37 0Z', col(black), col(white, 0.57), 0.88);
      circle(c, 0, 0, 6, col(accent), col(white, 0.75));
      circle(c, 35, -11, 5.5, col(black));
      c.restore();
      for (let j = 0; j < 4; j++) box(c, -43, -96 + j * 5, 86, 2, 1, col(black, 0.78), col(white, 0.5), 0.72);
      box(c, -46, -62, 92, 1, 0, col(white, 0.9));
    },
    hi
  );

  const front = phone ? [82, 500, 0.57, 0.72] : [180, 125, 0.53, 1.14];
  const back = phone ? [177, 554, -1.23, 0.69] : [332, 81, -1.24, 1.01];
  function earphone(c, [x, y, angle, size], face) {
    c.save();
    c.translate(x, y);
    c.rotate(angle);
    c.scale(size, size);
    const stem = grad(c, -14, 0, 14, 0, [
      [0, black], [0.09, steel], [0.27, white], [0.39, white], [0.59, steel], [0.81, ash], [0.93, black], [1, ice]
    ]);
    const bulb = (x, y, r, stopsList) => stops(c.createRadialGradient(x, y, 0, 0, 0, r), stopsList);
    const pearl = bulb(-27, -26, 64, [
      [0, white], [0.21, frost], [0.45, steel], [0.67, ash], [0.9, black], [1, steel]
    ]);
    // Cable strain relief, cast stem and the polished throat.
    c.save();
    c.shadowColor = col(black, 0.67);
    c.shadowBlur = 15;
    c.shadowOffsetX = 4;
    c.shadowOffsetY = 12;
    box(c, -10, 5, 20, 147, 8, col(black));
    circle(c, 0, 0, 50, col(black));
    c.restore();
    box(c, -7, 119, 14, 40, 5, stem, col(black), 1);
    for (let i = 0; i < 5; i++) box(c, -7, 133 + i * 4, 14, 2, 1, col(black, 0.8));
    box(c, -12, 60, 24, 71, 5, stem, col(black), 1.2);
    box(c, -12, 116, 24, 11, 2, col(accent, 0.68), col(black, 0.79));
    box(c, -12, 118, 23, 1.2, 0, col(white, 0.88));
    shape(c, 'M-45 0 C-45 41 -14 37 -14 71 V102 Q-14 106 0 106 Q14 106 14 102 V71 C14 37 45 41 45 0Z', stem, col(black), 1.35);
    for (let j = 0; j < 3; j++) box(c, -5, 75 + j * 6, 10, 3, 1.5, col(black), col(white, 0.7), 0.67);
    circle(c, 0, 0, 49, pearl, col(white, 0.65), 1.2);
    c.scale(face ? 0.87 : 0.95, 1);
    c.translate(face ? -12 : 6, -4);
    circle(c, 0, 0, 54, grad(c, -56, -19, 54, 23, metal), col(black), 1.8);
    circle(c, 0, 0, 51, col(black), col(white, 0.65), 0.9);
    circle(c, 0, 0, 49, pearl, col(black), 2.3);
    if (face) {
      circle(c, 0, 0, 45, col(smoke, 0.69), col(black), 2);
      circle(c, 0, 0, 43, col(black), col(white, 0.69), 1.6);
      circle(
        c,
        0,
        0,
        40,
        bulb(-21, -34, 51, [
          [0, white], [0.42, steel], [0.92, ash], [1, steel]
        ]),
        col(steel),
        1.5
      );
      halo(c, -18, -21, 23, 27, white, 0.57);
      c.save();
      c.rotate(0.19);
      for (let j = -10; j <= 10; j++)
        for (let i = -9; i <= 9; i++) {
          const X = i * 4.68 + 2.34 * (j % 2),
            Y = j * 4.04;
          if (hypot(X, Y) < 37.6) {
            circle(c, X, Y + 0.72, 1.65, col(white, 0.43));
            circle(c, X, Y, 1.72, col(black));
          }
        }
      c.restore();
      arc(c, 51, -2.82, -0.79, col(white, 0.83), 1.8);
      halo(c, -36, -33, 22, 18, frost, 0.49);
    } else {
      circle(
        c,
        0,
        0,
        47,
        bulb(-24, -31, 51, [
          [0, white], [0.27, ice], [0.48, accent], [0.72, deep], [0.93, smoke], [1, frost]
        ]),
        col(black),
        1.2
      );
      circle(c, 0, 0, 44, null, col(white, 0.61), 0.81);
      for (let i = 0; i < 14; i++) {
        arc(c, 34, 2.52 + i * 0.22, 2.64 + i * 0.22, col(white, 0.36), 7);
        arc(c, 34, 2.51 + i * 0.22, 2.625 + i * 0.22, col(black), 6);
      }
      circle(c, 0, 0, 25, pearl, col(black), 2);
      circle(c, 0, 0, 22, null, col(white, 0.55), 1.2);
      for (let i = -2; i < 3; i++) {
        const span = 13 - Math.abs(i) * 2;
        box(c, -span, i * 5 - 2, span * 2, 3.55, 1.77, col(black), col(white, 0.64), 0.8);
      }
      shape(
        c,
        'M-18 46 Q-21 22 -6 22 Q9 22 6 46 L7 73 Q-6 77 -19 73 Z',
        grad(c, -19, 0, 8, 0, [
          [0, black], [0.13, steel], [0.32, white], [0.52, frost], [0.82, ash], [1, black]
        ]),
        col(white, 0.39),
        0.85
      );
      arc(c, 42, -2.8, -1.47, col(white, 0.66), 2.3);
    }
    c.restore();
  }
  function lead(c, bud, curve) {
    const [x, y, a, s] = bud;
    const cable = `M${x - sin(a) * 152 * s} ${y + cos(a) * 152 * s} ${curve}`;
    c.save();
    c.lineCap = 'round';
    c.save();
    c.shadowBlur = phone ? 5 : 9;
    c.shadowOffsetY = phone ? 4 : 8;
    c.shadowColor = col(black, 0.59);
    shape(c, cable, null, col(black, 0.95), 9 * s);
    c.restore();
    const length = phone ? 390 : 794;
    shape(
      c,
      cable,
      null,
      grad(c, 0, 0, phone ? length : 0, phone ? 0 : length, [
        [0, steel], [0.09, ash], [0.18, black], [0.37, steel], [0.51, black], [0.72, ash], [0.92, steel], [1, black]
      ]),
      6.8 * s
    );
    c.translate(-s, -s * 1.6);
    shape(c, cable, null, col(ice, 0.35), 2.5 * s);
    c.translate(-s * 0.2, -s * 0.44);
    shape(c, cable, null, col(white, 0.43), 1 * s);
    c.restore();
  }
  const buds = layer(
    w,
    h,
    0,
    0,
    (c) => {
      if (phone) {
        lead(c, back, 'C334 616 389 563 334 519 C285 480 262 538 346 533 Q380 532 418 491');
        lead(c, front, 'C-21 646 118 610 187 603 C291 594 303 640 419 586');
      } else {
        lead(c, back, 'C611 177 767 43 640 35 C548 29 591 142 827 83 Q962 50 1020 -48');
        lead(c, front, 'C-38 497 72 752 348 712 C501 689 526 585 422 583 C292 579 277 804 590 768 Q704 754 856 645');
      }
      earphone(c, front, true);
      earphone(c, back, false);
    },
    1
  );

  const barsX = phone ? -45 : -54, barsY = phone ? 510 : 145;
  const barsScale = phone ? 0.65 : 1, barsAngle = phone ? 0 : -0.07;
  function placeBars(c) {
    c.translate(barsX, barsY);
    c.rotate(barsAngle);
    c.scale(barsScale, barsScale);
  }
  const bed = layer(w, h, 0, 0, (c) => {
    halo(c, phone ? 213 : w - 140, phone ? 56 : h - 90, phone ? 270 : 663, phone ? 207 : 406, accent, dark ? 0.25 : 0.17);
    // The print runs underneath both the cable and the clear cartridge.
    c.save();
    if (phone) {
      c.translate(202, 51);
      c.rotate(Math.PI - 0.229);
      c.scale(0.66, 0.62);
    } else {
      c.translate(w - 225, h - 61);
      c.rotate(-0.246);
    }
    const race = grad(c, -730, 0, 340, 0, [
      [0, accent, 0], [0.28, accent, 0.28], [0.61, accent, 0.76], [0.81, accent, 0.47], [1, accent, 0.12]
    ]);
    for (let j = 0; j < 6; j++) {
      const d = -91 + j * 7.5;
      const weight = [1.6, 0.68, 3, 0.7, 1.3, 1][j];
      shape(c, `M-830 ${d} H-362 Q-345 ${d} -335 ${d - 9} L-265 ${d - 65} Q-253 ${d - 75} -232 ${d - 75} H630`, null, race, weight);
    }
    for (let i = 0; i < 82; i++) {
      const x = -643 + i * 8.6;
      for (let j = 0; j < 18; j++) {
        const d = (0.5 + 0.5 * cos(i * 0.145 - j * 0.18)) * (0.5 + 0.5 * sin(j * 0.23 + i * 0.082));
        const l = Math.max(0, 1 - Math.abs(j - 7) / 11);
        circle(c, x - 4 * j, -32 + j * 8, 2.4 * d * l + 0.2, col(accent, 0.24 * l));
      }
    }
    c.restore();
    halo(c, front[0], front[1], phone ? 257 : 524, phone ? 122 : 273, accent, dark ? 0.14 : 0.115);
    c.save();
    placeBars(c);
    // Long exposure streaks with a dot screen along the envelope.
    for (let i = 0; i < 23; i++) {
      const n = i / 22;
      const path = `M-12 ${-72 + 166 * n} C190 ${-220 + 441 * n} 344 ${180 - 245 * n} 615 ${-74 + 118 * n} S1069 ${-150 + 145 * n} 1334 -80`;
      const alpha = i % 6 === 0 ? 0.34 : 0.105;
      shape(c, path, null, col(i % 6 ? accent : ink, alpha), i % 6 ? 0.83 : 1);
    }
    for (let i = 0; i < 117; i++) {
      for (let j = -25; j < 22; j++) {
        const X = i * 8,
          Y = j * 8;
        const r =
          (0.48 + 0.85 * (0.5 + 0.5 * cos(X * 0.02 + Y * 0.018))) * Math.max(0, 1 - Math.abs(Y + 20 + sin(X * 0.02) * 21) / 163) * (1 - X / 945);
        if (r > 0.1) circle(c, X, Y, r * 2, col(accent, 0.42));
      }
    }
    c.restore();
    if (phone) {
      c.fillStyle = grad(c, 0, 370, 0, 472, [
        [0, paper, 0], [0.27, paper, 1], [0.56, paper, 0.99], [0.72, paper, 0.75], [1, paper, 0]
      ]);
      c.fillRect(0, 370, w, 102);
    }
  });
  const stack = document.createElement('canvas');
  stack.width = 5;
  stack.height = 261;
  const cells = stack.getContext('2d');
  cells.fillStyle = col(accent);
  for (let i = 0; i < 58; i++) cells.fillRect(0, i * 4.5, 5, 2.8);
  function equalizer(c, t, p, kick) {
    c.save();
    placeBars(c);
    const x0 = (cos(barsAngle) * (p.x - barsX) + sin(barsAngle) * (p.y - barsY)) / barsScale;
    const speed = t * 3.1;
    c.fillStyle = col(ink, 0.55);
    for (let i = 0; i < 117; i++) {
      const x = i * 8.15,
        y = sin(x * 0.012) * 25 - 12;
      const fall = Math.exp(-((x - x0) ** 2) / 8500) * p.power;
      const envelope = (0.8 + 0.28 * sin(x * 0.034)) * (1 - i / 117) ** 0.68;
      const baseHeight = 40 + 26 * sin(speed + i * 0.21) + 19 * cos(speed * 0.66 - i * 0.53) + 14 * cos(4 * speed + i * 1.94);
      const limit = phone ? (y + 99) / 4.5 : Math.min(27, (86 - y + 0.07 * x) / 4.5);
      const v = Math.floor(Math.min(limit, 1 + ((Math.abs(baseHeight) + kick * 34 + fall * 52) * envelope) / 5));
      const height = v * 9 + 3;
      c.globalAlpha = ease((117 - i) / 28) * (0.47 + fall * 0.47);
      c.drawImage(stack, 0, 0, 5, height, x, y - v * 4.5, 5, height);
      c.globalAlpha *= envelope;
      c.fillRect(x, y - (v + 1.6) * 4.5, 5, 2);
    }
    c.restore();
  }

  const glint = layer(144, 144, 72, 72, (c) => {
    halo(c, 0, 0, 55, 50, accent, 0.35);
    halo(c, 0, 0, 23, 19, frost, 0.56);
    halo(c, 0, 0, 67, 2.7, white, 0.83);
    halo(c, 0, 0, 2.2, 32, white, 0.74);
    halo(c, 0, 0, 9, 7, white, 0.91);
    shape(c, 'M-24 0Q-1.6 -1 0 -19 Q1 -1 24 0 Q1 1 0 19 Q-1 1 -24 0', col(white));
  });
  const clamp = (x) => Math.max(0, Math.min(1, x));
  const ease = (x) => {
    x = clamp(x);
    return x * x * (3 - 2 * x);
  };
  const scale = phone ? 0.629 : 1.119,
    cx = phone ? 224 : w - 200,
    cy = phone ? 58 : h - 95;
  const tilt = phone ? 0.663 : 0.644,
    baseAngle = (phone ? Math.PI : 0) - 0.367;
  let previous = null,
    offset = 0;
  return function draw(ctx, t, p) {
    const dx = p.dx * p.power,
      dy = p.dy * p.power;
    const angle = baseAngle + 0.021 * dx + 0.009 * sin(t * 0.73);
    const depth = tilt + 0.014 * dy + 0.008 * cos(t * 0.91);
    const x = cx + dx * scale * 6,
      y = cy + dy * scale * 5;
    function project(point) {
      const U = (point.x - x) / scale,
        V = (point.y - y) / (depth * scale);
      return [cos(angle) * U + sin(angle) * V, -sin(angle) * U + cos(angle) * V];
    }
    const [u, v] = project(p);
    const near = p.power * ease((251 - hypot(u, v)) / 55);
    let kick = 0,
      open = 0,
      spin = 0;
    for (const tap of p.taps) {
      const U = (tap.x - cx) / scale,
        V = (tap.y - cy) / (scale * tilt);
      const a = cos(baseAngle) * U + sin(baseAngle) * V,
        b = -sin(baseAngle) * U + cos(baseAngle) * V;
      if (Math.abs(a) > 256 || Math.abs(b) > 249) continue;
      const dt = tap.age;
      kick = Math.max(kick, Math.exp(-2.9 * dt) * ease((4 - dt) * 2));
      open = Math.max(open, ease(dt / 0.29) * ease((2.64 - dt) / 0.48));
      spin -= TAU * Math.exp(-dt * 2.7) * ease((4 - dt) * 2);
    }
    const slide = 99 * open;
    const dt = previous ? t - previous.t : 0;
    if (dt > 0 && dt < 0.25) {
      // Angular motion on the annulus drives the record in either direction.
      const last = previous;
      const drag = Math.min(near, last.near) * ease((hypot(u, v) - 24) / 39);
      const delta = Math.atan2(last.u * v - last.v * u, last.u * u + last.v * v);
      offset += drag * (delta - 0.25 * dt);
    } else if (t === 0 || dt < 0) offset = 0;
    previous = { t, u, v, near };
    const phi = -0.78 + t * 0.25 + offset + 0.22 * dx - 0.2 * dy + spin;
    ctx.save();
    bed(ctx);
    equalizer(ctx, t, p, kick);
    buds(ctx);
    ctx.translate(x, y);
    ctx.scale(scale, scale * depth);
    ctx.rotate(angle);
    base(ctx);
    ctx.save();
    ctx.rotate(phi);
    music(ctx);
    ctx.restore();
    // Specular reflection from the spindle recess stays fixed while the disc moves.
    arc(ctx, 24, phone ? 0.2 : 3.34, phone ? 2.45 : 5.59, col(steel, 0.71), 3.7);
    arc(ctx, 28, phone ? 0.58 : 3.72, phone ? 2 : 5.14, col(white, 0.88), 1.6);
    ctx.save();
    ctx.rotate(phi + 1.47);
    streak(ctx);
    ctx.restore();
    lid(ctx);
    ctx.save();
    ctx.clip(rim);
    const sheen = 69 * sin(t * 0.54) + 125 * dx + 76 * dy;
    ctx.fillStyle = grad(ctx, sheen - 128, -155, sheen + 121, -47, [
      [0, white, 0], [0.31, frost, 0.01], [0.45, white, 0.16], [0.456, white, 0.02], [0.49, white, 0.12],
      [0.67, frost, 0], [1, white, 0]
    ]);
    ctx.fillRect(-250, -240, 500, 480);
    if (near) halo(ctx, u, v, 87, 102, white, 0.28 * near);
    ctx.restore();
    function flash(a, b, size, power) {
      ctx.save();
      ctx.translate(a, b);
      ctx.scale(size, size);
      ctx.globalAlpha *= power;
      glint(ctx);
      ctx.restore();
    }
    flash(-217, -239, 0.86, 0.46 + 0.35 * cos(t * 1.35 + dx));
    flash(188, -239, 0.68, 0.38 + 0.32 * sin(t * 0.89));
    flash(211 * cos(phi + 1.48), 211 * sin(phi + 1.48), 0.82, 0.46 + near * 0.46);
    flash(-211 * cos(phi + 1.48), -211 * sin(phi + 1.48), 0.91, 0.56 + near * 0.38);
    ctx.save();
    ctx.translate(slide, 0);
    blade(ctx);
    ctx.restore();
    flash(53 + slide, -77, 0.7, 0.21 + 0.18 * sin(t * 1.23) + kick * 0.58);
    ctx.restore();
  };
};

export default minidisc;
