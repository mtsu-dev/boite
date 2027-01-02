/*
 * A click on Send waits for the keys still landing in the box.
 *
 * A webview hands key presses to the page one at a time, each after the page
 * answered the last, while a click goes at once. When the page fell behind a
 * fast typist or a typing tool, a click on Send overtook the keys still held
 * back: the message went out cut, and the rest landed in the emptied box. A
 * click that comes within a moment of the last key now waits until the keys
 * have stopped, a little longer each time one lands. A person moves to the
 * mouse slower than that moment, so a click after typing sends at once. Enter
 * needs none of it: it is a key, and comes after the ones before it.
 *
 * A page far behind lands a key less often than that moment, so a pause alone
 * proves nothing there. Each key carries the time it was pressed: one that
 * landed long after it was pressed says the page runs behind. A click then
 * waits for a pause longer than the slowest the page took between two keys,
 * and as long after the click as the latest key took to land: the keys pressed
 * just before the click come about that late. A click on a box that already
 * stayed still that long behind waits one step at most: the page caught up,
 * so a key pressed meanwhile has nothing queued ahead of it.
 *
 * A person who clicks Send and goes to another conversation at once sent their
 * message: the click that leaves, or the app's own shortcut, ends the wait
 * (`hurry`) rather than drop the send. A press that opens nothing (`pressLeaves`)
 * leaves the wait as it is: it overtakes the held keys as the click did.
 */

/** How long the box must stay without a new key before a click sends. */
export const KEYS_QUIET_MS = 250;
/** The longest a click waits, keys landing or not. */
export const KEYS_LONGEST_MS = 3000;
/** The longest a click waits on a page that runs behind the keyboard. */
export const KEYS_BEHIND_LONGEST_MS = 30_000;

/** A press outside the box's card, on something that may open another conversation or page. */
export const pressLeaves = (target: EventTarget | null, card: Element | undefined): boolean =>
  target instanceof Element && !card?.contains(target)
  && target.closest('a[href], button, [role="button"], [role="option"], [role="menuitem"], [role="tab"], [data-thread-id]') !== null;

export function sendAfterKeys(now: () => number = () => performance.now()) {
  let last = Number.NEGATIVE_INFINITY;
  let landed = Number.NEGATIVE_INFINITY;
  let slowest = 0; // The longest the page took between two keys since it fell behind; 0 while it keeps up.
  let late = 0; // How long the latest key took from its press to the box.
  let waiting = false;
  let held: (() => void) | undefined; // What the waiting click sends.
  let timer: ReturnType<typeof setTimeout> | undefined;
  return {
    /** A key, or any typed change, just landed in the box. */
    typed(): void { last = now(); },
    /** A key landed; `at` is when it was pressed (the event's `timeStamp`). */
    pressed(at: number): void {
      const time = now();
      late = Math.max(0, time - at);
      // Behind, the page took this long for the key: since the one before, or since it was pressed.
      slowest = late > KEYS_QUIET_MS ? Math.max(slowest, Math.min(time - landed, late)) : 0;
      landed = last = time;
    },
    /** Sends now, or once the keys still landing have stopped. `clicked` is when the click was made (its `timeStamp`). */
    send(run: () => void, clicked = Number.NEGATIVE_INFINITY): void {
      if (waiting) return;
      const start = now();
      const check = () => {
        const time = now(), quiet = time - last;
        const need = slowest > 0 ? Math.min(slowest + KEYS_QUIET_MS, KEYS_LONGEST_MS) : KEYS_QUIET_MS;
        const longest = slowest > 0 ? KEYS_BEHIND_LONGEST_MS : KEYS_LONGEST_MS;
        // A box still for a step and a pause before the click had no keys queued: one pressed since lands within a step.
        const after = clicked - last >= need ? slowest : late;
        const caughtUp = slowest === 0 || time - clicked >= after;
        if ((quiet >= need && caughtUp) || time - start >= longest) { waiting = false; run(); return; }
        waiting = true;
        held = run;
        timer = setTimeout(check, Math.max(1, Math.min(Math.max(need - quiet, after - (time - clicked)), longest - (time - start))));
      };
      check();
    },
    /** The person goes elsewhere: a click still waiting sends now, before the box it was made in leaves the screen. */
    hurry(): void {
      if (!waiting) return;
      this.cancel();
      held?.();
    },
    /** A click still waiting sends nothing: the message went another way, or the box is gone. */
    cancel(): void { clearTimeout(timer); timer = undefined; waiting = false; }
  };
}
