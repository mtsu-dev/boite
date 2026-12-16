import { markFeature } from '@boite/contracts';
import { stilled } from '../motion';
import { layout, neutral, paint, type Draw, type Input, type Palette, type SceneFactory } from './drawing';
import { watchPalette } from './palette';

markFeature('boite-feature:draft-backdrop');

const IDLE_SECONDS = 30;
const FRAME_MS = 1000 / 30;

/** What the last frame cost, how many were drawn and where the scene's heart is on the canvas, for a test or a measurement to read. */
export const stats = { frames: 0, milliseconds: 0, heart: [0, 0] };

export interface RunningBackdrop {
  /** Reads the place of the words again, after they moved or changed size. */
  settle(): void;
  /** The screen went under a cover, or came back: nothing is drawn under one. */
  cover(covered: boolean): void;
  stop(): void;
}

/** A box of the canvas, in CSS pixels from its top left corner. */
export interface CalmBox {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface BackdropOptions {
  /** Called once the first frame is on the canvas. */
  ready?: () => void;
  /** Dim the scene around the words. Without a box the scene stays undimmed. */
  calm?: () => CalmBox | null;
  /** The block formed by the heading and composer. Keep this part in view when cropping. */
  heart?: () => CalmBox | null;
  /** The screen starts under a cover. */
  covered?: boolean;
}

/** Most windows fit the two compositions closely. On squarer or wider
 * windows share the difference between stretching and cropping the edges.
 * Pointer coordinates use the very same frame as the artwork. */
function frameFor(width: number, height: number, heart: number[], page: ReturnType<typeof layout>) {
  const scale = Math.max(width / page.w, height / page.h);
  const w = Math.max(width, page.w * scale * 0.84);
  const h = Math.max(height, page.h * scale * 0.84);
  return { x: (width - w) * heart[0]! / width, y: (height - h) * heart[1]! / height, width: w, height: h };
}

function quiet(ctx: CanvasRenderingContext2D, box: CalmBox, paper: Palette['paper']) {
  // The text can wrap or scroll away from its usual spot, notably above a phone keyboard.
  ctx.save();
  ctx.translate(box.x + box.width / 2, box.y + box.height / 2);
  ctx.scale(box.width * 0.72 + 28, box.height * 0.95 + 40);
  const shade = ctx.createRadialGradient(0, 0, 0.36, 0, 0, 1);
  shade.addColorStop(0, paint(paper, 0.84));
  shade.addColorStop(0.55, paint(paper, 0.68));
  shade.addColorStop(1, paint(paper, 0));
  ctx.fillStyle = shade;
  ctx.fillRect(-1, -1, 2, 2);
  ctx.restore();
}

function advance(input: Input, target: Input, dt: number): void {
  const ease = 1 - Math.exp(-dt * 9.5);
  for (const axis of ['x', 'y', 'dx', 'dy', 'power'] as const) input[axis] += (target[axis] - input[axis]) * ease;
  if (!target.power && input.power < 0.001) input.power = 0;
  for (const tap of input.taps) tap.age += dt;
  while (input.taps.length && input.taps[0]!.age > 4) input.taps.shift();
}

/** One canvas per empty draft. The illustration is decorative, so leave
 * the ordinary screen intact when a browser cannot allocate its layers. */
export function startBackdrop(canvas: HTMLCanvasElement, create: SceneFactory, options: BackdropOptions = {}): RunningBackdrop | null {
  const context = canvas.getContext('2d', { alpha: false });
  if (!context) return null;
  const ctx = context;
  const root = document.documentElement;
  const still = window.matchMedia('(prefers-reduced-motion: reduce)');
  const sharp = () => Math.min(2, window.devicePixelRatio || 1);
  let page = layout(false);
  let palette: Palette;
  let drawScene: Draw | undefined;
  let input: Input, target: Input;
  let rect: DOMRect;
  let frame: CalmBox;
  let calm: CalmBox | null;
  let density = 1;
  let raf = 0, last = 0, time = 0, releaseAt = 0;
  let idle = 0, speed = 1, asleep = false;
  let covered = !!options.covered, lost = false, stopped = false, dirty = true, ready = false;
  const hidden = () => stopped || lost || covered || document.hidden;
  const paused = () => asleep || still.matches || stilled() || root.hasAttribute('data-at-rest');

  function measure(): boolean {
    rect = canvas.getBoundingClientRect();
    const { width, height } = rect;
    if (!width || !height) return false;
    density = sharp();
    const pixelsWide = Math.round(width * density);
    const pixelsHigh = Math.round(height * density);
    const widthChanged = canvas.width !== pixelsWide;
    const heightChanged = canvas.height !== pixelsHigh;
    if (widthChanged) canvas.width = pixelsWide;
    if (heightChanged) canvas.height = pixelsHigh;
    const phone = width < height * 0.85;
    if (phone !== page.phone) {
      page = layout(phone);
      drawScene = undefined;
    }
    calm = options.calm?.() ?? null;
    const heart = options.heart?.();
    stats.heart[0] = heart ? heart.x + heart.width / 2 : width / 2;
    stats.heart[1] = heart ? heart.y + heart.height / 2 : height / 2;
    frame = frameFor(width, height, stats.heart, page);
    dirty = true;
    return widthChanged || heightChanged;
  }

  function draw() {
    if (!rect.width || !rect.height) return;
    const start = performance.now();
    ctx.save();
    try {
      if (!drawScene) {
        const config = { ...palette, ...page };
        drawScene = create(config);
        input = neutral(config);
        target = neutral(config);
        releaseAt = 0;
      }
      ctx.scale(canvas.width / rect.width, canvas.height / rect.height);
      ctx.fillStyle = paint(palette.paper);
      ctx.fillRect(0, 0, rect.width, rect.height);
      ctx.save();
      try {
        ctx.translate(frame.x, frame.y);
        ctx.scale(frame.width / page.w, frame.height / page.h);
        drawScene(ctx, time, input);
      } finally {
        ctx.restore();
      }
      if (calm) quiet(ctx, calm, palette.paper);
    } catch (error) {
      console.warn('Could not draw the new conversation background', error);
      delete canvas.dataset['ready'];
      stopped = true;
      return;
    } finally {
      ctx.restore();
    }
    stats.frames++;
    stats.milliseconds = performance.now() - start;
    dirty = false;
    if (!ready) {
      ready = true;
      options.ready?.();
    }
  }

  function tick(now: number) {
    raf = 0;
    if (hidden()) return;
    if (last && now - last < FRAME_MS - 1) {
      raf = requestAnimationFrame(tick);
      return;
    }
    const dt = last ? Math.min(0.075, (now - last) / 1000) : 0;
    last = now;
    idle += dt;
    speed += ((idle < IDLE_SECONDS ? 1 : 0) - speed) * (1 - Math.exp(-dt * 1.5));
    time += dt * speed;
    if (density !== sharp()) measure();
    if (drawScene) {
      if (releaseAt && time >= releaseAt) {
        target.power = 0;
        releaseAt = 0;
      }
      advance(input, target, dt * speed);
    }
    draw();
    asleep = idle >= IDLE_SECONDS && speed < 0.01;
    if (!asleep && !stopped) raf = requestAnimationFrame(tick);
  }

  function pace() {
    cancelAnimationFrame(raf);
    raf = last = 0;
    if (hidden()) return;
    if (paused()) {
      if (dirty) draw();
    } else raf = requestAnimationFrame(tick);
  }

  function settle() {
    // Resizing clears the canvas. Repaint before the browser presents this frame.
    const resized = measure();
    if (!hidden() && (resized || paused())) draw();
  }

  function stir() {
    idle = 0;
    if (!asleep) return;
    asleep = false;
    pace();
  }
  function leave() {
    if (drawScene) target.power = 0;
  }
  function point(event: PointerEvent) {
    stir();
    if (!raf || !drawScene || !rect.width || !rect.height || event.button > 0) return;
    const x = event.clientX - rect.left;
    const y = event.clientY - rect.top;
    const element = event.target;
    if (x < 0 || y < 0 || x > rect.width || y > rect.height ||
        (element instanceof Element && (!canvas.parentElement?.contains(element) ||
          element.closest('button, a, input, textarea, [contenteditable], [data-testid=composer]')))) {
      leave();
      return;
    }
    const u = (x - frame.x) / frame.width;
    const v = (y - frame.y) / frame.height;
    const down = event.type === 'pointerdown';
    target.x = u * page.w;
    target.y = v * page.h;
    if (!target.power || (down && event.pointerType !== 'mouse')) {
      input.x = target.x;
      input.y = target.y;
      input.gesture++;
    }
    target.dx = 2 * u - 1;
    target.dy = 2 * v - 1;
    target.power = 1;
    releaseAt = 0;
    // Dropping a live impulse rewinds the road and disc. Let the oldest
    // finish, even in a burst of taps, and bound the work per frame.
    if (down && input.taps.length < 40) input.taps.push({ x: target.x, y: target.y, age: 0 });
  }
  function release(event: PointerEvent) {
    if (event.pointerType !== 'mouse') releaseAt = time + 0.65;
  }

  measure();
  const unwatch = watchPalette(canvas, (next) => {
    palette = next;
    drawScene = undefined;
    dirty = true;
    if (ready) pace();
  });
  const sized = new ResizeObserver(settle);
  sized.observe(canvas);
  const motion = new MutationObserver(pace);
  motion.observe(root, { attributes: true, attributeFilter: ['data-motion', 'data-at-rest'] });
  // A move between displays can change density without a resize, even while paused.
  let dense: MediaQueryList | undefined;
  function rescale() {
    dense?.removeEventListener('change', rescale);
    dense = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`);
    dense.addEventListener('change', rescale);
    if (density !== sharp()) settle();
  }
  rescale();

  const events = new AbortController();
  const { signal } = events;
  const passive = { signal, passive: true, capture: true };
  still.addEventListener('change', pace, { signal });
  document.addEventListener('visibilitychange', pace, { signal });
  window.addEventListener('resize', settle, { signal });
  window.addEventListener('pointermove', point, passive);
  window.addEventListener('pointerdown', point, passive);
  window.addEventListener('pointerup', release, passive);
  window.addEventListener('pointercancel', leave, passive);
  window.addEventListener('keydown', stir, passive);
  window.addEventListener('wheel', stir, passive);
  root.addEventListener('pointerleave', leave, { signal });
  canvas.addEventListener('contextlost', () => { lost = dirty = true; pace(); }, { signal });
  canvas.addEventListener('contextrestored', () => { lost = false; drawScene = undefined; pace(); }, { signal });
  pace();

  return {
    settle,
    cover(next) {
      if (covered === next) return;
      covered = next;
      leave();
      pace();
    },
    stop() {
      stopped = true;
      cancelAnimationFrame(raf);
      unwatch();
      events.abort();
      sized.disconnect();
      motion.disconnect();
      dense?.removeEventListener('change', rescale);
      drawScene = undefined;
      canvas.width = canvas.height = 0;
    }
  };
}
