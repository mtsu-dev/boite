import { afterEach, expect, test, vi } from 'vitest';
import { mount, unmount } from 'svelte';
import App from '../App.svelte';
import { store } from '../lib/store.svelte';
import { closeTour } from '../lib/onboarding.svelte';
import { addedOnly } from '../lib/composer-size';

/**
 * Where the engine sizes the box itself (`field-sizing: content`), a keystroke
 * reads no layout at all. Elsewhere a keystroke reads the box's height once and
 * writes it only when the text no longer fits or was taken out; text from
 * elsewhere is measured again.
 */

let running: Record<string, unknown> | null = null;

afterEach(() => {
  vi.restoreAllMocks();
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  window.localStorage.clear();
});

async function waitFor(check: () => boolean): Promise<void> {
  for (let attempt = 0; attempt < 4_000; attempt++) {
    if (check()) return;
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  throw new Error('gave up waiting');
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 20));

async function openComposer(): Promise<HTMLTextAreaElement> {
  window.history.replaceState(null, '', '/?fake=1&open=recent');
  const target = document.createElement('div');
  document.body.appendChild(target);
  store.booted = false;
  store.composerStates = {};
  store.openThread = null;
  store.draft = null;
  closeTour();
  running = mount(App, { target });
  await waitFor(() => store.booted && store.openThread !== null);
  await store.open('t-trace');
  const field = () => target.querySelector<HTMLTextAreaElement>('[data-testid=composer-input]');
  await waitFor(() => !store.busy && field() !== null);
  return field()!;
}

test('a box that sizes itself reads no height on a keystroke', async () => {
  const field = await openComposer();
  let measures = 0;
  Object.defineProperty(field, 'scrollHeight', { configurable: true, get: () => { measures += 1; return 40; } });
  await settle();
  for (const text of ['h', 'he', 'hel']) {
    field.focus();
    field.value = text;
    field.dispatchEvent(new Event('input', { bubbles: true }));
    await settle();
  }
  expect(measures).toBe(0);
  expect(field.style.height).toBe('');
});

test('without field-sizing a keystroke measures the composer once, a preview insertion still measures it', async () => {
  const supports = CSS.supports.bind(CSS) as (...args: string[]) => boolean;
  vi.spyOn(CSS, 'supports').mockImplementation(((...args: string[]) => args[0] === 'field-sizing' || args[0] === 'scrollbar-gutter' ? false : supports(...args)) as typeof CSS.supports);
  const field = await openComposer();
  let measures = 0;
  Object.defineProperty(field, 'scrollHeight', { configurable: true, get: () => { measures += 1; return 40; } });
  Object.defineProperty(field, 'clientHeight', { configurable: true, get: () => 40 });
  await settle();

  for (const text of ['h', 'he', 'hel']) {
    measures = 0;
    field.focus();
    field.value = text;
    field.dispatchEvent(new Event('input', { bubbles: true }));
    await settle();
    expect(measures).toBe(1);
  }

  // Without a stable gutter the paint layer over the field stretches with it and leaves out the scrollbar the measure read.
  Object.defineProperty(field, 'offsetWidth', { configurable: true, get: () => 629 });
  Object.defineProperty(field, 'clientWidth', { configurable: true, get: () => 612 });
  field.value = '/loop 2 check';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  expect(document.querySelector<HTMLElement>('[data-testid=composer-highlight]')?.style.right).toBe('17px');

  measures = 0;
  store.addPreviewReference('t-trace', { id: 'grow', url: 'https://example.test', selector: '#save', text: 'Save', bounds: { x: 0, y: 0, width: 80, height: 30 } });
  await waitFor(() => field.value.includes('@Save'));
  await settle();
  expect(measures).toBeGreaterThan(0);
});

test('without field-sizing a key that adds text the box still fits lays out nothing more; a deletion fits the box again', async () => {
  const supports = CSS.supports.bind(CSS) as (...args: string[]) => boolean;
  vi.spyOn(CSS, 'supports').mockImplementation(((...args: string[]) => args[0] === 'field-sizing' ? false : supports(...args)) as typeof CSS.supports);
  const field = await openComposer();
  let tall = 40;
  let height = 40;
  Object.defineProperty(field, 'scrollHeight', { configurable: true, get: () => tall });
  Object.defineProperty(field, 'clientHeight', { configurable: true, get: () => height });
  Object.defineProperty(field, 'offsetHeight', { configurable: true, get: () => height });
  const heights: string[] = [];
  const style = field.style;
  const set = Object.getOwnPropertyDescriptor(CSSStyleDeclaration.prototype, 'height')?.set;
  let shown = '';
  Object.defineProperty(style, 'height', { configurable: true, get: () => shown, set: (value: string) => { heights.push(value); shown = value; set?.call(style, value); } });
  const key = async (text: string) => {
    field.focus();
    field.value = text;
    field.dispatchEvent(new Event('input', { bubbles: true }));
    await settle();
  };
  await key('h');
  heights.length = 0;
  // Fast typing: no `auto` write, which is what laid the whole page out twice per key.
  for (const text of ['he', 'hel', 'hell', 'hello']) await key(text);
  expect(heights).toEqual([]);
  // A new line no longer fits: the box grows.
  tall = 60;
  await key('hello\nw');
  expect(heights).toEqual(['auto', '60px']);
  // At the eight-line cap the box scrolls, with no further height writes.
  heights.length = 0;
  height = 176;
  tall = 400;
  await key('hello\nworld');
  expect(heights).toEqual([]);
  // A deletion can shrink it, so it is measured from scratch.
  heights.length = 0;
  tall = 40;
  await key('hello');
  expect(heights).toEqual(['auto', '40px']);
});

test('only an edit that added characters and removed none counts as growing', () => {
  expect(addedOnly('the quick', 'the quick b')).toBe(true);
  expect(addedOnly('the quick', 'the q!uick')).toBe(true);
  expect(addedOnly('the quick', 'the quick\n')).toBe(true);
  expect(addedOnly('the quick', 'the quic')).toBe(false);
  expect(addedOnly('the quick', 'the brown fox')).toBe(false);
  expect(addedOnly('the quick', 'the quick')).toBe(false);
  expect(addedOnly('', 'a')).toBe(true);
});

test('where both keep a scrollbar\'s room, the paint layer wraps at the field\'s own width and reads no gutter', async () => {
  const supports = CSS.supports.bind(CSS) as (...args: string[]) => boolean;
  vi.spyOn(CSS, 'supports').mockImplementation(((...args: string[]) => args[0] === 'scrollbar-gutter' ? args[1] === 'stable' : supports(...args)) as typeof CSS.supports);
  const field = await openComposer();
  // A gutter read at a stale moment, or rounded to whole pixels, put the painted words a line apart from the caret.
  Object.defineProperty(field, 'offsetWidth', { configurable: true, get: () => 629 });
  Object.defineProperty(field, 'clientWidth', { configurable: true, get: () => 612 });
  field.focus();
  field.value = '/loop 2 check';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  expect(document.querySelector<HTMLElement>('[data-testid=composer-highlight]')?.style.right).toBe('0px');
});
