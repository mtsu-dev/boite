import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { ChatPreviewSize, Message } from '@boite/contracts';
import ChatImage from './ChatImage.svelte';
import { reactive } from '../test/reactive.svelte';
import type { Store } from '../lib/store.svelte';

type ImagePart = Extract<Message['parts'][number], { type: 'image' }>;

const PIXEL = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
/** 3 by 2 pixels: a header whose proportions a square box would not match. */
const WIDE = 'iVBORw0KGgoAAAANSUhEUgAAAAMAAAACCAIAAAASFvFNAAAAC0lEQVR4nGNgwAQAABQAAX3+Hu4AAAAASUVORK5CYII=';

let running: Record<string, unknown> | null = null;
const observer = globalThis.IntersectionObserver;
afterEach(() => {
  if (running) unmount(running);
  running = null;
  globalThis.IntersectionObserver = observer;
  document.body.innerHTML = '';
});

/** An IntersectionObserver that reports what the test says, when it says it, and the frame `onView` lets pass after it. */
function observeBy(): (visible: boolean) => Promise<void> {
  const observers: { callback: IntersectionObserverCallback; nodes: Set<Element> }[] = [];
  globalThis.IntersectionObserver = class {
    nodes = new Set<Element>();
    constructor(callback: IntersectionObserverCallback) { observers.push({ callback, nodes: this.nodes }); }
    observe(node: Element) { this.nodes.add(node); }
    unobserve(node: Element) { this.nodes.delete(node); }
    disconnect() { this.nodes.clear(); }
  } as unknown as typeof IntersectionObserver;
  return async (visible) => {
    for (const { callback, nodes } of observers) {
      callback([...nodes].map(target => ({ target, isIntersecting: visible }) as IntersectionObserverEntry), {} as IntersectionObserver);
    }
    await new Promise(resolve => requestAnimationFrame(resolve));
    flushSync();
  };
}

const COPY = 'data:image/webp;base64,UklGRgAAAABXRUJQ';

test('a deferred picture has its size and its blur before a byte arrives, asks for its light copy only near the screen, and keeps its box when it lands', async () => {
  const show = observeBy();
  const image = reactive<ImagePart>({ type: 'image', mimeType: 'image/png', data: '', alt: 'shot', dataDeferred: true, bytes: 70, width: 1280, height: 720, preview: 'data:image/png;base64,PREVIEW' });
  // The copy leaves the part alone: its original stays on the core until the viewer asks.
  const loadDisplayImage = vi.fn(async () => COPY);
  const loadMessageAttachment = vi.fn();
  const store = { loadDisplayImage, loadMessageAttachment, reportError: vi.fn() } as unknown as Store;
  running = mount(ChatImage, { target: document.body, props: { store, threadId: 't', messageId: 'm', partIndex: 1, image, tile: 88 } });
  flushSync();

  const box = document.querySelector<HTMLElement>('[data-testid=image-box]')!;
  // 88 px high keeping 16:9 is 156 px wide.
  const width = '156px';
  expect(box.style.width).toBe(width);
  expect(box.style.height).toBe('88px');
  expect(document.querySelector('[data-testid=image-preview]')?.getAttribute('src')).toBe('data:image/png;base64,PREVIEW');
  expect(document.querySelector('[data-testid=image-part]')).toBeNull();
  // Far from the screen, nothing is fetched.
  expect(loadDisplayImage).not.toHaveBeenCalled();

  await show(true);
  // 16:9 at 88 px is drawn 156 px wide: the 192 px copy is enough on this 1x screen.
  expect(loadDisplayImage).toHaveBeenCalledWith('t', 'm', 1, 'image/png', 192);
  await vi.waitFor(() => expect(document.querySelector('[data-testid=image-part]')?.getAttribute('src')).toBe(COPY));
  expect(image.dataDeferred).toBe(true);
  expect(loadMessageAttachment).not.toHaveBeenCalled();
  // The blur stays under the picture until it decoded, then goes, and the box never changed.
  expect(box.dataset['state']).toBe('loading');
  document.querySelector('[data-testid=image-part]')!.dispatchEvent(new Event('load'));
  flushSync();
  expect(box.dataset['state']).toBe('shown');
  expect(document.querySelector('[data-testid=image-preview]')).toBeNull();
  expect(box.style.width).toBe(width);
  await show(true);
  expect(loadDisplayImage).toHaveBeenCalledTimes(1);
  // Fetching the original for the viewer keeps the light copy in the timeline.
  image.data = PIXEL;
  delete image.dataDeferred;
  flushSync();
  expect(document.querySelector('[data-testid=image-part]')?.getAttribute('src')).toBe(COPY);
  expect(box.style.width).toBe(width);
});

