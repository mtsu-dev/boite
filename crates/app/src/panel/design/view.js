// Where the canvas is looked at from: what is far, what is near, and how one goes from a place to another.
const MIN_K = 0.08, MAX_K = 3;
const still = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
const between = (least, one, most) => Math.min(most, Math.max(least, one));
const clampK = (k) => (Number.isFinite(k) && k > 0 ? between(MIN_K, k, MAX_K) : MIN_K);

// Goes by the middle of what is in view, and steps back a little when it is far.
const flight = (from, to, w, height) => {
  const fk = clampK(from.k), tk = clampK(to.k);
  const c0 = { x: (w / 2 - from.x) / fk, y: (height / 2 - from.y) / fk };
  const c1 = { x: (w / 2 - to.x) / tk, y: (height / 2 - to.y) / tk };
  const dist = Math.hypot(c1.x - c0.x, c1.y - c0.y) * Math.min(fk, tk);
  const far = between(0, dist / Math.max(1, Math.hypot(w, height)) - 0.4, 1);
  const l0 = Math.log(fk), l1 = Math.log(tk);
  return {
    duration: 260 + 40 * far,
    at(t) {
      if (t >= 1) return { ...to, k: tk };
      const e = 1 - (1 - t) ** 4;
      const k = Math.exp(l0 + (l1 - l0) * e) * (1 - 0.22 * far * Math.sin(Math.PI * e));
      return { k, x: w / 2 - (c0.x + (c1.x - c0.x) * e) * k, y: height / 2 - (c0.y + (c1.y - c0.y) * e) * k };
    },
  };
};

const boundsOf = (frames) => {
  if (!frames.length) return null;
  const x = Math.min(...frames.map((one) => one.x)), y = Math.min(...frames.map((one) => one.y));
  const right = Math.max(...frames.map((one) => one.x + one.width));
  const bottom = Math.max(...frames.map((one) => one.y + one.height));
  return { x, y, width: Math.max(1, right - x), height: Math.max(1, bottom - y) };
};

