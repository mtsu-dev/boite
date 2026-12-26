/*
 * The focus of a button that switches itself off while it works.
 *
 * Every action that takes a moment disables its button until it ends, and the
 * browser takes the focus of a disabled one away: a person at the keyboard was
 * thrown back to the top of the page, with the result out of reach. The button
 * gets it back as it comes back, unless the person went somewhere else
 * meanwhile. Only a focus that showed: a pointer leaves none to give back.
 */
export function startKeptFocus(): () => void {
  let held: HTMLElement | null = null;
  let shown = false;
  const watch = new MutationObserver(() => {
    if (!held) return;
    if (held.matches(':disabled')) { shown ||= document.activeElement === held && held.matches(':focus-visible'); return; }
    if (shown && held.isConnected && (document.activeElement ?? document.body) === document.body) held.focus({ preventScroll: true });
    shown = false;
  });
  const leave = () => { held = null; shown = false; watch.disconnect(); };
  const enter = (event: FocusEvent) => {
    if (event.target === held) return;
    leave();
    if (!(event.target instanceof HTMLElement) || !event.target.matches('button, input, select, textarea')) return;
    held = event.target;
    watch.observe(held, { attributes: true, attributeFilter: ['disabled'] });
  };
  /** The browser taking the focus of a disabled button away is not the person leaving it. */
  const out = (event: FocusEvent) => { if (event.target === held && !held?.matches(':disabled')) leave(); };
  window.addEventListener('focusin', enter);
  window.addEventListener('focusout', out);
  window.addEventListener('pointerdown', leave, true);
  return () => {
    leave();
    window.removeEventListener('focusin', enter);
    window.removeEventListener('focusout', out);
    window.removeEventListener('pointerdown', leave, true);
  };
}
