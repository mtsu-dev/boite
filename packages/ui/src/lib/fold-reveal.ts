/**
 * A fold opened near the bottom of a scrolled list grows below the visible
 * edge, and with the list anchored at its end the user sees nothing happen.
 * This follows the opening frame by frame: the list scrolls by what the fold
 * pushed past the bottom edge, and stops when the fold's header reaches the
 * top, so a fold longer than the list still starts at its header. A wheel,
 * a touch, a press on the list or its scrollbar, or a scrolling key hands it
 * back to the user at once. The list's own snapping is off while it follows:
 * each step would otherwise land back on the row the list last rested on.
 * Folds of one list can follow at once (a second header opened from the
 * keyboard): the list gets its own snapping back when the last one stops.
 */

/** The keys that scroll a list with the focus inside it. */
const SCROLL_KEYS = new Set(['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End', ' ']);

/** Room kept above the header when it rises to the top. */
const MARGIN = 6;
/** Longer than the fold's own transition, for rows that load at the first opening. */
const FOLLOW_MS = 700;

/** Each list whose snapping a follow took off: the value it had before the first, and how many follow it now. */
const held = new WeakMap<HTMLElement, { own: string; follows: number }>();

/** Takes the list's snapping off for one more follow. */
function holdSnap(scroller: HTMLElement): void {
  const hold = held.get(scroller);
  if (hold) { hold.follows += 1; return; }
  held.set(scroller, { own: scroller.style.scrollSnapType, follows: 1 });
  scroller.style.scrollSnapType = 'none';
}

/** One follow fewer: the last one gives the list the snapping it had before the first. */
function releaseSnap(scroller: HTMLElement): void {
  const hold = held.get(scroller);
  if (!hold || --hold.follows > 0) return;
  held.delete(scroller);
  scroller.style.scrollSnapType = hold.own;
}

/** The element that scrolls `node`, the nearest ancestor whose content may overflow vertically. */
export function scrollerOf(node: Element): HTMLElement | null {
  for (let element = node.parentElement; element; element = element.parentElement) {
    const overflow = getComputedStyle(element).overflowY;
    if (overflow === 'auto' || overflow === 'scroll') return element;
  }
  return null;
}

/** How far to scroll so `section` shows more of itself without its top leaving `scroller`. */
function revealDelta(section: DOMRect, scroller: DOMRect, paddingBottom = 0): number {
  const below = section.bottom - (scroller.bottom - paddingBottom);
  const room = section.top - scroller.top - MARGIN;
  return Math.max(0, Math.min(below, room));
}

/** Follows the opening after optional lazy content is ready. Returns a function that stops early. */
export function revealFold(header: Element, follow = FOLLOW_MS, contentReady?: Promise<void>): () => void {
  const section = header.parentElement;
  const scroller = scrollerOf(header);
  if (!section || !scroller || typeof requestAnimationFrame !== 'function') return () => {};
  const padding = parseFloat(getComputedStyle(scroller).paddingBottom) || 0;
  let frame = 0, until = 0, stopped = false;
  /** Whether this follow holds the list's snapping off: released once, however many times it stops. */
  let holding = false;
  const key = (event: KeyboardEvent) => { if (SCROLL_KEYS.has(event.key)) stop(); };
  const stop = () => {
    stopped = true;
    cancelAnimationFrame(frame);
    if (holding) releaseSnap(scroller);
    holding = false;
    scroller.removeEventListener('wheel', stop);
    scroller.removeEventListener('touchstart', stop);
    scroller.removeEventListener('pointerdown', stop);
    scroller.removeEventListener('keydown', key);
  };
  scroller.addEventListener('wheel', stop, { passive: true });
  scroller.addEventListener('touchstart', stop, { passive: true });
  scroller.addEventListener('pointerdown', stop, { passive: true });
  scroller.addEventListener('keydown', key);
  const step = (time: number) => {
    if (!section.isConnected || !scroller.isConnected) return stop();
    const delta = revealDelta(section.getBoundingClientRect(), scroller.getBoundingClientRect(), padding);
    // Instant: a list with smooth scrolling would otherwise trail the fold it follows.
    if (delta >= 1) scroller.scrollTo({ top: scroller.scrollTop + delta, behavior: 'instant' });
    if (time < until) frame = requestAnimationFrame(step);
    else stop();
  };
  const start = () => {
    if (stopped) return;
    holdSnap(scroller);
    holding = true;
    until = performance.now() + follow;
    frame = requestAnimationFrame(step);
  };
  if (contentReady) void contentReady.then(start, stop);
  else start();
  return stop;
}
