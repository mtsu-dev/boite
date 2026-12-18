import { markFeature } from '@boite/contracts';

markFeature('boite-feature:draft-backdrop');

export type Rgb = [number, number, number];
export interface Palette {
  dark: boolean;
  paper: Rgb;
  ink: Rgb;
  accent: Rgb;
}
export interface SceneOptions extends Palette {
  w: number;
  h: number;
  phone: boolean;
}
export interface Input {
  x: number;
  y: number;
  dx: number;
  dy: number;
  power: number;
  gesture: number;
  taps: { x: number; y: number; age: number }[];
}
type Context = CanvasRenderingContext2D;
export type Draw = (ctx: Context, seconds: number, input: Input) => void;
/** A scene prepares its stationary layers once per palette and layout. */
export type SceneFactory = (options: SceneOptions) => Draw;

export function layout(phone: boolean) {
  return phone ? { w: 390, h: 784, phone } : { w: 1170, h: 794, phone };
}

export function neutral({ w, h }: Pick<SceneOptions, 'w' | 'h'>): Input {
  return { x: w / 2, y: h / 2, dx: 0, dy: 0, power: 0, gesture: 0, taps: [] };
}

export const tau = Math.PI * 2;
export const saturate = (x: number) => Math.max(0, Math.min(1, x));
export function smoothStep(x: number): number {
  const t = saturate(x);
  return t * t * (3 - 2 * t);
}
export const wrap = (x: number, length: number) => ((x % length) + length) % length;

/** Keep the same skyline, rocks and leaves across resizes and colour changes. */
export function rng(seed: number) {
  return () => ((seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296);
}

export function paint(v: Rgb, alpha = 1): string {
  return `rgba(${v.join(',')},${saturate(alpha)})`;
}

export function mix(a: Rgb, b: Rgb, amount: number): Rgb {
  const t = saturate(amount);
  const channel = (i: number) => Math.round(a[i]! + (b[i]! - a[i]!) * t);
  return [channel(0), channel(1), channel(2)];
}

type Stops = [number, Rgb, number?][];
type Brush = string | CanvasGradient | CanvasPattern;

export function gradient(g: CanvasGradient, stops: Stops): CanvasGradient {
  for (const [stop, rgb, alpha] of stops) g.addColorStop(stop, paint(rgb, alpha));
  return g;
}

export function linear(c: Context, x: number, y: number, x2: number, y2: number, stops: Stops) {
  return gradient(c.createLinearGradient(x, y, x2, y2), stops);
}

export function radial(c: Context, x: number, y: number, r: number, x2: number, y2: number, r2: number, stops: Stops) {
  return gradient(c.createRadialGradient(x, y, r, x2, y2, r2), stops);
}

/** Draw in local coordinates until the matching restore(). */
export function saveAt(c: Context, x: number, y: number, angle = 0, sx = 1, sy = sx): void {
  c.save();
  c.translate(x, y);
  if (angle) c.rotate(angle);
  if (sx !== 1 || sy !== 1) c.scale(sx, sy);
}

export function startPath(c: Context, x: number, y: number): void {
  c.beginPath();
  c.moveTo(x, y);
}

export function arcPath(c: Context, x: number, y: number, r: number, from = 0, to = tau): void {
  c.beginPath();
  c.arc(x, y, r, from, to);
}

export function ellipsePath(c: Context, x: number, y: number, rx: number, ry: number, angle = 0, from = 0, to = tau, reverse = false): void {
  c.beginPath();
  c.ellipse(x, y, rx, ry, angle, from, to, reverse);
}

export function outline(c: Context, color: Brush, width = 1): void {
  c.strokeStyle = color;
  c.lineWidth = width;
  c.stroke();
}

/** Outline or fill a prepared path or an SVG contour. */
export function shapePainter(rule: CanvasFillRule) {
  return (c: Context, path: string | Path2D, fill?: Brush | null, stroke?: Brush, width = 1): Path2D => {
    const p = typeof path === 'string' ? new Path2D(path) : path;
    if (fill) {
      c.fillStyle = fill;
      c.fill(p, rule);
    }
    if (stroke) {
      c.strokeStyle = stroke;
      c.lineWidth = width;
      c.stroke(p);
    }
    return p;
  };
}

export function fillPath(c: Context, color: Brush): void {
  c.fillStyle = color;
  c.fill();
}

export function rectangle(c: Context, color: Brush, x: number, y: number, w: number, h: number): void {
  c.fillStyle = color;
  c.fillRect(x, y, w, h);
}

/** Draw a translucent layer. Its opacity also applies to the following strokes. */
export function layerAt(c: Context, image: HTMLCanvasElement, opacity: number, x: number, y: number, w = image.width, h = image.height): void {
  c.globalAlpha = opacity;
  c.drawImage(image, x, y, w, h);
}

export function disk(c: Context, x: number, y: number, r: number, v: Rgb, a = 1): void {
  arcPath(c, x, y, r);
  fillPath(c, paint(v, a));
}

/** A soft elliptical wash, from the inner circle to the edge of the ellipse. */
export function wash(c: Context, x: number, y: number, rx: number, ry: number, stops: Stops, angle = 0, inner = 0, outer = 1): void {
  saveAt(c, x, y, angle, rx, ry);
  rectangle(c, radial(c, 0, 0, inner, 0, 0, outer, stops), -outer, -outer, outer * 2, outer * 2);
  c.restore();
}

export function cloud(c: Context, x: number, y: number, rx: number, ry: number, v: Rgb, a: number): void {
  wash(c, x, y, rx, ry, [[0, v, a], [0.45, v, a * 0.47], [1, v, 0]]);
}

export function sheet(w: number, h: number, draw?: (ctx: Context) => void): HTMLCanvasElement {
  const canvas = document.createElement('canvas');
  canvas.width = Math.ceil(w);
  canvas.height = Math.ceil(h);
  if (draw) {
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error('Canvas 2D unavailable for background layer');
    draw(ctx);
  }
  return canvas;
}

export function paperGrain(c: Context, w: number, h: number, ink: Rgb, paper: Rgb, seed = 985, strength = 0.018): void {
  const random = rng(seed);
  const dots = sheet(163, 173, (k) => {
    const image = k.createImageData(163, 173);
    for (let i = 0; i < image.data.length; i += 4) {
      const n = random() - 0.5;
      image.data.set(n > 0 ? ink : paper, i);
      image.data[i + 3] = Math.abs(n) * 510 * strength;
    }
    k.putImageData(image, 0, 0);
  });
  const pattern = c.createPattern(dots, 'repeat');
  if (pattern) rectangle(c, pattern, 0, 0, w, h);
}

export function softCentre(c: Context, w: number, paper: Rgb, phone: boolean): void {
  wash(c, w * 0.5, phone ? 328 : 309, phone ? 294 : 520, phone ? 212 : 172, [
    [0, paper, 0.94], [0.48, paper, 0.82], [1, paper, 0]
  ], 0, 0.18);
}
