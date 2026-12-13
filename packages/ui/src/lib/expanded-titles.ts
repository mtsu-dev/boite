/*
 * A pressed trigger's tooltip leaves while the pointer is still on it.
 *
 * Triggers carry a `title`, which the webview draws as a native tooltip. The
 * Linux webview keeps that tooltip drawn after the click that opened the
 * trigger's surface, on top of it, until the pointer moves elsewhere: the
 * context ring's "78 % left" sat over the popover's last row. So a press
 * holds the title aside until the pointer leaves the trigger, and a trigger
 * named only by its title keeps that name as its `aria-label` meanwhile. Only
 * the press holds it: a trigger open for long (the list column's toggle, a
 * fold) keeps its tooltip for the next hover.
 */

interface Held { title: string; labelled: boolean }

export function holdExpandedTitles(root: Document | HTMLElement = document): () => void {
  const held = new WeakMap<Element, Held>();
  const hold = (element: Element) => {
    const title = element.getAttribute('title');
    if (title === null) return;
    // A title Svelte wrote while held replaces the one held.
    const before = held.get(element);
    // Only a trigger the title alone names: words of its own name it already.
    const labelled = before?.labelled ?? (!element.hasAttribute('aria-label') && !element.hasAttribute('aria-labelledby') && !element.textContent?.trim());
    held.set(element, { title, labelled });
    if (labelled) element.setAttribute('aria-label', title);
    element.removeAttribute('title');
  };
  const release = (element: Element) => {
    const entry = held.get(element);
    if (!entry) return;
    held.delete(element);
    if (!element.hasAttribute('title')) element.setAttribute('title', entry.title);
    if (entry.labelled && element.getAttribute('aria-label') === entry.title) element.removeAttribute('aria-label');
  };
  const observer = new MutationObserver(records => {
    for (const record of records) {
      const element = record.target;
      if (!(element instanceof Element)) continue;
      // A title Svelte wrote under the pointer (Pause became Resume, Open became Close) goes too.
      if (held.has(element) && element.hasAttribute('title')) hold(element);
    }
  });
  observer.observe(root, { subtree: true, attributes: true, attributeFilter: ['title'] });
  const pressed = (event: Event) => {
    const target = event.target instanceof Element ? event.target.closest('[title]') : null;
    if (!target) return;
    // Held and titled again: the press changed what the control does (Pause became Resume), so the new words go too.
    const again = held.has(target);
    hold(target);
    if (!again) target.addEventListener('pointerleave', () => release(target), { once: true });
  };
  root.addEventListener('pointerdown', pressed, true);
  return () => { observer.disconnect(); root.removeEventListener('pointerdown', pressed, true); };
}
