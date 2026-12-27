import type { RemoteBrowserUnchanged } from '@boite/contracts';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import RemoteBrowser from './RemoteBrowser.svelte';

// A core from before `browser.remoteStream`: the view asks it for each frame, as it always did.
const OLD_CORE = ['browser.remoteStream'];
let app: ReturnType<typeof mount> | undefined, client: FakeClient, store: Store;
test.each([-30000, 30000])('remote input uses local frame age despite a server clock offset of %i ms', async offset => {
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client);
  let delivered = false;
  const calls = vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'browser.remoteFrame') {
      if (delivered) return new Promise(() => {}); // No fresh frame while the original ages.
      delivered = true;
      return Promise.resolve({ id: 'skewed', tabId: 'tab', title: 'Desktop', width: 760, height: 900, at: Date.now() + offset, base64: '' });
    }
    if (method === 'browser.remoteInput') return Promise.resolve({ ok: true });
    return original(method as never, params as never);
  }) as typeof client.call);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  const enter = [...document.querySelectorAll<HTMLButtonElement>('.keys button')].find(b => b.textContent === 'Enter')!;
  enter.click(); await settle();
  expect(calls).toHaveBeenCalledWith('browser.remoteInput', { threadId: 't-trace', frameId: 'skewed', input: { kind: 'key', key: 'Enter' } });
  calls.mockClear();
  await vi.advanceTimersByTimeAsync(5001); await settle();
  enter.click(); await settle();
  expect(calls.mock.calls.filter(([method]) => method === 'browser.remoteInput')).toHaveLength(0);
});
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
beforeEach(() => {
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  vi.stubGlobal('createImageBitmap', async () => ({ width: 780, height: 600, close() {} }));
});
afterEach(async () => {
  if (app) await unmount(app); app = undefined;
  store?.detach(); client?.close(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals();
  document.body.innerHTML = ''; localStorage.clear();
});

/** jsdom decodes and paints nothing: the frames handed to the decoder and those drawn are counted instead. */
function canvasStub() {
  const decodes: { blob: Blob; done: (width?: number, height?: number) => void }[] = [], drawn: unknown[] = [];
  vi.stubGlobal('createImageBitmap', (blob: Blob) => new Promise(resolve => { decodes.push({ blob, done: (width = 380, height = 450) => resolve({ width, height, close() {} }) }); }));
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({ drawImage: (bitmap: unknown) => { drawn.push(bitmap); } } as never);
  return { decodes, drawn };
}

test('a frame asked for is drawn only once decoded, and the next is asked for without a fixed pause', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client), requests: number[] = [];
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method !== 'browser.remoteFrame') return original(method as never, params as never);
    requests.push(Date.now());
    return new Promise<unknown>(resolve => setTimeout(() => resolve({ id: `f${requests.length}`, tabId: 'tab', title: 'Desktop', width: 760, height: 900, at: Date.now(), base64: requests.length === 1 ? 'AAAA' : 'BBBB', url: 'https://example.test/' + requests.length }), 400));
  }) as typeof client.call);
  const { decodes, drawn } = canvasStub();
  vi.useFakeTimers();
  try {
    app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
    expect(document.querySelector('[data-testid=remote-browser-frame]')).toBeNull();
    await vi.advanceTimersByTimeAsync(401); await settle();
    expect(decodes).toHaveLength(1);
    expect(drawn).toHaveLength(0);
    decodes[0]!.done(); await settle();
    const canvas = document.querySelector<HTMLCanvasElement>('canvas[data-testid=remote-browser-frame]')!;
    expect(drawn).toHaveLength(1);
    expect([canvas.width, canvas.height]).toEqual([380, 450]);
    // The frame took longer than the frame interval: the next request leaves at once.
    await vi.advanceTimersByTimeAsync(1); await settle();
    expect(requests).toHaveLength(2);
    await vi.advanceTimersByTimeAsync(400); await settle();
    expect(drawn).toHaveLength(1);
    const address = document.querySelector<HTMLInputElement>('[data-testid=remote-browser-address]')!;
    expect(address.value).toBe('https://example.test/1');
    decodes[1]!.done(); await settle();
    expect(drawn).toHaveLength(2);
    expect(address.value).toBe('https://example.test/2');
  } finally { vi.unstubAllGlobals(); }
});

test('visibility changes do not flood the host; leaving the panel stops the stream', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client), requests: number[] = [];
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method !== 'browser.remoteFrame') return original(method as never, params as never);
    requests.push(Date.now());
    return new Promise<unknown>(resolve => setTimeout(() => resolve({ id: 'frame', tabId: 'tab', title: 'Desktop', width: 760, height: 900, at: Date.now(), base64: '' }), 400));
  }) as typeof client.call);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  expect(requests).toHaveLength(1);
  for (let i = 0; i < 5; i++) document.dispatchEvent(new Event('visibilitychange'));
  await vi.advanceTimersByTimeAsync(350); await settle();
  expect(requests).toHaveLength(1);
  await vi.advanceTimersByTimeAsync(750); await settle();
  expect(requests.length).toBeGreaterThan(1);
  expect(requests.every((at, i) => i === 0 || at - requests[i - 1]! >= 250)).toBe(true);
  await unmount(app); app = undefined;
  const beforeClose = requests.length;
  await vi.advanceTimersByTimeAsync(2000); await settle();
  expect(requests).toHaveLength(beforeClose);
});

test('phone resolution waits for a new frame; preview zoom stays local', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
  let width = 800, height = 600;
  const original = client.call.bind(client);
  const calls = vi.spyOn(client, 'call').mockImplementation(((method: string, params: any) => {
    if (method === 'browser.remoteFrame') return Promise.resolve({ id: `${width}`, tabId: 'browser:test', title: 'Desktop', width, height, at: Date.now(), base64: '' });
    if (method === 'browser.remoteInput') { if (params.input.kind === 'viewport') { width = params.input.width; height = params.input.height; } return Promise.resolve({ ok: true }); }
    return original(method as never, params as never);
  }) as typeof client.call);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  const button = (text: string) => [...document.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent?.trim() === text)!;
  document.querySelector<HTMLButtonElement>('[data-testid=remote-browser-display]')!.click(); await settle();
  button('Phone').click(); await settle();
  expect(calls).toHaveBeenCalledWith('browser.remoteInput', { threadId: 't-trace', frameId: '800', input: { kind: 'viewport', width: 393, height: 700 } });
  expect(document.querySelector('[data-testid=remote-browser-frame]')).toBeNull();
  await vi.advanceTimersByTimeAsync(301); await settle();
  expect(document.querySelector('[data-testid=remote-browser-frame]')).not.toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=remote-browser-display]')!.click(); await settle();
  expect(document.querySelector('.display-settings strong')?.textContent).toContain('393 × 700');
  calls.mockClear(); button('150%').click(); await settle();
  expect(document.querySelector('.screen')?.getAttribute('style')).toContain('589.5px');
  expect(calls).not.toHaveBeenCalled();
});

