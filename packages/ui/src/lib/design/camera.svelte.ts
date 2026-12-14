/**
 * Svelte 5 infinite-canvas Camera with inertial pan, smooth cursor-anchored
 * zoom, mouse-wheel vs trackpad burst detection, and flight animations.
 */
import { markFeature } from '@boite/contracts';
import { clampK, flight, frameBox, type Box, type Insets, type View } from './view';

markFeature('boite-feature:design');

const reduced = (): boolean =>
  typeof matchMedia !== 'undefined' && matchMedia('(prefers-reduced-motion: reduce)').matches;

export class Camera {
  view = $state.raw<View>({ x: 40, y: 40, k: 0.75 });
  w = $state(0);
  h = $state(0);
  /** True during pan/zoom/flight: activates pointer shield over iframes. */
  busy = $state(false);
  restK = $state(0.75);
  speed = $state(1);
  inset = $state<Insets>({ top: 56, right: 24, bottom: 68, left: 24 });
  userMoved = false;
  left = 0;
  top = 0;

  #raf = 0;
  #idle: ReturnType<typeof setTimeout> | undefined;
  #zoomTo: View | null = null;
  #panTo: View | null = null;
  #flyTo: View | null = null;
  #burst = { t: 0, wheel: false };
  #trail: { t: number; x: number; y: number }[] = [];
  #held = false;

