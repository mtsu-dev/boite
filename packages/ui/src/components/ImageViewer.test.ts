import { reactive } from '../test/reactive.svelte';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Message } from '@boite/contracts';
import ImageViewer from './ImageViewer.svelte';
import ContextMenu from './ContextMenu.svelte';
import { contextMenu } from '../lib/context-menu.svelte';
import { setLocaleSetting } from '../lib/i18n.svelte';
import ChatFile from './ChatFile.svelte';
import UserMessage from './UserMessage.svelte';
import type { MediaItem } from '../lib/media-gallery';
import type { Store } from '../lib/store.svelte';
import { chatCovers } from '../lib/keep-screen-on.svelte';

const mounted: Record<string, unknown>[] = [];
const createObjectURL = URL.createObjectURL;
const revokeObjectURL = URL.revokeObjectURL;
const realFetch = globalThis.fetch;

beforeEach(() => {
  let made = 0;
  URL.createObjectURL = () => `blob:attachment-${++made}`;
  URL.revokeObjectURL = () => {};
});

afterEach(() => {
  contextMenu.close();
  for (const one of mounted.splice(0)) unmount(one, { outro: false });
  document.body.innerHTML = '';
  URL.createObjectURL = createObjectURL;
  URL.revokeObjectURL = revokeObjectURL;
  delete (navigator as { share?: unknown }).share;
  delete (navigator as { canShare?: unknown }).canShare;
  globalThis.fetch = realFetch;
});

function query<T extends Element>(selector: string): T {
  const found = document.querySelector<T>(selector);
  if (!found) throw new Error(`${selector} is not on the page`);
  return found;
}

function item(name: string, kind: 'image' | 'video' = 'image', src = `data:image/png;base64,${btoa(name)}`, save?: () => void): MediaItem {
  return { src, name, mimeType: kind === 'image' ? 'image/png' : 'video/mp4', kind, ...(save ? { save } : {}) };
}

function open(items: MediaItem[], index = 0) {
  const onclose = vi.fn();
  mounted.push(mount(ImageViewer, { target: document.body, props: { items, index, onclose } }));
  flushSync();
  return onclose;
}

function pointer(target: Element, type: string, x: number, y: number, pointerId = 1, pointerType = 'touch'): void {
  target.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y, pointerId, pointerType, button: 0 }));
  flushSync();
}

/** A finger from one point to another, in a few moves. */
function drag(target: Element, from: [number, number], to: [number, number], pointerType = 'touch'): void {
  pointer(target, 'pointerdown', ...from, 1, pointerType);
  for (const step of [0.25, 0.5, 1]) pointer(target, 'pointermove', from[0] + (to[0] - from[0]) * step, from[1] + (to[1] - from[1]) * step, 1, pointerType);
  pointer(target, 'pointerup', ...to, 1, pointerType);
}

const zoomLabel = () => query('button[aria-label="Fit image"]').textContent?.trim();
const position = () => query('[data-testid=image-viewer-position]').textContent;

test('a plain wheel zooms the image and the reverse step fits it again', () => {
  open([item('shot.png')]);
  const image = query('[data-testid=image-viewer] img');
  const wheel = (deltaY: number, deltaX = 0) => {
    const event = new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY, deltaX });
    image.dispatchEvent(event);
    flushSync();
    expect(event.defaultPrevented).toBe(true);
  };
  wheel(-100, 0.5);
  expect(zoomLabel()).toBe('125%');
  wheel(100);
  expect(zoomLabel()).toBe('100%');
  wheel(-10000);
  expect(zoomLabel()).toBe('400%');
  query<HTMLButtonElement>('button[aria-label="Fit image"]').click();
  flushSync();
  expect(zoomLabel()).toBe('100%');
});

test('the zoom writes its percent sign as French does', async () => {
  await setLocaleSetting('fr');
  try {
    open([item('shot.png')]);
    expect(query('.fit').textContent?.trim()).toBe('100\u00a0%');
  } finally { await setLocaleSetting('en'); }
});