const cam = {
  view: { x: 40, y: 40, k: 0.75 },
  w: 0,
  h: 0,
  left: 0,
  top: 0,
  busy: false,
  moved: false,
  raf: 0,
  rest: 0,
  zoomTo: null,
  toPan: null,
  held: false,
  burst: { t: 0, wheel: false },
  trail: [],

  // While it moves, the pages are behind glass.
  wake() {
    this.busy = true;
    clearTimeout(this.rest);
    this.rest = setTimeout(() => {
      if (this.held || this.raf) return;
      this.busy = false;
      draw();
    }, 180);
    draw();
  },
  hold(on) {
    this.held = on;
    this.wake();
  },
  stop() {
    cancelAnimationFrame(this.raf);
    this.raf = 0;
    this.zoomTo = this.toPan = null;
  },
  set(view) {
    this.stop();
    this.view = view;
    this.wake();
  },
  // The view that has all of this box, with room for what is over the canvas.
  frame(box) {
    const { w, h: tall } = this;
    if (w <= 0 || tall <= 0) return { x: 0, y: 0, k: 1 };
    const side = Math.min(40, w * 0.05);
    const fw = Math.max(64, w - 48 - side * 2), fh = Math.max(64, tall - 124);
    const k = clampK(Math.min(fw / Math.max(1, box.width), fh / Math.max(1, box.height), 1));
    const y = box.height * k > fh ? 56 - box.y * k : 56 + fh / 2 - (box.y + box.height / 2) * k;
    return { k, x: 24 + side + fw / 2 - (box.x + box.width / 2) * k, y };
  },
  flyTo(to, instant) {
    this.stop();
    if (instant || still()) return this.set(to);
    const way = flight(this.view, to, Math.max(1, this.w), Math.max(1, this.h));
    const from = performance.now();
    const step = (now) => {
      const part = Math.min(1, (now - from + 16) / way.duration);
      this.view = way.at(part);
      this.raf = part < 1 ? requestAnimationFrame(step) : 0;
      this.wake();
    };
    this.raf = requestAnimationFrame(step);
    this.wake();
  },
  zoomAt(px, py, factor, smooth = true) {
    this.moved = true;
    const base = this.zoomTo ?? this.view;
    const k = clampK(base.k * factor);
    const to = { k, x: px - ((px - base.x) / base.k) * k, y: py - ((py - base.y) / base.k) * k };
    if (!smooth || still()) return this.set(to);
    const runs = !!this.zoomTo;
    if (!runs) this.stop();
    this.zoomTo = to;
    if (runs) return;
    let last = performance.now();
    const step = (now) => {
      const goal = this.zoomTo;
      if (!goal) return;
      const a = 1 - Math.exp(-Math.min(64, now - last) / 55), v = this.view;
      last = now;
      const next = Math.exp(Math.log(v.k) + (Math.log(goal.k) - Math.log(v.k)) * a), dk = goal.k - v.k;
      const along = (from, end) => {
        if (Math.abs(dk) / v.k < 1e-6) return from + (end - from) * a;
        const fixed = (from * goal.k - end * v.k) / dk;
        return fixed - ((fixed - from) / v.k) * next;
      };
      const seen = { k: next, x: along(v.x, goal.x), y: along(v.y, goal.y) };
      const there = Math.abs(goal.k - next) / goal.k < 0.002 && Math.abs(goal.x - seen.x) < 0.5 && Math.abs(goal.y - seen.y) < 0.5;
      this.view = there ? goal : seen;
      if (there) this.zoomTo = null;
      this.raf = there ? 0 : requestAnimationFrame(step);
      this.wake();
    };
    this.raf = requestAnimationFrame(step);
    this.wake();
  },
  // A wheel makes it larger, two fingers move it.
  wheel(event) {
    event.preventDefault();
    const px = event.clientX - this.left, py = event.clientY - this.top, lines = event.deltaMode === 1 ? 33 : 1;
    const dy = event.deltaY * lines, dx = event.deltaX * lines, now = performance.now();
    if (now - this.burst.t > 160) this.burst.wheel = dx === 0 && Math.abs(dy) >= 30;
    this.burst.t = now;
    if (event.ctrlKey || event.metaKey) return this.zoomAt(px, py, Math.exp(-dy * 0.01), false);
    if (this.burst.wheel && !event.shiftKey) return this.zoomAt(px, py, Math.exp(-dy * 0.0018));
    const v = this.toPan ?? this.view, side = event.shiftKey && !dx;
    this.panTo({ ...v, x: v.x - (side ? dy : dx), y: v.y - (side ? 0 : dy) });
  },
  panTo(view) {
    this.moved = true;
    const comes = !!this.toPan;
    if (!comes) this.stop();
    this.toPan = view;
    if (comes) return;
    this.raf = requestAnimationFrame(() => {
      const to = this.toPan;
      this.toPan = null;
      this.raf = 0;
      if (to) this.view = to;
      this.wake();
    });
  },
  track(x, y, first) {
    if (first) this.trail = [];
    const t = performance.now();
    this.trail.push({ t, x, y });
    while (this.trail.length > 2 && t - this.trail[0].t > 90) this.trail.shift();
  },
  // Lets go of it: it goes on by itself, and comes to rest.
  fling() {
    const a = this.trail[0], b = this.trail.at(-1);
    this.trail = [];
    if (!a || !b || b.t - a.t < 8 || performance.now() - b.t > 40 || still()) return;
    let vx = ((b.x - a.x) / (b.t - a.t)) * 16.67, vy = ((b.y - a.y) / (b.t - a.t)) * 16.67;
    if (Math.hypot(vx, vy) < 2) return;
    if (this.toPan) this.view = this.toPan;
    this.stop();
    let last = performance.now();
    const step = (now) => {
      const f = Math.min(4, (now - last) / 16.67), v = this.view;
      last = now;
      this.view = { ...v, x: v.x + vx * f, y: v.y + vy * f };
      vx *= 0.92 ** f;
      vy *= 0.92 ** f;
      this.raf = Math.hypot(vx, vy) > 0.1 ? requestAnimationFrame(step) : 0;
      this.wake();
    };
    this.raf = requestAnimationFrame(step);
  },
};
