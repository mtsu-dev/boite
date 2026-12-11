/*
 * A control reached by the keyboard shows its name, as a hover shows its
 * title. An icon button (the send arrow, the context ring) is named only by
 * its `title`, which the webview draws for the mouse alone: Tab landed on a
 * bare glyph. The name shows just above the control, gone on the next key,
 * press or scroll. A worded control whose title says no more stays as it is,
 * and an expanded trigger has its title held aside (`expanded-titles.ts`).
 */

export function showFocusNames(root: Document = document): () => void {
  let keyboard = false;
  let label: HTMLElement | null = null;
  const hide = () => { label?.remove(); label = null; };
  const show = (event: Event) => {
    hide();
    const target = event.target;
    if (!keyboard || !(target instanceof HTMLElement)) return;
    const name = target.getAttribute('title')?.trim();
    if (!name || name === target.textContent?.trim() || target.getAttribute('aria-expanded') === 'true') return;
    label = root.createElement('div');
    label.className = 'focus-name';
    label.dataset.testid = 'focus-name';
    label.setAttribute('aria-hidden', 'true');
    label.textContent = name;
    root.body.append(label);
    const box = target.getBoundingClientRect();
    const own = label.getBoundingClientRect();
    const view = root.documentElement.clientWidth || window.innerWidth;
    const left = Math.max(4, Math.min(box.left + box.width / 2 - own.width / 2, view - own.width - 4));
    // Above the control, or under it when the window's top is too near.
    const top = box.top - own.height - 6 >= 4 ? box.top - own.height - 6 : box.bottom + 6;
    label.style.left = `${left}px`;
    label.style.top = `${top}px`;
  };
  const key = (event: KeyboardEvent) => { if (event.key === 'Tab' || event.key.startsWith('Arrow')) keyboard = true; else hide(); };
  const press = () => { keyboard = false; hide(); };
  root.addEventListener('keydown', key, true);
  root.addEventListener('pointerdown', press, true);
  root.addEventListener('focusin', show);
  root.addEventListener('focusout', hide);
  root.addEventListener('scroll', hide, true);
  return () => {
    hide();
    root.removeEventListener('keydown', key, true);
    root.removeEventListener('pointerdown', press, true);
    root.removeEventListener('focusin', show);
    root.removeEventListener('focusout', hide);
    root.removeEventListener('scroll', hide, true);
  };
}