test('Display says which page sizes it accepts and marks a size out of range', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: any) => {
    if (method === 'browser.remoteFrame') return Promise.resolve({ id: 'f', tabId: 'browser:test', title: 'Desktop', width: 800, height: 600, at: Date.now(), base64: '' });
    if (method === 'browser.remoteInput') return Promise.resolve({ ok: true });
    return original(method as never, params as never);
  }) as typeof client.call);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=remote-browser-display]')!.click(); await settle();
  const range = document.querySelector('[data-testid=remote-browser-size-range]')!;
  const width = document.querySelector<HTMLInputElement>('[data-testid=remote-browser-width]')!;
  expect(range.textContent).toBe('Width and height: 240 to 3840 pixels.');
  expect(range.classList.contains('invalid')).toBe(false);
  expect(width.getAttribute('aria-describedby')).toBe(range.id);
  for (const value of ['0', '-500', '99999']) {
    width.value = value; width.dispatchEvent(new Event('input', { bubbles: true })); await settle();
    expect(range.classList.contains('invalid')).toBe(true);
    expect(width.getAttribute('aria-invalid')).toBe('true');
  }
  width.value = '1024'; width.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  expect(range.classList.contains('invalid')).toBe(false);
  expect(width.getAttribute('aria-invalid')).toBe('false');
});

const frameAt = (id: string, extra: Record<string, unknown> = {}) => ({ id, tabId: 'browser:test', title: 'Desktop', width: 780, height: 600, at: Date.now(), base64: id === 'same' ? 'AAAA' : btoa(id), url: 'https://example.test/', ...extra });

test('the watched tab reaches every frame request; a refused frame says why, backs off and recovers', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client);
  let open = false;
  const calls = vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'browser.remoteFrame') return open ? Promise.resolve(frameAt('f1')) : Promise.reject(new Error('that browser tab is closed'));
    return original(method as never, params as never);
  }) as typeof client.call);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace', tabId: 'browser:test' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  expect(document.querySelector('[data-testid=remote-browser-error]')?.textContent).toContain('that browser tab is closed');
  // Failing frames back off instead of flooding.
  await vi.advanceTimersByTimeAsync(5000); await settle();
  const frames = () => calls.mock.calls.filter(([method]) => method === 'browser.remoteFrame');
  expect(frames().length).toBeLessThan(6);
  expect(calls.mock.calls.every(([method]) => method === 'browser.remoteFrame' || !String(method).startsWith('browser.'))).toBe(true);
  open = true;
  await vi.advanceTimersByTimeAsync(9000); await settle();
  expect(document.querySelector('[data-testid=remote-browser-frame]')).not.toBeNull();
  expect(document.querySelector('[data-testid=remote-browser-error]')).toBeNull();
  expect(document.querySelector<HTMLInputElement>('[data-testid=remote-browser-address]')!.value).toBe('https://example.test/');
  expect(frames().every(([, params]) => (params as { tabId?: string }).tabId === 'browser:test')).toBe(true);
});

test('a click that focuses the address bar keeps the whole address selected, so typing replaces it', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'browser.remoteFrame') return Promise.resolve(frameAt('f1', { url: 'https://example.test/3' }));
    return original(method as never, params as never);
  }) as typeof client.call);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  const address = document.querySelector<HTMLInputElement>('[data-testid=remote-browser-address]')!;
  expect(address.value).toBe('https://example.test/3');
  // A press focuses the bar; the engine then puts the caret where the button comes up, mid-address.
  address.dispatchEvent(new PointerEvent('pointerdown', { button: 0, bubbles: true }));
  address.focus(); address.setSelectionRange(10, 10);
  const up = new MouseEvent('mouseup', { button: 0, bubbles: true, cancelable: true });
  address.dispatchEvent(up);
  expect(up.defaultPrevented).toBe(true);
  expect([address.selectionStart, address.selectionEnd]).toEqual([0, address.value.length]);
  // A click in a bar already focused places the caret as usual.
  address.dispatchEvent(new PointerEvent('pointerdown', { button: 0, bubbles: true }));
  address.setSelectionRange(4, 4);
  const again = new MouseEvent('mouseup', { button: 0, bubbles: true, cancelable: true });
  address.dispatchEvent(again);
  expect(again.defaultPrevented).toBe(false);
  expect([address.selectionStart, address.selectionEnd]).toEqual([4, 4]);
});

test('the address bar, Return and erase on an empty field reach the page', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client), inputs: unknown[] = [];
  let n = 0, url = 'https://example.test/';
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: any) => {
    if (method === 'browser.remoteFrame') return Promise.resolve(frameAt(`f${++n}`, { url }));
    if (method === 'browser.remoteInput') { inputs.push(params.input); return Promise.resolve({ ok: true }); }
    return original(method as never, params as never);
  }) as typeof client.call);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  const address = document.querySelector<HTMLInputElement>('[data-testid=remote-browser-address]')!;
  // An https page carries the lock.
  expect(document.querySelector('.omnibox.secure')).not.toBeNull();
  address.value = 'example.org/docs'; address.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  document.querySelector<HTMLFormElement>('[data-testid=remote-browser-nav]')!.requestSubmit(); await settle();
  expect(inputs).toEqual([{ kind: 'navigate', url: 'https://example.org/docs' }]);
  // The page is on its way until the next frame: a loading bar, not a faded page.
  expect(document.querySelector('.loading')).not.toBeNull();
  await vi.advanceTimersByTimeAsync(400); await settle();
  expect(document.querySelector('.loading')).toBeNull();
  // Plain http, or an https without its slashes, has no lock.
  for (const next of ['http://example.test/', 'https:example.test']) {
    url = next; await vi.advanceTimersByTimeAsync(400); await settle();
    expect(document.querySelector('.omnibox.secure')).toBeNull();
  }
  url = 'https://example.test/'; await vi.advanceTimersByTimeAsync(400); await settle();
  for (const label of ['Back', 'Forward', 'Reload']) {
    document.querySelector<HTMLButtonElement>(`[data-testid=remote-browser-nav] button[aria-label=${label}]`)!.click(); await settle();
    await vi.advanceTimersByTimeAsync(400); await settle();
  }
  expect(inputs.slice(1)).toEqual([{ kind: 'history', direction: 'back' }, { kind: 'history', direction: 'forward' }, { kind: 'reload' }]);
  inputs.length = 0;
  const field = document.querySelector<HTMLInputElement>('[data-testid=remote-browser-text]')!;
  field.value = 'hello'; field.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); await settle();
  expect(inputs).toEqual([{ kind: 'text', text: 'hello' }, { kind: 'key', key: 'Enter' }]);
  expect(field.value).toBe('');
  await vi.advanceTimersByTimeAsync(400); await settle();
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Backspace', bubbles: true, cancelable: true })); await settle();
  expect(inputs.at(-1)).toEqual({ kind: 'key', key: 'Backspace' });
});

