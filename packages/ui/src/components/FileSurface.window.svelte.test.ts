/*
 * A paired device reading a long file mounts only the lines near its view: a
 * named line far down the file is still brought to the middle, and so is a
 * second one in the same file. jsdom lays nothing out, so each line here is
 * 21 px under a 6 px padding, in an 800 px list that scrolls as a browser's does.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import FileSurface from './FileSurface.svelte';

vi.mock('../lib/panel-tools.svelte', () => ({ panelTools: () => ({ back: null, slot: null, room: 0 }) }));

const LINE = 21, PAD = 6, VIEW = 800;
const scrollTop = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop')!;
let app: ReturnType<typeof mount> | undefined;

beforeEach(() => {
  // A browser tells the list it moved on the next frame.
  Object.defineProperty(Element.prototype, 'scrollTop', {
    configurable: true,
    get(this: Element) { return scrollTop.get!.call(this); },
    set(this: Element, value: number) {
      scrollTop.set!.call(this, Math.max(0, value));
      requestAnimationFrame(() => this.dispatchEvent(new Event('scroll')));
    }
  });
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(VIEW);
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    const list = this.closest<HTMLElement>('[data-testid=file-lines]');
    if (this === list) return new DOMRect(0, 0, 390, VIEW);
    const origin = PAD - (list?.scrollTop ?? 0);
    const line = Number((this.dataset.windowKey ? this.querySelector<HTMLElement>('[data-line]') : this)?.dataset.line ?? 0);
    return line ? new DOMRect(0, origin + (line - 1) * LINE, 390, LINE) : new DOMRect(0, origin, 390, 0);
  });
});

afterEach(async () => {
  if (app) await unmount(app);
  app = undefined;
  Object.defineProperty(Element.prototype, 'scrollTop', scrollTop);
  vi.restoreAllMocks();
  document.body.innerHTML = '';
});

function open(count: number, line?: number) {
  const text = Array.from({ length: count }, (_, index) => `entry ${index + 1}`).join('\n');
  const content = { kind: 'text', path: 'build-manifest.txt', bytes: text.length, modifiedAt: 0, text, language: null, truncated: false };
  const surface = $state({ id: 'file:build-manifest.txt', kind: 'file', path: 'build-manifest.txt', line });
  const props = {
    store: { openThread: { id: 't', cwd: '/work' }, owner: false, readFile: vi.fn(), writeFile: vi.fn() },
    surface,
    panel: { read: async () => ({ ok: true, value: content }), draft: () => null, disk: () => null, outgoing: () => null, document: () => undefined, edited: () => {}, save: vi.fn() }
  } as unknown as NonNullable<Parameters<typeof FileSurface>[1]>;
  app = mount(FileSurface, { target: document.body, props });
  return surface;
}

const list = () => document.querySelector<HTMLElement>('[data-testid=file-lines]')!;
const rows = () => [...document.querySelectorAll<HTMLElement>('[data-testid=file-line]')];
const row = (line: number) => document.querySelector<HTMLElement>(`[data-testid=file-line][data-line="${line}"]`);
/** Where the list sits once the line is in the middle of its view. */
const centered = (line: number) => PAD + (line - 1) * LINE - (VIEW - LINE) / 2;

test('a long file mounts the lines in view, each numbered against the whole file', async () => {
  open(12_000);
  await vi.waitFor(() => expect(row(1)).not.toBeNull());
  expect(list().getAttribute('role')).toBe('list');
  expect(rows().length).toBeLessThan(60);
  expect(row(1)!.getAttribute('aria-posinset')).toBe('1');
  expect(row(1)!.getAttribute('aria-setsize')).toBe('12000');
  expect(row(1)!.querySelector('.line-text')!.textContent).toBe('entry 1');

  list().scrollTop = centered(9000);
  await vi.waitFor(() => expect(row(9000)?.querySelector('.line-text')!.textContent).toBe('entry 9000'));
  expect(row(1)).toBeNull();
  expect(rows().length).toBeLessThan(60);
});

test('a file of 1,000 lines keeps every line mounted', async () => {
  open(1000);
  await vi.waitFor(() => expect(row(1000)).not.toBeNull());
  expect(list().tagName).toBe('OL');
  expect(rows()).toHaveLength(1000);
});

test('a long file opened at its last line, then sent to another, centers each', async () => {
  const surface = open(12_000, 12_000);
  await vi.waitFor(() => expect(list()?.scrollTop).toBe(centered(12_000)));
  expect(row(12_000)!.classList.contains('on')).toBe(true);
  expect(row(12_000)!.querySelector('.line-text')!.textContent).toBe('entry 12000');
  expect(rows().length).toBeLessThan(60);

  surface.line = 6000;
  flushSync();
  await vi.waitFor(() => expect(list().scrollTop).toBe(centered(6000)));
  expect(row(6000)!.classList.contains('on')).toBe(true);
  expect(row(12_000)).toBeNull();
  expect(rows().length).toBeLessThan(60);
});

test('a wrapped line can push the jump target out of the window, then stay half visible on rotation', async () => {
  const observers: Observer[] = [];
  class Observer implements ResizeObserver {
    nodes = new Set<Element>();
    constructor(readonly notify: ResizeObserverCallback) { observers.push(this); }
    observe(node: Element) { this.nodes.add(node); }
    unobserve(node: Element) { this.nodes.delete(node); }
    disconnect() { this.nodes.clear(); }
  }
  vi.spyOn(globalThis, 'ResizeObserver').mockImplementation(Observer);
  let width = 390;
  const wrapped = 8990;
  const height = () => (width === 390 ? 80 : 40) * LINE;
  vi.mocked(HTMLElement.prototype.getBoundingClientRect).mockImplementation(function (this: HTMLElement) {
    if (this === list()) return new DOMRect(0, 0, width, VIEW);
    const line = Number((this.dataset.windowKey ? this.firstElementChild as HTMLElement : this)?.dataset.line ?? 1);
    const above = (line - 1) * LINE + (line > wrapped ? height() - LINE : 0);
    return new DOMRect(0, PAD + above - (list()?.scrollTop ?? 0), width, line === wrapped ? height() : LINE);
  });
  function measure(node: Element) {
    for (const observer of observers) {
      if (observer.nodes.has(node)) observer.notify([{ target: node, contentRect: node.getBoundingClientRect() } as ResizeObserverEntry], observer);
    }
    flushSync();
  }

  const surface = open(12_000);
  await vi.waitFor(() => expect(row(1)).not.toBeNull());
  measure(list());
  surface.line = 9000;
  flushSync();
  list().dispatchEvent(new Event('scroll'));
  flushSync();
  expect(row(9000)).not.toBeNull();
  measure(row(wrapped)!.parentElement!);
  expect(row(9000)).toBeNull();
  await vi.waitFor(() => expect(row(9000)?.getBoundingClientRect().top).toBe((VIEW - LINE) / 2));

  list().dispatchEvent(new Event('wheel'));
  list().scrollTop = PAD + (wrapped - 1) * LINE + height() / 2;
  await vi.waitFor(() => expect(row(wrapped)?.getBoundingClientRect().top).toBe(-height() / 2));
  const previous = row(wrapped);
  width = 780;
  measure(list());
  await new Promise(resolve => requestAnimationFrame(resolve));
  list().dispatchEvent(new Event('scroll'));
  flushSync();
  expect(row(wrapped)).not.toBe(previous);
  measure(row(wrapped)!.parentElement!);
  await vi.waitFor(() => expect(row(wrapped)?.getBoundingClientRect().top).toBe(-height() / 2));
});
