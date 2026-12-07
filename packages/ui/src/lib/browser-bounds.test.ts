import { afterEach, expect, test } from 'vitest';
import { watchBrowserBounds } from './browser-bounds';

function box(el: HTMLElement, x: number, y: number, width: number, height: number): HTMLElement {
  el.getBoundingClientRect = () => ({ x, y, width, height, left: x, top: y, right: x + width, bottom: y + height, toJSON: () => ({}) }) as DOMRect;
  document.body.append(el);
  return el;
}

afterEach(() => { document.body.replaceChildren(); });

test('a decorative full-window layer leaves the page in place, a menu over it parks it', async () => {
  // The edge scrollbars' top layer: a popover over the whole window, hidden from assistive tech.
  const layer = document.createElement('div');
  layer.setAttribute('role', 'dialog');
  layer.setAttribute('aria-hidden', 'true');
  box(layer, 0, 0, 1920, 1080);
  const slot = box(document.createElement('div'), 1100, 100, 800, 900);
  const covered: boolean[] = [];
  const stop = watchBrowserBounds(slot, (rect, value) => { if (rect) covered.push(value); });
  expect(covered).toEqual([false]);

  const menu = document.createElement('div');
  menu.setAttribute('role', 'menu');
  box(menu, 1200, 200, 200, 300);
  await new Promise(resolve => setTimeout(resolve, 50));
  expect(covered.at(-1)).toBe(true);

  menu.remove();
  await new Promise(resolve => setTimeout(resolve, 50));
  expect(covered.at(-1)).toBe(false);
  stop();
});

test('a new pixel ratio alone, the layout unmoved, measures the slot again', async () => {
  const win = document.defaultView!;
  const kept = (['matchMedia', 'devicePixelRatio'] as const).map(name => [name, Object.getOwnPropertyDescriptor(win, name)] as const);
  const queries = new Map<string, Set<() => void>>();
  // A screen of another density: the ratio changes and its old resolution query stops matching.
  Object.defineProperty(win, 'matchMedia', { configurable: true, value: (query: string) => ({
    media: query,
    addEventListener: (_: string, listener: () => void) => { queries.set(query, (queries.get(query) ?? new Set()).add(listener)); },
    removeEventListener: (_: string, listener: () => void) => { queries.get(query)?.delete(listener); }
  }) });
  Object.defineProperty(win, 'devicePixelRatio', { configurable: true, value: 1 });
  try {
    const slot = box(document.createElement('div'), 1100, 100, 800, 900);
    const sent: unknown[] = [];
    const stop = watchBrowserBounds(slot, rect => { sent.push(rect); });
    expect(sent).toHaveLength(1);
    Object.defineProperty(win, 'devicePixelRatio', { configurable: true, value: 1.5 });
    for (const listener of [...queries.get('(resolution: 1dppx)')!]) listener();
    await new Promise(resolve => setTimeout(resolve, 50));
    expect(sent).toEqual([{ x: 1100, y: 100, width: 800, height: 900 }, { x: 1100, y: 100, width: 800, height: 900 }]);
    // Watching the new ratio now, and nothing once stopped.
    expect(queries.get('(resolution: 1dppx)')?.size).toBe(0);
    expect(queries.get('(resolution: 1.5dppx)')?.size).toBe(1);
    stop();
    expect(queries.get('(resolution: 1.5dppx)')?.size).toBe(0);
  } finally {
    for (const [name, descriptor] of kept) {
      if (descriptor) Object.defineProperty(win, name, descriptor);
      else delete (win as unknown as Record<string, unknown>)[name];
    }
  }
});