test('a drag scrolls continuously from where the finger started; a short touch taps', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client), inputs: any[] = [];
  let n = 0;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: any) => {
    if (method === 'browser.remoteFrame') return Promise.resolve(frameAt(`f${++n}`));
    if (method === 'browser.remoteInput') { inputs.push(params.input); return Promise.resolve({ ok: true }); }
    return original(method as never, params as never);
  }) as typeof client.call);
  Object.defineProperty(Element.prototype, 'setPointerCapture', { configurable: true, value: () => {} });
  vi.spyOn(HTMLCanvasElement.prototype, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, width: 390, height: 300, right: 390, bottom: 300, x: 0, y: 0, toJSON() {} } as DOMRect);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  const screen = document.querySelector<HTMLButtonElement>('.screen')!;
  const pointer = (type: string, x: number, y: number) => screen.dispatchEvent(new MouseEvent(type, { clientX: x, clientY: y, button: 0, bubbles: true }));
  pointer('pointerdown', 97.5, 200); await settle();
  pointer('pointermove', 97.5, 195); await settle();
  expect(inputs).toHaveLength(0);
  pointer('pointermove', 97.5, 150); await settle();
  pointer('pointermove', 97.5, 120); await settle();
  pointer('pointerup', 97.5, 100); await settle();
  // Each move is sent as it comes, aimed where the finger started; together they cover the drag.
  expect(inputs.length).toBeGreaterThan(1);
  expect(inputs.every(i => i.kind === 'scroll' && i.x === 0 && i.at.x === 0.25 && i.at.y === 200 / 300)).toBe(true);
  expect(inputs.reduce((sum, i) => sum + i.y, 0)).toBe(200);
  await vi.advanceTimersByTimeAsync(400); await settle();
  inputs.length = 0;
  pointer('pointerdown', 195, 150); await settle();
  pointer('pointerup', 197, 151); await settle();
  expect(inputs).toEqual([{ kind: 'tap', x: 197 / 390, y: 151 / 300, width: 780, height: 600 }]);
});

test('a mouse reaches the page as it moves: hover, a press past the click threshold, the held path and the release, each on the frame shown then', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client), inputs: any[] = [];
  let n = 0, release: (() => void) | undefined;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: any) => {
    if (method === 'browser.remoteFrame') return Promise.resolve(frameAt(`f${++n}`));
    if (method === 'browser.remoteInput') {
      inputs.push({ ...params.input, frameId: params.frameId });
      // The press stays in flight while the mouse keeps moving.
      return params.input.action === 'down' ? new Promise<unknown>(resolve => { release = () => resolve({ ok: true }); }) : Promise.resolve({ ok: true });
    }
    return original(method as never, params as never);
  }) as typeof client.call);
  Object.defineProperty(Element.prototype, 'setPointerCapture', { configurable: true, value: () => {} });
  vi.spyOn(HTMLCanvasElement.prototype, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, width: 390, height: 300, right: 390, bottom: 300, x: 0, y: 0, toJSON() {} } as DOMRect);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  const screen = document.querySelector<HTMLButtonElement>('.screen')!;
  const mouse = (type: string, x: number, y: number) => { const event = new MouseEvent(type, { clientX: x, clientY: y, button: 0, bubbles: true }); Object.defineProperty(event, 'pointerType', { value: 'mouse' }); screen.dispatchEvent(event); };
  const at = (x: number, y: number) => ({ x: x / 390, y: y / 300, width: 780, height: 600 });
  mouse('pointermove', 39, 30); await settle();
  expect(inputs).toEqual([{ kind: 'pointer', action: 'move', ...at(39, 30), buttons: 0, frameId: 'f1' }]);
  inputs.length = 0;
  mouse('pointerdown', 100, 150); await settle();
  mouse('pointermove', 104, 150); await settle();
  expect(inputs).toHaveLength(0);
  mouse('pointermove', 120, 150); await settle();
  // Moves made while the press is in flight leave as one, at the latest point.
  mouse('pointermove', 150, 152); mouse('pointermove', 200, 155); await settle();
  // A newer frame came in during the hold: the rest is aimed at it, not at the frame of the press.
  await vi.advanceTimersByTimeAsync(400); await settle();
  release!(); await settle();
  mouse('pointerup', 260, 160); await settle();
  expect(inputs.map(({ frameId: _, ...input }) => input)).toEqual([
    { kind: 'pointer', action: 'down', ...at(100, 150) },
    { kind: 'pointer', action: 'move', ...at(200, 155), buttons: 1 },
    { kind: 'pointer', action: 'up', ...at(260, 160) },
  ]);
  expect(inputs[0].frameId).toBe('f1');
  expect(inputs.at(-1).frameId).not.toBe('f1');
  // A plain click is still a tap, with its double click and its lists.
  inputs.length = 0;
  mouse('pointerdown', 195, 150); mouse('pointerup', 196, 151); await settle();
  expect(inputs.map(({ frameId: _, ...input }) => input)).toEqual([{ kind: 'tap', ...at(196, 151) }]);
});

