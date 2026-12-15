import { stilled } from './motion';

/** How long one measure of the frame rate lasts. */
export const PACE_WINDOW_MS = 2000;
/** A frame that took longer than this is slow: under 20 frames a second. */
export const SLOW_FRAME_MS = 50;
/** Slow measures in a row before the page holds still: one alone is a busy moment. */
export const SLOW_WINDOWS = 2;
/** After a measure that kept up, how long the next animation waits before it is measured. */
export const PACE_REST_MS = 10_000;
/** A gap this long is a suspended or throttled page, not a slow computer. */
const STALL_MS = 1000;
/** Fewer frames than this say nothing. */
const MIN_FRAMES = 5;

/** Whether the median frame took longer than the slow-frame threshold. */
export function slowPace(frames: readonly number[]): boolean {
  if (frames.length < MIN_FRAMES) return false;
  const sorted = [...frames].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  const median = sorted.length % 2 ? sorted[middle]! : (sorted[middle - 1]! + sorted[middle]!) / 2;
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
  if (!view || typeof view.requestAnimationFrame !== 'function' || view.navigator.webdriver === true) return () => undefined;
  const root = doc.documentElement;
  let raf = 0;
  let slow = 0;
  let restUntil = 0;
  let stopped = false;

  const unseen = () => doc.hidden || root.hasAttribute('data-at-rest');
  const measure = () => {
    const frames: number[] = [];
    let first = 0;
    let last = 0;
    const tick = (now: number) => {
      raf = 0;
      if (stopped || stilled()) return;
      const gap = last ? now - last : 0;
      if (unseen() || gap > STALL_MS) { slow = 0; return; }
      if (last) frames.push(gap);
      else first = now;
      last = now;
      if (now - first < PACE_WINDOW_MS) { raf = view.requestAnimationFrame(tick); return; }
      if (!slowPace(frames)) { slow = 0; restUntil = now + PACE_REST_MS; return; }
      slow += 1;
      if (slow >= SLOW_WINDOWS) { root.dataset['motion'] = 'reduced'; stop(); return; }
      // Still slow: confirm at once rather than wait for another animation to start.
      measure();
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
    doc.removeEventListener('animationstart', started);
  };
  doc.addEventListener('animationstart', started);
  return stop;
}