test('a menu keeps the gallery still, returns focus on Escape and saves the active video', async () => {
  mounted.push(mount(ContextMenu, { target: document.body }));
  const save = vi.fn();
  const close = open([item('a.png'), item('clip.mp4', 'video', 'blob:clip', save)]);
  const key = (key: string) => {
    window.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    flushSync();
  };
  const more = query<HTMLButtonElement>('[data-testid=image-viewer-actions]');
  more.click(); flushSync();
  await vi.waitFor(() => expect(document.activeElement?.getAttribute('data-value')).toBeTruthy());
  key('ArrowRight');
  expect(position()).toBe('1 of 2');
  key('Escape');
  expect(close).not.toHaveBeenCalled();
  expect(document.activeElement).toBe(more);
  key('ArrowRight');
  const menu = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 214, clientY: 165 });
  query('video').dispatchEvent(menu); flushSync();
  expect(menu.defaultPrevented).toBe(true);
  expect(contextMenu.current).toMatchObject({ x: 214, y: 165 });
  expect(document.querySelector('[data-value=copy-image]')).toBeNull();
  query<HTMLButtonElement>('[data-value=download]').click();
  expect(save).toHaveBeenCalledWith('blob:clip');
});

test('the arrows, the keys and the counter walk the gallery, a video plays in place', () => {
  open([item('first.png'), item('second.png'), item('clip.mp4', 'video', 'blob:clip')], 1);
  expect(position()).toBe('2 of 3');
  expect(query<HTMLImageElement>('[data-testid=image-viewer] img').alt).toBe('second.png');
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true })); flushSync();
  expect(position()).toBe('3 of 3');
  const video = query<HTMLVideoElement>('[data-testid=image-viewer] video');
  expect([video.getAttribute('src'), video.controls, video.playsInline]).toEqual(['blob:clip', true, true]);
  query<HTMLButtonElement>('[data-testid=image-viewer-close]').focus();
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }));
  expect(document.activeElement).toBe(video);
  expect(document.querySelector('button[aria-label="Zoom in"]')).toBeNull();
  expect(query<HTMLButtonElement>('[data-testid=image-viewer-next]').disabled).toBe(true);
  query<HTMLButtonElement>('[data-testid=image-viewer-previous]').click(); flushSync();
  query<HTMLButtonElement>('[data-testid=image-viewer-previous]').click(); flushSync();
  expect(position()).toBe('1 of 3');
  expect(query<HTMLButtonElement>('[data-testid=image-viewer-previous]').disabled).toBe(true);
});

test('a finger swipes to the next picture and back, the mouse does not', () => {
  const onclose = open([item('first.png'), item('second.png')]);
  const stage = query('[data-testid=image-viewer-stage]');
  drag(stage, [300, 400], [200, 410]);
  expect(position()).toBe('2 of 2');
  drag(stage, [100, 400], [220, 395]);
  expect(position()).toBe('1 of 2');
  drag(stage, [300, 400], [150, 400], 'mouse');
  expect(position()).toBe('1 of 2');
  // A drag ends on the backdrop with a click: it does not close the viewer.
  query<HTMLButtonElement>('.backdrop').click();
  expect(onclose).not.toHaveBeenCalled();
  query<HTMLButtonElement>('.backdrop').click();
  expect(onclose).toHaveBeenCalledTimes(1);
});

test('dragged down, the viewer closes; dragged up, it stays', () => {
  const onclose = open([item('shot.png')]);
  const stage = query('[data-testid=image-viewer-stage]');
  drag(stage, [200, 300], [205, 220]);
  expect(onclose).not.toHaveBeenCalled();
  drag(stage, [200, 300], [205, 420]);
  expect(onclose).toHaveBeenCalledTimes(1);
});

test('a double tap zooms in and out, a pinch zooms with the fingers', () => {
  open([item('shot.png')]);
  const image = query('[data-testid=image-viewer] img');
  expect(zoomLabel()).toBe('100%');
  for (const at of [0, 1]) { pointer(image, 'pointerdown', 100 + at, 200); pointer(image, 'pointerup', 100 + at, 200); }
  expect(zoomLabel()).toBe('200%');
  for (const at of [0, 1]) { pointer(image, 'pointerdown', 100 + at, 200); pointer(image, 'pointerup', 100 + at, 200); }
  expect(zoomLabel()).toBe('100%');

  pointer(image, 'pointerdown', 150, 300, 1);
  pointer(image, 'pointerdown', 250, 300, 2);
  pointer(image, 'pointermove', 100, 300, 1);
  pointer(image, 'pointermove', 300, 300, 2);
  expect(zoomLabel()).toBe('200%');
  pointer(image, 'pointerup', 100, 300, 1);
  pointer(image, 'pointerup', 300, 300, 2);
  expect(zoomLabel()).toBe('200%');
  window.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true })); flushSync();
  expect(zoomLabel()).toBe('100%');
});

function shareSheet(result: () => Promise<void> = async () => {}) {
  const share = vi.fn(result);
  Object.defineProperty(navigator, 'share', { configurable: true, value: share });
  Object.defineProperty(navigator, 'canShare', { configurable: true, value: (data: { files?: File[] }) => (data.files?.length ?? 0) > 0 });
  return share;
}