test('a held mouse is let go on the page when the view fails mid-drag, and when the view closes', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client), inputs: any[] = [];
  let n = 0, failing = false;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: any) => {
    if (method === 'browser.remoteFrame') return failing ? Promise.reject(new Error('Page.captureScreenshot timed out')) : Promise.resolve(frameAt(`f${++n}`));
    if (method === 'browser.remoteInput') { inputs.push({ ...params.input, frameId: params.frameId }); return Promise.resolve({ ok: true }); }
    return original(method as never, params as never);
  }) as typeof client.call);
  Object.defineProperty(Element.prototype, 'setPointerCapture', { configurable: true, value: () => {} });
  vi.spyOn(HTMLCanvasElement.prototype, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, width: 390, height: 300, right: 390, bottom: 300, x: 0, y: 0, toJSON() {} } as DOMRect);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  const screen = () => document.querySelector<HTMLButtonElement>('.screen')!;
  const mouse = (type: string, x: number, y: number, target: EventTarget = screen()) => { const event = new MouseEvent(type, { clientX: x, clientY: y, button: 0, bubbles: true }); Object.defineProperty(event, 'pointerType', { value: 'mouse' }); target.dispatchEvent(event); };
  const at = (x: number, y: number) => ({ x: x / 390, y: y / 300, width: 780, height: 600 });
  const sent = () => inputs.map(({ frameId: _, ...input }) => input);
  mouse('pointerdown', 100, 150); mouse('pointermove', 140, 150); await settle();
  failing = true;
  await vi.advanceTimersByTimeAsync(2000); await settle();
  expect(screen().disabled).toBe(true);
  // A browser sends no pointer event to a disabled button: the release reaches only the window.
  mouse('pointerup', 160, 150, window); await settle();
  expect(sent()).toEqual([
    { kind: 'pointer', action: 'down', ...at(100, 150) },
    { kind: 'pointer', action: 'move', ...at(140, 150), buttons: 1 },
    { kind: 'pointer', action: 'up', ...at(160, 150) },
  ]);
  failing = false; inputs.length = 0;
  await vi.advanceTimersByTimeAsync(2000); await settle();
  expect(screen().disabled).toBe(false);
  mouse('pointerdown', 100, 150); mouse('pointermove', 140, 150); await settle();
  unmount(app); app = undefined; await settle();
  expect(sent().at(-1)).toEqual({ kind: 'pointer', action: 'up', ...at(140, 150) });
});

test('a tap on a <select> draws its list here, since Chrome draws its own on the agent’s machine, and a pick goes back as choose', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client), inputs: any[] = [];
  const picker = { selected: 1, rect: { x: 0.1, y: 0.2, width: 0.3, height: 0.05 }, options: [{ label: '1' }, { label: '20' }, { label: '21', disabled: true }, { label: '22', hidden: true }, { label: 'Thirty', group: 'Late' }] };
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: any) => {
    if (method === 'browser.remoteFrame') return Promise.resolve(frameAt('f'));
    if (method === 'browser.remoteInput') { inputs.push(params.input); return Promise.resolve(params.input.kind === 'tap' ? { ok: true, picker } : { ok: true }); }
    return original(method as never, params as never);
  }) as typeof client.call);
  Object.defineProperty(Element.prototype, 'setPointerCapture', { configurable: true, value: () => {} });
  vi.spyOn(HTMLCanvasElement.prototype, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, width: 390, height: 300, right: 390, bottom: 300, x: 0, y: 0, toJSON() {} } as DOMRect);
  vi.spyOn(HTMLDivElement.prototype, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, width: 390, height: 300, right: 390, bottom: 300, x: 0, y: 0, toJSON() {} } as DOMRect);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  const screen = document.querySelector<HTMLButtonElement>('.screen')!;
  const tap = (x: number, y: number) => { for (const type of ['pointerdown', 'pointerup']) screen.dispatchEvent(new MouseEvent(type, { clientX: x, clientY: y, button: 0, bubbles: true })); };
  tap(80, 67); await settle();
  const list = document.querySelector<HTMLElement>('[data-testid=remote-browser-picker]')!;
  // Under its field: 0.25 of 300 px, plus the gap.
  expect([list.style.left, list.style.top, list.style.width]).toEqual(['39px', '77px', '160px']);
  const rows = [...list.querySelectorAll<HTMLButtonElement>('[role=option]')];
  expect(rows.map(row => [row.textContent, row.getAttribute('aria-selected'), row.disabled])).toEqual([['1', 'false', false], ['20', 'true', false], ['21', 'false', true], ['Thirty', 'false', false]]);
  expect(list.querySelector('.group')!.textContent).toBe('Late');
  rows[3]!.click(); await settle();
  expect(inputs).toEqual([{ kind: 'tap', x: 80 / 390, y: 67 / 300, width: 780, height: 600 }, { kind: 'choose', x: 80 / 390, y: 67 / 300, width: 780, height: 600, index: 4, label: 'Thirty' }]);
  expect(document.querySelector('[data-testid=remote-browser-picker]')).toBeNull();
  // A tap elsewhere on the page closes an open list without choosing.
  tap(80, 67); await settle();
  expect(document.querySelector('[data-testid=remote-browser-picker]')).not.toBeNull();
  screen.dispatchEvent(new MouseEvent('pointerdown', { clientX: 300, clientY: 250, button: 0, bubbles: true })); await settle();
  expect(document.querySelector('[data-testid=remote-browser-picker]')).toBeNull();
  expect(inputs.filter(input => input.kind === 'choose')).toHaveLength(1);
});

test('a still page is polled slowly, and a phone back from the background resumes at once', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client), requests: number[] = [];
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'browser.remoteFrame') { requests.push(Date.now()); return Promise.resolve(frameAt('same')); }
    return original(method as never, params as never);
  }) as typeof client.call);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  await vi.advanceTimersByTimeAsync(6000); await settle();
  const idle = requests.length;
  expect(idle).toBeLessThan(12);
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
  document.dispatchEvent(new Event('visibilitychange'));
  await vi.advanceTimersByTimeAsync(5000); await settle();
  expect(requests).toHaveLength(idle);
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  window.dispatchEvent(new Event('pageshow'));
  await vi.advanceTimersByTimeAsync(1); await settle();
  expect(requests).toHaveLength(idle + 1);
});

