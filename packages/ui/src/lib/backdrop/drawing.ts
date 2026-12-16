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

export function gradient(g: CanvasGradient, stops: [number, Rgb, number?][]): CanvasGradient {
  for (const [stop, rgb, alpha] of stops) g.addColorStop(stop, paint(rgb, alpha));
  return g;
}

export function disk(c: Context, x: number, y: number, r: number, v: Rgb, a = 1): void {
  c.beginPath();
  c.arc(x, y, r, 0, tau);
  c.fillStyle = paint(v, a);
  c.fill();
}

export function cloud(c: Context, x: number, y: number, rx: number, ry: number, v: Rgb, a: number): void {
  c.save();
  c.translate(x, y);
  c.scale(rx, ry);
  c.fillStyle = gradient(c.createRadialGradient(0, 0, 0, 0, 0, 1), [[0, v, a], [0.45, v, a * 0.47], [1, v, 0]]);
  c.fillRect(-1, -1, 2, 2);
  c.restore();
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
  if (pattern) {
    c.fillStyle = pattern;
    c.fillRect(0, 0, w, h);
  }
}

export function softCentre(c: Context, w: number, paper: Rgb, phone: boolean): void {
  c.save();
  c.translate(w * 0.5, phone ? 328 : 309);
  c.scale(phone ? 294 : 520, phone ? 212 : 172);
  c.fillStyle = gradient(c.createRadialGradient(0, 0, 0.18, 0, 0, 1), [[0, paper, 0.94], [0.48, paper, 0.82], [1, paper, 0]]);
  c.fillRect(-1, -1, 2, 2);
  c.restore();
}
