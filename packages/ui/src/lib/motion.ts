/** Settings, Appearance, Reduce animations: per device, beside the theme. index.html stamps it before the first paint. */
export const MOTION_STORAGE_KEY = 'boite.motion';

/** Whether this device asked the app itself for less motion, whatever the system says. */
export function readReducedMotion(): boolean {
  try {
    return window.localStorage.getItem(MOTION_STORAGE_KEY) === 'reduced';
  } catch {
    return false;
  }
}

/** On stamps `data-motion='reduced'`; off removes it, so the system setting alone decides again. */
export function applyReducedMotion(reduced: boolean): void {
  if (reduced) document.documentElement.dataset['motion'] = 'reduced';
  else delete document.documentElement.dataset['motion'];
}

export function setReducedMotion(reduced: boolean): void {
  try {
    if (reduced) window.localStorage.setItem(MOTION_STORAGE_KEY, 'reduced');
    else window.localStorage.removeItem(MOTION_STORAGE_KEY);
  } catch {
    /* a browser that refuses storage still stills this session */
  }
  applyReducedMotion(reduced);
}

/** The page's own request for less motion: the switch above, or a test standing in for the system. */
export function stilled(): boolean {
  return typeof document !== 'undefined' && document.documentElement.dataset['motion'] === 'reduced';
}

/**
 * Whether a scroll the app makes itself may glide. The system's reduced motion
 * setting says no, and so does `html[data-motion='reduced']`, which the
 * Reduce animations switch sets and the tests set because jsdom has no media
 * queries.
 */
export function glides(): boolean {
  if (stilled()) return false;
  return typeof matchMedia !== 'function' || !matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/**
 * Slides an element that a layout change just moved from the top it had
 * before, over `--dur-3`. Nothing moves under reduced motion or for less than
 * a pixel.
 */
export function slideFrom(element: HTMLElement, top: number): void {
  const delta = top - element.getBoundingClientRect().top;
  if (Math.abs(delta) < 1 || !glides() || typeof element.animate !== 'function') return;
  const style = getComputedStyle(element);
  const token = style.getPropertyValue('--dur-3').trim();
  const duration = parseFloat(token) * (token.endsWith('ms') ? 1 : 1000) || 0;
  element.animate([{ transform: `translateY(${delta}px)` }, { transform: 'none' }], { duration, easing: style.getPropertyValue('--ease-out-quint').trim() || 'ease-out' });
}