test('a frame the core reports unchanged stays shown and usable, and its wait is not counted as a slow link', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client), asked: Record<string, unknown>[] = [];
  const calls = vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'browser.remoteFrame') {
      asked.push(params as Record<string, unknown>);
      if (asked.length === 1) return Promise.resolve({ id: 'held', tabId: 'tab', title: 'Desktop', width: 760, height: 900, at: Date.now(), base64: '' });
      // The core holds each request a second waiting for the page, then says it did not change.
      return new Promise<RemoteBrowserUnchanged>(resolve => setTimeout(() => resolve({ unchanged: true, id: 'held', tabId: 'tab', at: Date.now(), waitedMs: 1000 }), 1000));
    }
    if (method === 'browser.remoteInput') return Promise.resolve({ ok: true });
    return original(method as never, params as never);
  }) as typeof client.call);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  await vi.advanceTimersByTimeAsync(8000); await settle();
  expect(asked.length).toBeGreaterThan(3);
  expect(asked.slice(1).every(params => params.after === 'held' && params.quality === undefined)).toBe(true);
  // Eight seconds after the frame arrived, it is still the page: a key aimed at it leaves.
  const enter = [...document.querySelectorAll<HTMLButtonElement>('.keys button')].find(b => b.textContent === 'Enter')!;
  enter.click(); await settle();
  expect(calls).toHaveBeenCalledWith('browser.remoteInput', { threadId: 't-trace', frameId: 'held', input: { kind: 'key', key: 'Enter' } });
});

test('a computer drives the page itself: keys in order, the wheel, a paste and a copy, with no text field below', async () => {
  vi.stubGlobal('matchMedia', (query: string) => ({ matches: query.startsWith('not all'), addEventListener() {}, removeEventListener() {} }));
  const writeText = vi.fn(async () => {});
  vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { clipboard: { writeText } }));
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client), inputs: unknown[] = [];
  let release: (() => void) | undefined, tooLong = false;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: { input?: unknown }) => {
    if (method === 'browser.remoteFrame') return Promise.resolve({ id: 'frame', tabId: 'tab', title: 'Desktop', width: 760, height: 900, at: Date.now(), base64: 'AAAA' });
    if (method === 'browser.remoteSelection') return Promise.resolve({ text: 'picked words', truncated: tooLong });
    if (method !== 'browser.remoteInput') return original(method as never, params as never);
    inputs.push(structuredClone(params.input));
    // The first request stays in flight while the next keys are typed.
    return inputs.length === 1 ? new Promise<unknown>(resolve => { release = () => resolve({ ok: true }); }) : Promise.resolve({ ok: true });
  }) as typeof client.call);
  try {
    app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
    await new Promise(resolve => setTimeout(resolve, 20)); await settle();
    expect(document.querySelector('[data-testid=remote-browser-text]')).toBeNull();
    // The help is the page's tooltip: nothing sits under a computer's page.
    expect(document.querySelector('[data-testid=remote-browser-note]')).toBeNull();
    expect(document.querySelector('[data-testid=remote-browser-frame]')!.closest<HTMLElement>('.screen-area')!.title).toContain('Click the page');
    const key = (name: string, more: KeyboardEventInit = {}) => { const event = new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...more }); document.body.dispatchEvent(event); return event.defaultPrevented; };
    // Until the page is clicked the keyboard is the app's.
    expect(key('h')).toBe(false);
    const screen = document.querySelector<HTMLElement>('[data-testid=remote-browser-frame]')!.parentElement!;
    screen.dispatchEvent(new PointerEvent('pointerdown', { button: 0, bubbles: true }));
    expect(key('h')).toBe(true);
    for (const name of ['i', ' ', 'Enter']) expect(key(name)).toBe(true);
    expect(key('ArrowLeft', { shiftKey: true })).toBe(true);
    expect(key('a', { ctrlKey: true })).toBe(true);
    // Copy, paste and the app's own chords are not keys of the page.
    expect(key('c', { ctrlKey: true })).toBe(false);
    expect(key('k', { ctrlKey: true })).toBe(false);
    expect(key('F5')).toBe(false);
    await settle();
    expect(inputs).toEqual([{ kind: 'press', keys: ['h'] }]);
    release!(); await settle();
    expect(inputs.slice(1)).toEqual([{ kind: 'press', keys: ['i', 'Space', 'Enter', 'Shift+ArrowLeft'] }, { kind: 'select-all' }]);

    const clip = (type: string) => { const event = new Event(type, { bubbles: true, cancelable: true }); Object.assign(event, { clipboardData: { getData: () => 'from the PC' } }); document.body.dispatchEvent(event); return event.defaultPrevented; };
    expect(clip('paste')).toBe(true); await settle();
    expect(inputs.at(-1)).toEqual({ kind: 'text', text: 'from the PC' });
    expect(clip('copy')).toBe(true); await settle();
    expect(writeText).toHaveBeenCalledWith('picked words');
    expect(clip('cut')).toBe(true); await settle();
    expect(inputs.at(-1)).toEqual({ kind: 'press', keys: ['Backspace'] });

    // Only the start of a long selection was copied: a cut of it erases nothing, and says so.
    tooLong = true;
    const kept = inputs.length;
    expect(clip('cut')).toBe(true); await settle();
    expect(writeText).toHaveBeenCalledTimes(3);
    expect(inputs).toHaveLength(kept);
    expect(document.querySelector('[data-testid=remote-browser-note]')?.textContent).toContain('nothing was removed');

    const wheel = new WheelEvent('wheel', { deltaY: 120, bubbles: true, cancelable: true });
    screen.dispatchEvent(wheel); await settle();
    expect(wheel.defaultPrevented).toBe(true);
    expect(inputs.at(-1)).toEqual({ kind: 'scroll', x: 0, y: 120 });

    // A ring says the page has the keyboard; Escape twice gives it back, the first one still reaching the page.
    const area = screen.closest('.screen-area')!;
    await settle();
    expect(area.classList.contains('page-keys')).toBe(true);
    const before = inputs.length;
    expect(key('Escape')).toBe(true);
    expect(key('Escape')).toBe(true);
    await settle();
    expect(inputs.slice(before)).toEqual([{ kind: 'press', keys: ['Escape'] }]);
    expect(area.classList.contains('page-keys')).toBe(false);
    expect(key('h')).toBe(false);
    screen.dispatchEvent(new PointerEvent('pointerdown', { button: 0, bubbles: true }));
    await settle();
    expect(area.classList.contains('page-keys')).toBe(true);

    // The address bar takes the keyboard and the clipboard back.
    const address = document.querySelector<HTMLInputElement>('[data-testid=remote-browser-address]')!, sent = inputs.length;
    address.dispatchEvent(new PointerEvent('pointerdown', { button: 0, bubbles: true }));
    expect(key('h')).toBe(false);
    expect(clip('paste')).toBe(false);
    expect(inputs).toHaveLength(sent);
  } finally { vi.unstubAllGlobals(); }
});

