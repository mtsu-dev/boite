/**
 * The idle scheduling every lazy module shares. It imports nothing, so a module
 * the first screen holds can wait for idle without reaching the feature chunks
 * `prefetch.ts` fetches ahead.
 */

/** How long a frame is waited for where the browser draws none: a window behind another one, a page out of sight. */
const NO_FRAME_MS = 100;

/** Resolves once the frame being prepared is on the screen, so what a person looks at comes before what they do not see. */
export function painted(): Promise<void> {
  if (typeof requestAnimationFrame !== 'function' || document.hidden) return Promise.resolve();
  return new Promise(resolve => {
    const late = setTimeout(resolve, NO_FRAME_MS);
    requestAnimationFrame(() => { clearTimeout(late); setTimeout(resolve); });
  });
}

/** What a task may take where the browser does not say: half a frame. */
const SLICE_MS = 8;

/**
 * Runs `task` once the page is idle, after the first paint, or after `timeout`
 * ms at the latest. Safari has no requestIdleCallback: it waits `fallback` ms
 * instead. `left` answers the ms the task may still take before the page is
 * held. Returns the cancel.
 */
export function whenIdle(task: (left: () => number) => void, { timeout = 1500, fallback = 300 } = {}): () => void {
  if (typeof requestIdleCallback === 'function') {
    const id = requestIdleCallback(deadline => task(() => deadline.timeRemaining()), { timeout });
    return () => { if (typeof cancelIdleCallback === 'function') cancelIdleCallback(id); };
  }
  const id = setTimeout(() => {
    const until = performance.now() + SLICE_MS;
    task(() => until - performance.now());
  }, fallback);
  return () => clearTimeout(id);
}

/**
 * Runs `work` to its end `after` ms from now, in stretches of half a frame, each once the page is idle. What is left
 * is done at once when the page is hidden: a phone may never run it again. Returns the cancel.
 */
export function idleWork(work: Generator<void, unknown>, after: number): () => void {
  let cancel: () => void;
  const next = () => { cancel = whenIdle(() => run(document.hidden ? Infinity : performance.now() + SLICE_MS), { timeout: 1000, fallback: 20 }); };
  const hidden = () => { if (document.hidden) { cancel(); run(Infinity); } };
  const stop = () => { cancel(); document.removeEventListener('visibilitychange', hidden); };
  function run(until: number): void {
    while (!work.next().done) if (performance.now() >= until) { next(); return; }
    stop();
  }
  const timer = setTimeout(next, after);
  cancel = () => clearTimeout(timer);
  document.addEventListener('visibilitychange', hidden);
  return stop;
}
