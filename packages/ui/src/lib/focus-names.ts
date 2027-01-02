/**
 * The name of an icon-only button, shown beside it while the keyboard is on it: a mouse reads that name
 * in the button's tooltip, which a keyboard never opens. An icon button (the send arrow, the context ring)
 * is named only by its `title` or `aria-label`, so Tab landed on a bare glyph. A button with words of its
 * own needs none, an expanded trigger has its title held aside (`expanded-titles.ts`), and a panel tab
 * keeps its own way of showing its name (`RightPanel.svelte`). The bubble is the tooltip's surface
 * (styles/surfaces.css), in the top layer so a dialog does not cover it, hidden from assistive
 * technology, which already reads the button's name, and gone on the next key, press or scroll.
 */

import { isTab } from './focus';

const HIDDEN = '.visually-hidden, .sr-only, svg, [hidden], [aria-hidden=true]';

/** True when the button draws no words: its glyph alone says what it does. A live screen is no glyph. */
function iconOnly(button: HTMLElement): boolean {
  if (button.querySelector('canvas')) return false;
  const walker = button.ownerDocument.createTreeWalker(button, NodeFilter.SHOW_TEXT);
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
  if (target.closest('[role=tab], [role=tablist]') || target.getAttribute('aria-expanded') === 'true') return null;
  const name = (target.getAttribute('title') || target.getAttribute('aria-label') || '').trim();
  return name && iconOnly(target) ? name : null;
}

/** Whether the browser draws the focus ring, as it does for a keyboard focus. */
function focusVisible(target: HTMLElement): boolean {
  try { return target.matches(':focus-visible'); } catch { return false; }
}

/**
 * Shows the bubble on keyboard focus until the focus, a key, the pointer or the page moves: after Tab or an
 * arrow key, never after a press, and before either on the focus the browser rings. Returns the uninstall.
 */
export function focusNames(root: Document = document): () => void {
  const view = root.defaultView ?? window;
  let last: 'key' | 'pointer' | null = null;
  let bubble: HTMLElement | null = null;
  const hide = () => { bubble?.remove(); bubble = null; };
  const show = (event: FocusEvent) => {
    hide();
    const target = event.target as HTMLElement;
    const name = focusName(target);
    if (!name || last === 'pointer' || (last === null && !focusVisible(target))) return;
    bubble = root.createElement('div');
    bubble.className = 'focus-name tooltip-surface';
    bubble.dataset.testid = 'focus-name';
    bubble.setAttribute('aria-hidden', 'true');
    bubble.setAttribute('popover', 'manual');
    bubble.textContent = name;
    root.body.append(bubble);
    bubble.showPopover?.();
    const box = target.getBoundingClientRect();
    const gap = 6, margin = 8;
    const below = box.bottom + gap + bubble.offsetHeight <= view.innerHeight - margin;
    const left = box.left + box.width / 2 - bubble.offsetWidth / 2;
    bubble.style.left = `${Math.max(margin, Math.min(left, view.innerWidth - bubble.offsetWidth - margin))}px`;
    bubble.style.top = `${below ? box.bottom + gap : Math.max(margin, box.top - gap - bubble.offsetHeight)}px`;
  };
  const key = (event: KeyboardEvent) => { if (isTab(event) || event.key.startsWith('Arrow')) last = 'key'; else hide(); };
  const press = () => { last = 'pointer'; hide(); };
  root.addEventListener('keydown', key, true);
  root.addEventListener('pointerdown', press, true);
  root.addEventListener('focusin', show, true);
  root.addEventListener('focusout', hide, true);
  view.addEventListener('scroll', hide, true);
  view.addEventListener('blur', hide);
  return () => {
    hide();
    root.removeEventListener('keydown', key, true);
    root.removeEventListener('pointerdown', press, true);
    root.removeEventListener('focusin', show, true);
    root.removeEventListener('focusout', hide, true);
    view.removeEventListener('scroll', hide, true);
    view.removeEventListener('blur', hide);
  };
}