test('a phone keeps the text field and gets a copy button for the page selection', async () => {
  const writeText = vi.fn(async () => {});
  vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { clipboard: { writeText } }));
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client);
  let picked = '';
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'browser.remoteFrame') return Promise.resolve({ id: 'frame', tabId: 'tab', title: 'Phone', width: 393, height: 700, at: Date.now(), base64: 'AAAA' });
    if (method === 'browser.remoteSelection') return Promise.resolve({ text: picked, truncated: false });
    return original(method as never, params as never);
  }) as typeof client.call);
  try {
    app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
    await new Promise(resolve => setTimeout(resolve, 20)); await settle();
    expect(document.querySelector('[data-testid=remote-browser-text]')).not.toBeNull();
    const copy = document.querySelector<HTMLButtonElement>('[data-testid=remote-browser-copy]')!;
    copy.click(); await settle();
    expect(writeText).not.toHaveBeenCalled();
    expect(document.querySelector('[data-testid=remote-browser-note]')!.textContent).toContain('Nothing is selected');
    picked = 'a word'; copy.click(); await settle();
    expect(writeText).toHaveBeenCalledWith('a word');
    expect(document.querySelector('[data-testid=remote-browser-note]')!.textContent).toContain('Copied');
  } finally { vi.unstubAllGlobals(); }
});

test('the page keeps the agent’s size until the viewer asks explicitly to resize', async () => {
  for (const [name, value] of [['clientWidth', 700], ['clientHeight', 500]] as const) {
    vi.spyOn(HTMLElement.prototype, name, 'get').mockImplementation(function (this: HTMLElement) { return this.classList.contains('screen-area') ? value : 0; });
  }
  // A core from before `sizing` says nothing of who sized the page: the view leaves it as it is (RemoteBrowser.fit.test.ts covers a newer one).
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
  // The agent's own size: a phone preset it applied.
  const width = 393, height = 852;
  const original = client.call.bind(client);
  const calls = vi.spyOn(client, 'call').mockImplementation(((method: string, params: any) => {
    if (method === 'browser.remoteFrame') return Promise.resolve({ id: `f${Date.now()}`, tabId: 'browser:test', title: 'Phone', width, height, at: Date.now(), base64: '' });
    if (method === 'browser.remoteInput') return Promise.resolve({ ok: true });
    return original(method as never, params as never);
  }) as typeof client.call);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(400); await settle();
  const viewports = () => calls.mock.calls.filter(([method, params]) => method === 'browser.remoteInput' && (params as any).input.kind === 'viewport');
  // Showing a page keeps the agent’s size.
  expect(viewports()).toHaveLength(0);
  document.querySelector<HTMLButtonElement>('[data-testid=remote-browser-display]')!.click(); await settle();
  document.querySelector<HTMLButtonElement>('.display-settings .options button')!.click(); await settle();
  expect(viewports().map(([, params]) => (params as any).input)).toEqual([{ kind: 'viewport', width: 700, height: 500, fit: true }]);
  // The agent sets its phone size again; keys in this view do not undo it.
  const enter = [...document.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === 'Enter');
  for (let i = 0; i < 3; i++) {
    if (enter) enter.click(); else document.querySelector<HTMLButtonElement>('[data-testid=remote-browser-reload]')?.click();
    await settle(); await vi.advanceTimersByTimeAsync(400); await settle();
  }
  expect(viewports()).toHaveLength(1);
});

/** A conversation whose agent has a tab open, on a core that pushes frames. */
async function streamed(): Promise<string> {
  client = new FakeClient({ delayMs: 0 }); store = new Store(); store.attach(client); await store.connect();
  await client.call('threads.subscribe', { threadId: 't-trace' });
  return (await client.call('browser.command', { threadId: 't-trace', action: { kind: 'open', url: 'https://example.com/docs' } })).tabId!;
}

test('a core that pushes frames is asked for a stream once: its frames are acknowledged, painted newest first, and input names the page shown however long it rests', async () => {
  const tabId = await streamed();
  const calls = vi.spyOn(client, 'call'), opened = vi.spyOn(client, 'frames');
  const { decodes, drawn } = canvasStub();
  vi.useFakeTimers();
  try {
    app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace', tabId } }); await settle();
    await vi.advanceTimersByTimeAsync(60); await settle();
    expect(calls.mock.calls.filter(([method]) => method === 'browser.remoteStream')).toEqual([['browser.remoteStream', { threadId: 't-trace', tabId }]]);
    expect(calls.mock.calls.some(([method]) => method === 'browser.remoteFrame')).toBe(false);
    expect(opened).toHaveBeenCalledTimes(1);
    expect(document.querySelector('canvas[data-testid=remote-browser-frame]')).toBeNull();
    expect(decodes).toHaveLength(1);
    // Two more frames arrive while the first decodes: only the newest is decoded after it.
    opened.mock.results[0]!.value.onmessage(new ArrayBuffer(1));
    opened.mock.results[0]!.value.onmessage(new ArrayBuffer(2));
    expect(decodes).toHaveLength(1);
    decodes[0]!.done(); await settle();
    expect(drawn).toHaveLength(1);
    expect(decodes).toHaveLength(2);
    decodes[1]!.done(); await settle();
    expect(drawn).toHaveLength(2);
    // A page at rest sends nothing, and the page shown is still the page: input lands long after the last frame.
    calls.mockClear();
    await vi.advanceTimersByTimeAsync(20_000); await settle();
    const enter = [...document.querySelectorAll<HTMLButtonElement>('.keys button')].find(b => b.textContent === 'Enter')!;
    enter.click(); await settle();
    expect(calls.mock.calls.filter(([method]) => method === 'browser.remoteInput')).toHaveLength(1);
    expect(calls.mock.calls.some(([method]) => method === 'browser.remoteStream' || method === 'browser.remoteFrame')).toBe(false);
    expect(document.querySelector('.error')).toBeNull();
  } finally { vi.unstubAllGlobals(); }
});

