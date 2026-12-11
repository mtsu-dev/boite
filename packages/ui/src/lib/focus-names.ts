/**
 * The name of an icon-only button, shown beside it while the keyboard is on it: a mouse reads that name
 * in the button's tooltip, which a keyboard never opens. A button with words of its own needs none, and
 * a panel tab keeps its own way of showing its name (`RightPanel.svelte`). The bubble is the tooltip's
 * surface (styles/surfaces.css), in the top layer so a dialog does not cover it, and hidden from
 * assistive technology, which already reads the button's name.
 */

const HIDDEN = '.visually-hidden, .sr-only, svg, [hidden], [aria-hidden=true]';

/** True when the button draws no words: its glyph alone says what it does. */
function iconOnly(button: HTMLElement): boolean {
  const walker = document.createTreeWalker(button, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const parent = node.parentElement;
    if (!node.textContent?.trim() || !parent || parent.closest(HIDDEN)) continue;
    // A label the strip hides with `display: none` (a surface head's Stop) leaves the glyph alone.
    if (parent.checkVisibility?.() === false) continue;
    return false;
  }
  return true;
}

/** The name the button's tooltip shows, else its accessible name. */
export function focusName(target: EventTarget | null): string | null {
  if (!(target instanceof HTMLElement) || !target.matches('button, a[href]')) return null;
  if (target.closest('[role=tab], [role=tablist]')) return null;
  const name = (target.getAttribute('title') || target.getAttribute('aria-label') || '').trim();
  return name && iconOnly(target) ? name : null;
}

/** Shows the bubble on keyboard focus until the focus, the pointer or the page moves. Returns the uninstall. */
export function focusNames(): () => void {
  let bubble: HTMLElement | null = null;
  const hide = () => { bubble?.remove(); bubble = null; };
  const show = (event: FocusEvent) => {
    hide();
    const target = event.target as HTMLElement;
    const name = focusName(target);
    if (!name || !target.matches(':focus-visible')) return;
    bubble = document.createElement('div');
    bubble.className = 'focus-name tooltip-surface';
    bubble.dataset.testid = 'focus-name';
    bubble.setAttribute('aria-hidden', 'true');
    bubble.setAttribute('popover', 'manual');
    bubble.textContent = name;
    document.body.append(bubble);
    bubble.showPopover?.();
    const box = target.getBoundingClientRect();
    const gap = 6, margin = 8;
    const below = box.bottom + gap + bubble.offsetHeight <= window.innerHeight - margin;
    const left = box.left + box.width / 2 - bubble.offsetWidth / 2;
    bubble.style.left = `${Math.max(margin, Math.min(left, window.innerWidth - bubble.offsetWidth - margin))}px`;
    bubble.style.top = `${below ? box.bottom + gap : Math.max(margin, box.top - gap - bubble.offsetHeight)}px`;
  };
  document.addEventListener('focusin', show, true);
  document.addEventListener('focusout', hide, true);
  document.addEventListener('pointerdown', hide, true);
  window.addEventListener('scroll', hide, true);
  window.addEventListener('blur', hide);
  return () => {
    hide();
    document.removeEventListener('focusin', show, true);
    document.removeEventListener('focusout', hide, true);
    document.removeEventListener('pointerdown', hide, true);
    window.removeEventListener('scroll', hide, true);
    window.removeEventListener('blur', hide);
  };
}