test('a picture whose fetch failed asks again when it comes back near the screen, and loses the failure once it loads', async () => {
  const show = observeBy();
  const image = reactive<ImagePart>({ type: 'image', mimeType: 'image/png', data: '', alt: null, dataDeferred: true, bytes: 70, width: 1, height: 1 });
  let attempts = 0;
  const loadDisplayImage = vi.fn(async () => {
    attempts += 1;
    if (attempts === 1) throw new Error('the connection dropped');
    return COPY;
  });
  const store = { loadDisplayImage, reportError: vi.fn() } as unknown as Store;
  running = mount(ChatImage, { target: document.body, props: { store, threadId: 't', messageId: 'm', partIndex: 1, image, tile: 88 } });
  flushSync();
  const box = document.querySelector<HTMLElement>('[data-testid=image-box]')!;

  await show(true);
  await vi.waitFor(() => expect(box.dataset['state']).toBe('failed'));
  expect(box.title).not.toBe('');
  // Scrolled away and back: the observer still watches, and the picture asks again.
  await show(false);
  await show(true);
  await vi.waitFor(() => expect(document.querySelector('[data-testid=image-part]')).not.toBeNull());
  expect(loadDisplayImage).toHaveBeenCalledTimes(2);
  await vi.waitFor(() => expect(box.title).toBe(''));
});

test('a thumbnail asks for the smallest copy that stays sharp on the screen', async () => {
  const show = observeBy();
  const ratio = window.devicePixelRatio;
  const asked: ChatPreviewSize[] = [];
  const store = { loadDisplayImage: vi.fn(async (_threadId: string, _messageId: string, _partIndex: number, _mimeType: string, size: ChatPreviewSize) => { asked.push(size); return COPY; }), reportError: vi.fn() } as unknown as Store;
  const mountAt = async (devicePixelRatio: number, width: number, height: number) => {
    Object.defineProperty(window, 'devicePixelRatio', { configurable: true, value: devicePixelRatio });
    const image = reactive<ImagePart>({ type: 'image', mimeType: 'image/png', data: '', alt: null, dataDeferred: true, bytes: 70, width, height });
    if (running) unmount(running);
    running = mount(ChatImage, { target: document.body, props: { store, threadId: 't', messageId: 'm', partIndex: 1, image, tile: 88 } });
    flushSync();
    await show(true);
  };
  try {
    // A 16:9 screenshot needs 313 device pixels on a 2x screen: the 320 px copy.
    await mountAt(2, 1920, 1080);
    // 469 on a 3x phone: the 480 px copy.
    await mountAt(3, 1920, 1080);
    // A panorama covers the box by its height: 88 px tall is 352 px wide, requiring 384 px on a 1x screen.
    await mountAt(1, 4000, 1000);
  } finally {
    Object.defineProperty(window, 'devicePixelRatio', { configurable: true, value: ratio });
  }
  expect(asked).toEqual([320, 480, 384]);
});

test('a picture that came with its bytes reads its size from their header and asks for nothing', () => {
  observeBy();
  const loadMessageAttachment = vi.fn();
  const store = { loadMessageAttachment, reportError: vi.fn() } as unknown as Store;
  const image = reactive<ImagePart>({ type: 'image', mimeType: 'image/png', data: WIDE, alt: null });
  running = mount(ChatImage, { target: document.body, props: { store, threadId: 't', messageId: 'm', partIndex: 0, image, tile: 88 } });
  flushSync();
  const box = document.querySelector<HTMLElement>('[data-testid=image-box]')!;
  expect(box.style.width).toBe('132px');
  expect(document.querySelector('[data-testid=image-part]')?.getAttribute('src')).toBe(`data:image/png;base64,${WIDE}`);
  expect(loadMessageAttachment).not.toHaveBeenCalled();
});

test('a picture that is gone keeps its place and is never asked for', async () => {
  const show = observeBy();
  const loadDisplayImage = vi.fn();
  const store = { loadDisplayImage, reportError: vi.fn() } as unknown as Store;
  const image: ImagePart = { type: 'image', mimeType: 'image/png', data: '', alt: 'shot', gone: true, width: 1280, height: 720 };
  running = mount(ChatImage, { target: document.body, props: { store, threadId: 't', messageId: 'm', partIndex: 1, image, tile: 88 } });
  flushSync();
  await show(true);
  const box = document.querySelector<HTMLElement>('[data-testid=image-box]')!;
  expect([box.style.width, box.dataset.state]).toEqual(['156px', 'gone']);
  expect(document.querySelector('[data-testid=image-skeleton]')).toBeNull();
  expect(loadDisplayImage).not.toHaveBeenCalled();
});
