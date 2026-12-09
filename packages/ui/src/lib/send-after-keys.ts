/*
 * A click on Send waits for the keys still landing in the box.
 *
 * A webview hands key presses to the page one at a time, each after the page
 * answered the last, while a click goes at once. When the page fell behind a
 * fast typist or a typing tool, a click on Send overtook the keys still held
 * back: the message went out cut, and the rest landed in the emptied box. A
 * click that comes within a moment of the last key now waits until the keys
 * have stopped, a little longer each time one lands, and never more than a
 * few seconds. A person moves to the mouse slower than that moment, so a
 * click after typing sends at once. Enter needs none of it: it is a key, and
 * comes after the ones before it.
 */

/** How long the box must stay without a new key before a click sends. */
export const KEYS_QUIET_MS = 250;
/** The longest a click waits, keys landing or not. */
export const KEYS_LONGEST_MS = 3000;

export function sendAfterKeys(now: () => number = () => performance.now()) {
  let last = Number.NEGATIVE_INFINITY;
  let waiting = false;
  return {
    /** A key, or any typed change, just landed in the box. */
    typed(): void { last = now(); },
    /** Sends now, or once the keys still landing have stopped. */
    send(run: () => void): void {
      if (waiting) return;
      const start = now();
      const check = () => {
        const quiet = now() - last;
        if (quiet >= KEYS_QUIET_MS || now() - start >= KEYS_LONGEST_MS) { waiting = false; run(); return; }
        waiting = true;
        setTimeout(check, Math.min(KEYS_QUIET_MS - quiet, KEYS_LONGEST_MS - (now() - start)));
      };
      check();
    }
  };
}
