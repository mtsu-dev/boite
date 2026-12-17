import { afterEach, expect, test, vi } from 'vitest';
import { watchBrowserBounds } from './browser-bounds';
import { fitBrowserViewport } from './browser-viewport';
import { containPanel, resizePanel, RESIZE_DIRECTIONS } from './floating-panel';
import { browserPresentation } from './browser-presentation';
import type { BrowserBridge } from './browser-bridge';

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

test('a large test resolution fits entirely, while automatic mode fills its slot', () => {
  const slot = { x: 500, y: 100, width: 480, height: 600 };
  const fitted = fitBrowserViewport(slot, { width: 1920, height: 1080 });
  expect(fitted).toEqual({ scale: .25, rect: { x: 500, y: 265, width: 480, height: 270 } });
  expect(fitBrowserViewport(slot, null).rect).toEqual(slot);
});

test('all eight resize directions anchor the opposite edges at the minimum size and app boundary', () => {
  const bounds = { x: 8, y: 52, width: 1200, height: 700 };
  const start = { x: 200, y: 200, width: 600, height: 400 };
  for (const direction of RESIZE_DIRECTIONS) {
    const west = direction.includes('w'), east = direction.includes('e');
    const north = direction.includes('n'), south = direction.includes('s');
    const small = resizePanel(start, west ? 2000 : -2000, north ? 2000 : -2000, direction, bounds);
    expect(small).toEqual({ x: west ? 440 : 200, y: north ? 360 : 200,
      width: west || east ? 360 : 600, height: north || south ? 240 : 400 });
    const large = resizePanel(start, west ? -2000 : 2000, north ? -2000 : 2000, direction, bounds);
    expect(large.x).toBe(west ? 8 : 200);
    expect(large.y).toBe(north ? 52 : 200);
    expect(large.x + large.width).toBe(east ? 1208 : 800);
    expect(large.y + large.height).toBe(south ? 752 : 600);
  }
});

test('dragging beyond the app and shrinking the app keep the whole popup reachable', () => {
  const bounds = { x: 8, y: 52, width: 1200, height: 700 };
  expect(containPanel({ x: -300, y: 2000, width: 600, height: 400 }, bounds)).toEqual({ x: 8, y: 352, width: 600, height: 400 });
  expect(containPanel({ x: 800, y: 500, width: 600, height: 400 }, { x: 0, y: 44, width: 390, height: 300 })).toEqual({ x: 0, y: 44, width: 390, height: 300 });
});

test('menus park the native page, restore its bounds and reject captures arriving after close or teardown', async () => {
  const pending: ((result: { data: string }) => void)[] = [];
  const protocol = vi.fn(() => new Promise(resolve => pending.push(resolve)));
  const setBounds = vi.fn(), preview = vi.fn();
  const present = browserPresentation({ protocol, setBounds } as unknown as BrowserBridge, 'page', preview);
  const rect = { x: 10, y: 80, width: 600, height: 400 };
  present(rect, false);
  present(rect, true);
  present(rect, true);
  expect(setBounds).toHaveBeenLastCalledWith('page', null);
  expect(protocol).toHaveBeenCalledTimes(1);
  pending.shift()!({ data: 'captured' });
  await Promise.resolve();
  expect(preview).toHaveBeenLastCalledWith('data:image/jpeg;base64,captured');
  present(rect, false);
  expect(setBounds).toHaveBeenLastCalledWith('page', rect);
  expect(preview).toHaveBeenLastCalledWith(null);
  present(rect, true);
  present(rect, false);
  pending.shift()!({ data: 'late' });
  await Promise.resolve();
  expect(preview).toHaveBeenLastCalledWith(null);
  present(rect, true);
  present(null, false);
  pending.shift()!({ data: 'unmounted' });
  await Promise.resolve();
  expect(preview).toHaveBeenLastCalledWith(null);
  expect(setBounds).toHaveBeenLastCalledWith('page', null);
});