test('Share hands an attachment to the system sheet straight from the tap', async () => {
  const share = shareSheet();
  // A text body: Node 20's Response calls stream() on a jsdom Blob, which jsdom lacks.
  globalThis.fetch = vi.fn(async () => new Response('png', { headers: { 'content-type': 'image/png' } }));
  open([item('shot.png')]);
  // Read ahead while the picture shows, so the tap itself opens the sheet.
  await vi.waitFor(() => expect(fetch).toHaveBeenCalledTimes(1));
  await new Promise((resolve) => setTimeout(resolve, 10));
  query<HTMLButtonElement>('[data-testid=image-viewer-share]').click();
  expect(share).toHaveBeenCalledTimes(1);
  const [{ files, title }] = share.mock.calls[0] as unknown as [{ files: File[]; title: string }];
  expect([files[0]!.name, files[0]!.type, title]).toEqual(['shot.png', 'image/png', 'shot.png']);
});

test('a file fetched too late for the tap is kept for the next one, and a dismissed sheet says nothing', async () => {
  const share = shareSheet(async () => { throw new DOMException('no gesture', 'NotAllowedError'); });
  globalThis.fetch = vi.fn(async () => new Response('mp4', { headers: { 'content-type': 'video/mp4' } }));
  open([item('clip', 'video', 'https://core.example/file/clip')]);
  // A remote file is not read ahead: it may be large.
  expect(fetch).not.toHaveBeenCalled();
  query<HTMLButtonElement>('[data-testid=image-viewer-share]').click();
  await vi.waitFor(() => expect(query('[data-testid=image-viewer-notice]').textContent?.trim()).toBe('clip is ready: tap Share again.'));
  expect((share.mock.calls[0] as unknown as [{ files: File[] }])[0].files[0]!.name).toBe('clip.mp4');
  share.mockImplementation(async () => { throw new DOMException('dismissed', 'AbortError'); });
  query<HTMLButtonElement>('[data-testid=image-viewer-share]').click();
  expect(fetch).toHaveBeenCalledTimes(1);
  await vi.waitFor(() => expect(document.querySelector('[data-testid=image-viewer-notice]')).toBeNull());
});

test('without a share sheet the file downloads the way its owner saves it', () => {
  const save = vi.fn();
  open([item('shot.png', 'image', 'blob:shot', save)]);
  expect(document.querySelector('[data-testid=image-viewer-share]')).toBeNull();
  query<HTMLButtonElement>('[data-testid=image-viewer-download]').click();
  expect(save).toHaveBeenCalledTimes(1);
});

test('downloading a ticketed picture asks for a current URL even when the viewer is still open', async () => {
  const load = vi.fn()
    .mockResolvedValueOnce('https://core.example/file/expired')
    .mockResolvedValueOnce('https://core.example/file/current');
  const save = vi.fn();
  open([{ ...item('shot.png'), src: '', load, save }]);
  const download = query<HTMLButtonElement>('[data-testid=image-viewer-download]');
  await vi.waitFor(() => expect(download.disabled).toBe(false));
  expect(query<HTMLImageElement>('[data-testid=image-viewer] img').src).toBe('https://core.example/file/expired');
  download.click();
  await vi.waitFor(() => expect(save).toHaveBeenCalledWith('https://core.example/file/current'));
});

test('the pictures and videos of a thread make one gallery, in reading order', async () => {
  const thread = document.createElement('div');
  thread.dataset.mediaGallery = '';
  document.body.append(thread);
  const parts = [
    { type: 'file' as const, name: 'before.png', mimeType: 'image/png', data: btoa('a') },
    { type: 'file' as const, name: 'notes.zip', mimeType: 'application/zip', data: btoa('b') },
    { type: 'file' as const, name: 'clip.mp4', mimeType: 'video/mp4', data: btoa('c') },
    { type: 'file' as const, name: 'after.png', mimeType: 'image/png', data: btoa('d') }
  ];
  for (const file of parts) {
    const slot = document.createElement('div');
    thread.append(slot);
    mounted.push(mount(ChatFile, { target: slot, props: { file } }));
  }
  flushSync();
  const shots = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=artifact-enlarge]')];
  shots[1]!.click(); flushSync();
  expect(position()).toBe('3 of 3');
  expect(query<HTMLImageElement>('[data-testid=image-viewer] img').alt).toBe('after.png');
  query<HTMLButtonElement>('[data-testid=image-viewer-previous]').click(); flushSync();
  expect(query<HTMLVideoElement>('[data-testid=image-viewer] video').getAttribute('aria-label')).toBe('clip.mp4');
  query<HTMLButtonElement>('[data-testid=image-viewer-close]').click(); flushSync();

  query<HTMLButtonElement>('[data-testid=video-enlarge]').click(); flushSync();
  expect(position()).toBe('2 of 3');
});

