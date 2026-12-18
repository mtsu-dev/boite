import { stilled } from './motion';

/** How long one measure of the frame rate lasts. */
export const PACE_WINDOW_MS = 2000;
/** A frame that took longer than this is slow: under 20 frames a second. */
export const SLOW_FRAME_MS = 50;
/** Slow measures in a row before the page holds still: one alone is a busy moment. */
export const SLOW_WINDOWS = 2;
/** After a measure that kept up, how long the next animation waits before it is measured. */
export const PACE_REST_MS = 10_000;
/** A gap longer than this indicates a suspended or throttled page. */
const STALL_MS = 1000;

/** A complete window can contain as few as two gaps on a slow computer. */
export function slowPace(frames: readonly number[]): boolean {
  if (frames.reduce((duration, gap) => duration + gap, 0) < PACE_WINDOW_MS) return false;
  const sorted = [...frames].sort((a, b) => a - b);
  // The two middle positions coincide for an odd number of frames.
  const n = sorted.length;
  const median = (sorted[(n - 1) >>> 1]! + sorted[n >>> 1]!) / 2;
  return median > SLOW_FRAME_MS;
}

/**
 * Stills the app's animations on a computer that cannot keep up with them, so
 * nobody has to find a setting for it. When an animation starts, the frames of
 * the next `PACE_WINDOW_MS` are timed. `SLOW_WINDOWS` measures in a row under
 * 20 frames a second stamp `<html data-motion='reduced'>`, which
 * `styles/motion.css` and `glides()` already read: loops pause, transitions
 * cut, the tour's pictures show their last frame. The stamp lasts until the
 * page is loaded again, so the next start measures afresh and a computer that
 * was only busy gets its animations back.
 *
 * A measure counts only while someone can see the page: one that crosses a
 * hidden page, a window at rest (`lib/at-rest.ts`) or a stall is thrown away.
 * A driven browser is paced by its driver, so it is never judged. Returns the
 * way to stop.
 */
export function watchPace(doc: Document = document): () => void {
  const view = doc.defaultView;
  if (!view?.requestAnimationFrame || view.navigator.webdriver) return () => undefined;
  const root = doc.documentElement;
  const event = 'animationstart';
  let raf = 0;
  let slow = 0;
  let restUntil = 0;
  let stopped = false;

  const unseen = () => doc.hidden || root.hasAttribute('data-at-rest');
  const measure = (start?: number) => {
    const frames: number[] = [];
    let last = start;
    const tick = (now: number) => {
      raf = 0;
      if (stopped || stilled()) return;
      const gap = now - (last ?? now);
      if (unseen() || gap > STALL_MS) { slow = 0; return; }
      if (last !== undefined) frames.push(gap);
      start ??= now;
      last = now;
      if (now - start < PACE_WINDOW_MS) { raf = view.requestAnimationFrame(tick); return; }
      if (!slowPace(frames)) { slow = 0; restUntil = now + PACE_REST_MS; return; }
      slow += 1;
      if (slow >= SLOW_WINDOWS) { root.dataset['motion'] = 'reduced'; stop(); return; }
      // Start here so a stall before the next frame also breaks the streak.
      measure(now);
    };
    raf = view.requestAnimationFrame(tick);
  };
  const started = () => {
    if (raf || stilled() || unseen() || view.performance.now() < restUntil) return;
    measure();
  };
  const stop = () => {
    stopped = true;
    if (raf) view.cancelAnimationFrame(raf);
    raf = 0;
    doc.removeEventListener(event, started);
  };
  doc.addEventListener(event, started);
  return stop;
}