  #wake(): void {
    this.busy = true;
    clearTimeout(this.#idle);
    this.#idle = setTimeout(() => {
      if (this.#held || this.#raf) return;
      this.busy = false;
      this.restK = this.view.k;
    }, 180);
  }

  hold(on: boolean): void {
    this.#held = on;
    this.#wake();
  }

  stop(): void {
    cancelAnimationFrame(this.#raf);
    this.#raf = 0;
    this.#zoomTo = this.#panTo = this.#flyTo = null;
  }

  destroy(): void {
    this.stop();
    clearTimeout(this.#idle);
  }

  set(v: View): void {
    const idle = !this.busy && !this.#held;
    this.stop();
    this.#wake();
    this.view = v;
    if (idle) this.restK = v.k;
  }

  get goal(): View {
    return this.#zoomTo ?? this.#panTo ?? this.view;
  }

  get end(): View {
    return this.#flyTo ?? this.goal;
  }

  world(clientX: number, clientY: number): { x: number; y: number } {
    const v = this.view;
    return { x: (clientX - this.left - v.x) / v.k, y: (clientY - this.top - v.y) / v.k };
  }

  get box(): Box {
    const v = this.view;
    return { x: -v.x / v.k, y: -v.y / v.k, width: this.w / v.k, height: this.h / v.k };
  }

  frame(box: Box, maxK = 1.0, minK = 0): View {
    return frameBox(box, this.w, this.h, maxK, this.inset, minK);
  }

  flyTo(to: View, instant = false): void {
    this.stop();
    this.#wake();
    if (instant || reduced() || typeof requestAnimationFrame === 'undefined') {
      this.view = to;
      this.restK = to.k;
      return;
    }
    const f = flight(this.view, to, Math.max(1, this.w), Math.max(1, this.h));
    this.#flyTo = to;
    const t0 = performance.now();
    this.view = f.at(Math.min(1, 16 / f.duration));
    const step = (now: number) => {
      const p = Math.min(1, (now - t0 + 16) / f.duration);
      this.view = f.at(p);
      this.#wake();
      this.#raf = p < 1 ? requestAnimationFrame(step) : 0;
      if (p >= 1) this.#flyTo = null;
    };
    this.#raf = requestAnimationFrame(step);
  }

  zoomAt(px: number, py: number, factor: number, smooth = true): void {
    this.userMoved = true;
    const base = this.#zoomTo ?? this.view;
    const k = clampK(base.k * factor);
    const to = { k, x: px - ((px - base.x) / base.k) * k, y: py - ((py - base.y) / base.k) * k };
    if (!smooth || reduced() || typeof requestAnimationFrame === 'undefined') {
      this.set(to);
      return;
    }
    const running = !!this.#zoomTo;
    this.#zoomTo = to;
    this.#wake();
    if (running) return;
    cancelAnimationFrame(this.#raf);
    this.#panTo = this.#flyTo = null;
    let last = performance.now();
    const step = (now: number) => {
      const g = this.#zoomTo;
      if (!g) return;
      const a = 1 - Math.exp(-Math.min(64, now - last) / 55);
      last = now;
      const v = this.view;
      const kNext = Math.exp(Math.log(v.k) + (Math.log(g.k) - Math.log(v.k)) * a);
      const dk = g.k - v.k;
      const next = Math.abs(dk) / v.k < 1e-6
        ? { k: kNext, x: v.x + (g.x - v.x) * a, y: v.y + (g.y - v.y) * a }
        : (() => {
            const fx = (v.x * g.k - g.x * v.k) / dk;
            const fy = (v.y * g.k - g.y * v.k) / dk;
            return { k: kNext, x: fx - ((fx - v.x) / v.k) * kNext, y: fy - ((fy - v.y) / v.k) * kNext };
          })();
      this.#wake();
      if (Math.abs(g.k - next.k) / g.k < 0.002 && Math.abs(g.x - next.x) < 0.5 && Math.abs(g.y - next.y) < 0.5) {
        this.view = g;
        this.#zoomTo = null;
        this.#raf = 0;
      } else {
        this.view = next;
        this.#raf = requestAnimationFrame(step);
      }
    };
    this.#raf = requestAnimationFrame(step);
  }

  wheel(e: WheelEvent): void {
    e.preventDefault();
    const px = e.clientX - this.left;
    const py = e.clientY - this.top;
    const dy = e.deltaMode === 1 ? e.deltaY * 33 : e.deltaY;
    const dx = e.deltaMode === 1 ? e.deltaX * 33 : e.deltaX;
    const now = performance.now();
    if (now - this.#burst.t > 160) this.#burst.wheel = dx === 0 && Math.abs(dy) >= 30;
    this.#burst.t = now;
    if (e.ctrlKey || e.metaKey) this.zoomAt(px, py, Math.exp(-dy * 0.01 * this.speed), false);
    else if (this.#burst.wheel && !e.shiftKey) this.zoomAt(px, py, Math.exp(-dy * 0.0018 * this.speed));
    else {
      const v = this.#panTo ?? this.view;
      const side = e.shiftKey && !dx;
      this.panTo({ ...v, x: v.x - (side ? dy : dx), y: v.y - (side ? 0 : dy) });
    }
  }

  panTo(v: View): void {
    this.userMoved = true;
    const waiting = !!this.#panTo;
    this.#panTo = v;
    this.#wake();
    if (waiting) return;
    cancelAnimationFrame(this.#raf);
    this.#zoomTo = this.#flyTo = null;
    if (typeof requestAnimationFrame === 'undefined') {
      this.view = v;
      this.#panTo = null;
      return;
    }
    this.#raf = requestAnimationFrame(() => {
      const to = this.#panTo;
      this.#panTo = null;
      this.#raf = 0;
      if (to) this.view = to;
    });
  }

  track(x: number, y: number, reset = false): void {
    if (reset) this.#trail = [];
    const t = performance.now();
    this.#trail.push({ t, x, y });
    while (this.#trail.length > 2 && t - this.#trail[0]!.t > 90) this.#trail.shift();
  }

  fling(): void {
    const tr = this.#trail;
    this.#trail = [];
    const a = tr[0];
    const b = tr.at(-1);
    if (!a || !b || b.t - a.t < 8 || performance.now() - b.t > 40 || reduced() || typeof requestAnimationFrame === 'undefined') return;
    let vx = ((b.x - a.x) / (b.t - a.t)) * 16.67;
    let vy = ((b.y - a.y) / (b.t - a.t)) * 16.67;
    if (Math.hypot(vx, vy) < 2) return;
    if (this.#panTo) this.view = this.#panTo;
    this.stop();
    let last = performance.now();
    const step = (now: number) => {
      const f = Math.min(4, (now - last) / 16.67);
      last = now;
      const v = this.view;
      this.view = { ...v, x: v.x + vx * f, y: v.y + vy * f };
      vx *= Math.pow(0.92, f);
      vy *= Math.pow(0.92, f);
      this.#wake();
      this.#raf = Math.hypot(vx, vy) > 0.1 ? requestAnimationFrame(step) : 0;
    };
    this.#raf = requestAnimationFrame(step);
  }
}