test('a picture sent with a prompt opens in the viewer among the others', () => {
  const thread = document.createElement('div');
  thread.dataset.mediaGallery = '';
  document.body.append(thread);
  const message = {
    id: 'm1', threadId: 't1', turnId: 'u1', role: 'user', createdAt: 1_790_000_000_000,
    parts: [
      { type: 'text', text: 'two screens' },
      { type: 'image', mimeType: 'image/png', data: btoa('one'), alt: 'IMG_0001.jpg' },
      { type: 'image', mimeType: 'image/jpeg', data: btoa('two') }
    ]
  } as unknown as Message;
  const store = { providerOf: () => undefined, openThread: null } as unknown as Store;
  mounted.push(mount(UserMessage, { target: thread, props: { store, message, turn: undefined, accepted: false, responded: false } }));
  flushSync();
  const shots = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=image-open]')];
  shots[1]!.click(); flushSync();
  expect(position()).toBe('2 of 2');
  const image = query<HTMLImageElement>('[data-testid=image-viewer] img');
  expect([image.alt, image.getAttribute('src')]).toEqual(['image-2.jpg', `data:image/jpeg;base64,${btoa('two')}`]);
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true })); flushSync();
  expect(query<HTMLImageElement>('[data-testid=image-viewer] img').alt).toBe('IMG_0001.jpg');
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); flushSync();
  expect(document.querySelector('[data-testid=image-viewer]')).toBeNull();
});

test('a deferred picture drawn from its light copy opens its original in the viewer, fetched on the click', async () => {
  const thread = document.createElement('div');
  thread.dataset.mediaGallery = '';
  document.body.append(thread);
  const message = reactive({
    id: 'm2', threadId: 't1', turnId: 'u1', role: 'user', createdAt: 1_790_000_000_000, state: 'complete',
    parts: [{ type: 'image', mimeType: 'image/png', data: '', alt: 'screen.png', dataDeferred: true, bytes: 2_400_000, width: 1920, height: 1080 }]
  } as unknown as Message);
  const part = message.parts[0] as Extract<Message['parts'][number], { type: 'image' }>;
  const original = `data:image/png;base64,${btoa('original')}`;
  const loadMediaAttachment = vi.fn(async () => original);
  const loadDisplayImage = vi.fn(async () => 'data:image/webp;base64,COPY');
  const store = { providerOf: () => undefined, openThread: null, loadMediaAttachment, loadDisplayImage, reportError: vi.fn() } as unknown as Store;
  mounted.push(mount(UserMessage, { target: thread, props: { store, message, turn: undefined, accepted: false, responded: false } }));
  flushSync();

  expect(loadMediaAttachment).not.toHaveBeenCalled();
  query<HTMLButtonElement>('[data-testid=image-open]').click();
  await vi.waitFor(() => expect(document.querySelector('[data-testid=image-viewer] img')?.getAttribute('src')).toBe(original));
  expect(loadMediaAttachment).toHaveBeenCalledWith('t1', 'm2', 0, 'image/png');
  expect(part).toMatchObject({ dataDeferred: true, data: '' });
  expect(query<HTMLImageElement>('[data-testid=image-viewer] img').alt).toBe('screen.png');
});

test('a cancelled deferred file download neither saves empty bytes nor reports an error', async () => {
  const message: Message = {
    id: 'cancelled-file', threadId: 't1', turnId: 'u1', role: 'user', createdAt: 1_790_000_000_000, state: 'complete',
    parts: [{ type: 'file', name: 'notes.txt', mimeType: 'text/plain', data: '', dataDeferred: true, bytes: 12 }]
  };
  const reportError = vi.fn();
  const loadMessageAttachment = vi.fn(async () => null);
  const store = { loadMessageAttachment, reportError } as unknown as Store;
  const download = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
  try {
    mounted.push(mount(UserMessage, { target: document.body, props: { store, message, turn: undefined, accepted: false, responded: false } }));
    flushSync();
    query<HTMLAnchorElement>('[data-testid=file-part]').dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await vi.waitFor(() => expect(loadMessageAttachment).toHaveBeenCalled());
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(download).not.toHaveBeenCalled();
    expect(reportError).not.toHaveBeenCalled();
  } finally { download.mockRestore(); }
});