test('the picture is never stretched: the box takes the proportions of the picture painted, and a new screen density asks for a sharper one', async () => {
  for (const [name, value] of [['clientWidth', 700], ['clientHeight', 500]] as const) {
    vi.spyOn(HTMLElement.prototype, name, 'get').mockImplementation(function (this: HTMLElement) { return this.classList.contains('screen-area') ? value : 0; });
  }
  const density: (() => void)[] = [];
  vi.stubGlobal('matchMedia', (query: string) => ({ matches: false, media: query, addEventListener: (_: string, listener: () => void) => density.push(listener), removeEventListener() {} }));
  const ratio = (value: number) => Object.defineProperty(window, 'devicePixelRatio', { configurable: true, writable: true, value });
  ratio(1);
  const tabId = await streamed();
  const calls = vi.spyOn(client, 'call');
  const sent: string[] = [], open = client.frames.bind(client);
  vi.spyOn(client, 'frames').mockImplementation((path) => { const socket = open(path), send = socket.send.bind(socket); socket.send = (text) => { sent.push(text); send(text); }; return socket; });
  // The page says 1280 × 800; the picture that comes is 380 × 450, as a picture taken before a resize is.
  const { decodes } = canvasStub();
  vi.useFakeTimers();
  try {
    app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace', tabId } }); await settle();
    await vi.advanceTimersByTimeAsync(60); await settle();
    const box = () => { const screen = document.querySelector<HTMLElement>('.screen')!; return [parseFloat(screen.style.width), parseFloat(screen.style.height)]; };
    // The preview takes its proportions from the first decoded image.
    expect(document.querySelector('.screen')).toBeNull();
    expect(calls).toHaveBeenCalledWith('browser.remoteStream', { threadId: 't-trace', tabId, maxWidth: 700 });
    decodes[0]!.done(); await settle();
    const [width, height] = box();
    expect(width! / height!).toBeCloseTo(380 / 450, 3);
    expect(height).toBe(500);
    await vi.advanceTimersByTimeAsync(250); await settle();
    const sizes = () => sent.map(text => JSON.parse(text) as { type: string; maxWidth?: number }).filter(message => message.type === 'size').map(message => message.maxWidth);
    expect(sizes()).toEqual([]);
    ratio(2);
    for (const listener of density.splice(0)) listener();
    await vi.advanceTimersByTimeAsync(250); await settle();
    expect(sizes()).toEqual([1400]);
  } finally { vi.unstubAllGlobals(); ratio(1); }
});

test.each([false, true])('rounded pictures keep their proportions without changing the requested width at fractional density (pull: %s)', async pull => {
  for (const [name, value] of [['clientWidth', 393], ['clientHeight', 700]] as const) {
    vi.spyOn(HTMLElement.prototype, name, 'get').mockImplementation(function (this: HTMLElement) { return this.classList.contains('screen-area') ? value : 0; });
  }
  const pixelRatio = window.devicePixelRatio;
  Object.defineProperty(window, 'devicePixelRatio', { configurable: true, writable: true, value: 1.5 });
  const tabId = await streamed();
  await client.call('browser.command', { threadId: 't-trace', tabId, action: { kind: 'resize', width: 393, height: 700 } });
  const original = client.call.bind(client), widths: (number | undefined)[] = [];
  let pulled = 0;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'browser.remoteStream' || method === 'browser.remoteFrame') widths.push((params as { maxWidth?: number }).maxWidth);
    if (pull && method === 'browser.remoteStream') return Promise.resolve({ pull: true });
    if (pull && method === 'browser.remoteFrame') {
      pulled++;
      return Promise.resolve({ id: `fractional-${pulled}`, tabId, title: 'Page', width: 393, height: 700, at: Date.now(), base64: pulled % 2 ? 'AAAA' : 'BBBB' });
    }
    return original(method as never, params as never);
  }) as typeof client.call);
  const sockets: ReturnType<FakeClient['frames']>[] = [], sent: string[] = [], open = client.frames.bind(client);
  vi.spyOn(client, 'frames').mockImplementation(path => {
    const socket = open(path), send = socket.send.bind(socket);
    socket.send = text => { sent.push(text); send(text); }; sockets.push(socket);
    return socket;
  });
  const { decodes } = canvasStub();
  vi.useFakeTimers();
  try {
    app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace', tabId } }); await settle();
    await vi.advanceTimersByTimeAsync(60); await settle();
    expect(widths).toEqual(pull ? [590, 590] : [590]);
    for (let index = 0; index < 4; index++) {
      const [width, height] = index % 2 ? [589, 1049] : [590, 1051];
      decodes[index]!.done(width, height); await settle();
      const screen = document.querySelector<HTMLElement>('.screen')!;
      expect(parseFloat(screen.style.width) / parseFloat(screen.style.height)).toBeCloseTo(width! / height!, 6);
      await vi.advanceTimersByTimeAsync(250); await settle();
      expect(new Set(widths)).toEqual(new Set([590]));
      expect(sent.map(text => JSON.parse(text) as { type: string }).filter(message => message.type === 'size')).toEqual([]);
      if (!pull && index < 3) { sockets[0]!.onmessage!(new ArrayBuffer(1)); await settle(); }
    }
  } finally { vi.unstubAllGlobals(); Object.defineProperty(window, 'devicePixelRatio', { configurable: true, writable: true, value: pixelRatio }); }
});

test('a stream that closes keeps its picture read-only until its replacement is painted', async () => {
  const tabId = await streamed();
  const calls = vi.spyOn(client, 'call');
  const sockets: ReturnType<FakeClient['frames']>[] = [], open = client.frames.bind(client);
  let closed = 0;
  vi.spyOn(client, 'frames').mockImplementation((path) => { const socket = open(path), close = socket.close; socket.close = () => { closed++; close(); }; sockets.push(socket); return socket; });
  const streams = () => calls.mock.calls.filter(([method]) => method === 'browser.remoteStream').length;
  const { decodes } = canvasStub();
  vi.useFakeTimers();
  try {
    app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace', tabId } }); await settle();
    await vi.advanceTimersByTimeAsync(60); await settle();
    expect(streams()).toBe(1);
    decodes[0]!.done(); await settle();
    const screen = document.querySelector<HTMLButtonElement>('.screen')!;
    expect(screen.disabled).toBe(false);
    const canvas = screen.querySelector('canvas')!;
    vi.spyOn(canvas, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 380, 450));
    const pointer = (type: string) => screen.dispatchEvent(new MouseEvent(type, { bubbles: true, button: 0, clientX: 190, clientY: 225 }));
    pointer('pointerdown');
    // The core restarts the stream (1012): asked again after half a second, not before.
    sockets[0]!.onclose!(1012); await settle();
    expect(screen.disabled).toBe(true);
    await vi.advanceTimersByTimeAsync(450); await settle();
    expect(streams()).toBe(1);
    await vi.advanceTimersByTimeAsync(100); await settle();
    expect(streams()).toBe(2);
    await vi.advanceTimersByTimeAsync(60); await settle();
    // The replacement sent its metadata and JPEG; the old picture is still on screen.
    expect(document.querySelector('.screen')).toBe(screen);
    expect(screen.disabled).toBe(true);
    decodes[1]!.done(); await settle();
    expect(screen.disabled).toBe(false);
    const inputs = () => calls.mock.calls.filter(([method]) => method === 'browser.remoteInput');
    pointer('pointerup'); await settle();
    expect(inputs()).toHaveLength(0);
    pointer('pointerdown'); pointer('pointerup'); await settle();
    expect(inputs()).toHaveLength(1);
    // Nobody looks at a hidden page: the socket closes, and opens again when the page is back.
    vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
    document.dispatchEvent(new Event('visibilitychange')); await settle();
    expect(closed).toBe(1);
    expect(screen.disabled).toBe(true);
    await vi.advanceTimersByTimeAsync(5000); await settle();
    expect(streams()).toBe(2);
    vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
    document.dispatchEvent(new Event('visibilitychange')); await settle();
    await vi.advanceTimersByTimeAsync(60); await settle();
    expect(streams()).toBe(3);
    // The agent closes the tab: the stream ends (4404) and the refusal is shown.
    await client.call('browser.command', { threadId: 't-trace', tabId, action: { kind: 'close' } });
    await vi.advanceTimersByTimeAsync(700); await settle();
    expect(document.querySelector('.error')?.textContent).toContain('closed');
  } finally { vi.unstubAllGlobals(); }
});

