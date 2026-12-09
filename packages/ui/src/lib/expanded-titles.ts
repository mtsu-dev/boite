/*
 * A trigger's tooltip leaves while the menu or popover it opened is up.
 *
 * Triggers carry a `title`, which the webview draws as a native tooltip. The
 * Linux webview keeps that tooltip drawn after the click that opened the
 * trigger's surface, on top of it, until the pointer moves elsewhere: the
 * context ring's "78 % left" sat over the popover's last row. Every such
 * trigger says it is open with `aria-expanded="true"`, so while it is, its
 * title is held aside and given back when it closes. A trigger named only by
 * its title keeps that name as its `aria-label` meanwhile.
 */

interface Held { title: string; labelled: boolean }

export function holdExpandedTitles(root: Document | HTMLElement = document): () => void {
  const held = new WeakMap<Element, Held>();
  const hold = (element: Element) => {
    const title = element.getAttribute('title');
    if (title === null) return;
    // A title Svelte wrote while the surface was open replaces the one held.
    const before = held.get(element);
    const labelled = before?.labelled ?? (!element.hasAttribute('aria-label') && !element.hasAttribute('aria-labelledby'));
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
  const expanded = (element: Element) => element.getAttribute('aria-expanded') === 'true';
  for (const element of root.querySelectorAll('[aria-expanded="true"][title]')) hold(element);
  const observer = new MutationObserver(records => {
    for (const record of records) {
      const element = record.target;
      if (!(element instanceof Element)) continue;
      if (record.attributeName === 'aria-expanded') {
        if (expanded(element)) hold(element);
        else release(element);
      } else if (record.attributeName === 'title' && expanded(element) && element.hasAttribute('title')) {
        hold(element);
      }
    }
  });
  observer.observe(root, { subtree: true, attributes: true, attributeFilter: ['aria-expanded', 'title'] });
  return () => observer.disconnect();
}