test('the viewer hides the conversation while it is open, so the screen it kept lit may sleep', () => {
  expect(chatCovers.open).toBe(0);
  open([item('capture.png')]);
  expect(chatCovers.open).toBe(1);
  unmount(mounted.pop()!, { outro: false });
  expect(chatCovers.open).toBe(0);
});

// Enlarge drew a 130 px diagram at its inline size in the middle of an empty screen; a small bitmap still keeps its pixels.
test.each([['image/svg+xml', 368], ['image/png', 130]])('a 130 px %s opens %i px wide on a 400 px screen', (mimeType, width) => {
  const sizes = { clientWidth: 400, clientHeight: 1600 };
  for (const [key, value] of Object.entries(sizes)) Object.defineProperty(HTMLElement.prototype, key, { configurable: true, get: () => value });
  try {
    open([{ src: 'blob:diagram', name: 'Diagram.svg', mimeType, kind: 'image' }]);
    const image = query<HTMLImageElement>('[data-testid=image-viewer] img');
    Object.defineProperty(image, 'naturalWidth', { value: 130 });
    Object.defineProperty(image, 'naturalHeight', { value: 300 });
    image.dispatchEvent(new Event('load'));
    flushSync();
    expect(image.style.width).toBe(`${width}px`);
  } finally {
    // jsdom keeps them on Element: the stand-ins on HTMLElement go, and its zeros read again.
    for (const key of Object.keys(sizes)) delete (HTMLElement.prototype as unknown as Record<string, unknown>)[key];
  }
});

test('Settings opening over the chat, which presses the page itself, closes the viewer', () => {
  const onclose = open([item('a')]);
  pointer(query('[data-testid=image-viewer]'), 'pointerdown', 0, 0);
  expect(onclose).not.toHaveBeenCalled();
  pointer(document.body, 'pointerdown', 0, 0);
  const shown = document.querySelector('[data-testid=image-viewer]');
  shown?.dispatchEvent(new Event('animationend'));
  flushSync();
  expect(onclose).toHaveBeenCalled();
});

test('a viewer that arrives after Settings covered its conversation leaves at once; one opened in Settings stays', () => {
  const layer = document.body.appendChild(document.createElement('div'));
  layer.className = 'settings-layer over';
  expect(open([item('a')])).toHaveBeenCalledOnce();
  const onclose = vi.fn();
  mounted.push(mount(ImageViewer, { target: layer, props: { items: [item('a')], onclose } }));
  flushSync();
  expect(onclose).not.toHaveBeenCalled();
});

test("a video opened from a link takes a player's keys at once, and Space never presses Close", () => {
  const onclose = open([item('clip.mp4', 'video', 'blob:clip')]);
  const video = query<HTMLVideoElement>('[data-testid=image-viewer] video');
  expect(document.activeElement).toBe(query('[data-testid=image-viewer]'));
  let paused = true;
  Object.defineProperties(video, {
    paused: { get: () => paused }, duration: { value: 60 }, currentTime: { value: 20, writable: true },
    play: { value: async () => { paused = false; } }, pause: { value: () => { paused = true; } }
  });
  const press = (key: string, target: Element = document.activeElement!) => {
    const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
    target.dispatchEvent(event);
    flushSync();
    return event.defaultPrevented;
  };
  press(' '); expect(paused).toBe(false);
  press('k'); expect(paused).toBe(true);
  press('ArrowRight'); expect(video.currentTime).toBe(25);
  press('j'); expect(video.currentTime).toBe(15);
  press('l'); press('L'); expect(video.currentTime).toBe(35);
  press('m'); expect(video.muted).toBe(true);
  // On a button, Space stays that button's.
  expect(press(' ', query('[data-testid=image-viewer-close]'))).toBe(false);
  expect(paused).toBe(true);
  expect(onclose).not.toHaveBeenCalled();
});

test('the arrows walk past a video of a gallery, and seek once the video has the focus', () => {
  open([item('clip.mp4', 'video', 'blob:clip'), item('second.png')]);
  const video = query<HTMLVideoElement>('[data-testid=image-viewer] video');
  Object.defineProperties(video, { duration: { value: 60 }, currentTime: { value: 20, writable: true } });
  const right = (target: Element) => { target.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, cancelable: true })); flushSync(); };
  right(video);
  expect([video.currentTime, position()]).toEqual([25, '1 of 2']);
  right(document.activeElement!);
  expect(position()).toBe('2 of 2');
});