test('a tab the desktop app hosts has no stream: the core says so and its frames are asked for', async () => {
  const tabId = await streamed();
  const original = client.call.bind(client);
  const calls = vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => method === 'browser.remoteStream' ? Promise.resolve({ pull: true }) : original(method as never, params as never)) as typeof client.call);
  const opened = vi.spyOn(client, 'frames');
  vi.useFakeTimers();
  try {
    app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace', tabId } }); await settle();
    await vi.advanceTimersByTimeAsync(300); await settle();
    expect(opened).not.toHaveBeenCalled();
    expect(calls.mock.calls.filter(([method]) => method === 'browser.remoteStream')).toHaveLength(1);
    expect(calls.mock.calls.some(([method, params]) => method === 'browser.remoteFrame' && (params as { tabId?: string }).tabId === tabId)).toBe(true);
    expect(document.querySelector('canvas[data-testid=remote-browser-frame]')).not.toBeNull();
  } finally { vi.unstubAllGlobals(); }
});

test('Display closes on Escape or a press outside, giving the keyboard back to its button; Escape in the address puts the page address back', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: any) => {
    if (method === 'browser.remoteFrame') return Promise.resolve(frameAt('f1'));
    return original(method as never, params as never);
  }) as typeof client.call);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  const display = document.querySelector<HTMLButtonElement>('[data-testid=remote-browser-display]')!;
  const panel = () => document.querySelector('[data-testid=remote-browser-display-settings]');
  display.click(); await settle();
  panel()!.querySelector<HTMLInputElement>('input')!.focus();
  panel()!.querySelector('input')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); await settle();
  expect(panel()).toBeNull();
  expect(document.activeElement).toBe(display);
  display.click(); await settle();
  // A press inside keeps it; one elsewhere closes it.
  panel()!.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true })); await settle();
  expect(panel()).not.toBeNull();
  document.querySelector('[data-testid=remote-browser-address]')!.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true })); await settle();
  expect(panel()).toBeNull();
  const address = document.querySelector<HTMLInputElement>('[data-testid=remote-browser-address]')!;
  expect(address.value).toBe('https://example.test/');
  address.focus(); address.value = 'half typed'; address.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  address.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); await settle();
  expect(address.value).toBe('https://example.test/');
  expect(document.activeElement).not.toBe(address);
});

test('paused keeps the address in the bar, says so over the page and why Apply waits; a mouse drag pans an enlarged preview without reaching the page', async () => {
  client = new FakeClient({ delayMs: 0, missing: OLD_CORE, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
  const original = client.call.bind(client), inputs: unknown[] = [];
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: any) => {
    if (method === 'browser.remoteFrame') return Promise.resolve(frameAt('f1'));
    if (method === 'browser.remoteInput') { inputs.push(params.input); return Promise.resolve({ ok: true }); }
    return original(method as never, params as never);
  }) as typeof client.call);
  Object.defineProperty(Element.prototype, 'setPointerCapture', { configurable: true, value: () => {} });
  vi.spyOn(HTMLCanvasElement.prototype, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, width: 390, height: 300, right: 390, bottom: 300, x: 0, y: 0, toJSON() {} } as DOMRect);
  vi.useFakeTimers();
  app = mount(RemoteBrowser, { target: document.body, props: { store, threadId: 't-trace' } }); await settle();
  await vi.advanceTimersByTimeAsync(1); await settle();
  const button = (text: string) => [...document.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent?.trim() === text)!;
  document.querySelector<HTMLButtonElement>('[data-testid=remote-browser-display]')!.click(); await settle();
  button('200%').click(); await settle();
  const area = document.querySelector<HTMLElement>('.screen-area')!, screen = document.querySelector<HTMLButtonElement>('.screen')!;
  area.scrollLeft = 100; area.scrollTop = 100;
  const mouse = (type: string, x: number, y: number) => { const event = new MouseEvent(type, { clientX: x, clientY: y, button: 0, bubbles: true }); Object.defineProperty(event, 'pointerType', { value: 'mouse' }); screen.dispatchEvent(event); };
  mouse('pointerdown', 200, 200); mouse('pointermove', 170, 180); mouse('pointermove', 150, 160); mouse('pointerup', 150, 160); await settle();
  expect([area.scrollLeft, area.scrollTop]).toEqual([150, 140]);
  expect(inputs).toEqual([]);
  document.querySelector<HTMLButtonElement>('[data-testid=remote-browser-pause]')!.click(); await settle();
  expect(document.querySelector<HTMLInputElement>('[data-testid=remote-browser-address]')!.value).toBe('https://example.test/');
  expect(document.querySelector('[data-testid=remote-browser-nav] [data-testid=remote-browser-state]')).toBeNull();
  expect(document.querySelector('.toast.paused')?.textContent).toBe('Paused');
  document.querySelector<HTMLButtonElement>('[data-testid=remote-browser-display]')!.click(); await settle();
  expect(document.querySelector('[data-testid=remote-browser-size-paused]')?.textContent).toContain('resume it');
});
