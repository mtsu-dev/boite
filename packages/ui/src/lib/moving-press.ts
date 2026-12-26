/*
 * A press on something that moves.
 *
 * A screen slides, a pane makes its room, a sheet rises: for 200 ms what a
 * person sees under their finger is on its way somewhere else. A press lasts
 * 60 to 120 ms, so the button can leave a finger that stays still, and the
 * browser then says the click to whatever is there at the release, or to
 * nothing. The click goes to what was pressed.
 *
 * Only a still pointer, and only an element its own movement took away: one
 * that something covered during the press (its own menu, a dialog) is left to
 * the browser, as is a finger that scrolls or stops a scroll.
 */

const PRESSED = 'button, a[href], summary, label, ' +
  ['button', 'link', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'option', 'tab', 'switch', 'radio', 'checkbox', 'treeitem'].map(role => `[role=${role}]`).join(', ');
/** How far a finger that means to stay still may wander. */
const SLOP_PX = 10;

const under = (element: Element, x: number, y: number): boolean => {
  const box = element.getBoundingClientRect();
  return x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
};

export function startMovingPress(): () => void {
  let press: { target: Element; id: number; x: number; y: number; finger: boolean } | null = null;
  /** The click sent in the browser's place: its own, still to come, goes nowhere. */
  let answered = false;

  const down = (event: PointerEvent) => {
    answered = false;
    const target = event.isPrimary && event.button === 0 && event.target instanceof Element ? event.target.closest(PRESSED) : null;
    press = target && { target, id: event.pointerId, x: event.clientX, y: event.clientY, finger: event.pointerType !== 'mouse' };
  };
  const up = (event: PointerEvent) => {
    const held = press;
    press = null;
    if (!held || held.id !== event.pointerId || !held.target.isConnected) return;
    if (Math.hypot(event.clientX - held.x, event.clientY - held.y) > SLOP_PX) return;
    // A mouse's release says what is under it; a finger's keeps saying what it was put down on.
    if (!held.finger && event.target instanceof Node && held.target.contains(event.target)) return;
    if (under(held.target, event.clientX, event.clientY)) return;
    // Switched off or left behind during the press, as after a double click: the browser would not press it either.
    if (held.target.matches(':disabled') || held.target.closest('[inert]')) return;
    const { clientX, clientY, ctrlKey, shiftKey, altKey, metaKey } = event;
    held.target.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, composed: true, detail: 1, clientX, clientY, ctrlKey, shiftKey, altKey, metaKey }));
    // Only now: a label has just clicked its own field, and that one counts.
    answered = true;
  };
  const click = (event: MouseEvent) => {
    // A key's click has no count: it is a press of its own.
    if (!answered || !event.isTrusted || event.detail === 0) return;
    answered = false;
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  const leave = () => { press = null; };
  /** A finger put down on a list that still runs stops it, and presses nothing. */
  const scroll = (event: Event) => { if (press?.finger && event.target instanceof Node && event.target.contains(press.target)) press = null; };

  const options = { capture: true, passive: true } as const;
  window.addEventListener('pointerdown', down, options);
  window.addEventListener('pointerup', up, options);
  window.addEventListener('pointercancel', leave, options);
  window.addEventListener('scroll', scroll, options);
  window.addEventListener('click', click, true);
  return () => {
    window.removeEventListener('pointerdown', down, options);
    window.removeEventListener('pointerup', up, options);
    window.removeEventListener('pointercancel', leave, options);
    window.removeEventListener('scroll', scroll, options);
    window.removeEventListener('click', click, true);
  };
}
