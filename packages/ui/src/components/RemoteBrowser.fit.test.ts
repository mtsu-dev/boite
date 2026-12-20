import type { RemoteBrowserFrame, RemoteBrowserInput } from '@boite/contracts';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import RemoteBrowser from './RemoteBrowser.svelte';

/*
 * The page a view shows takes the size of its panel unless someone chose one.
 * jsdom lays nothing out: each view's panel (`.screen-area`) is given a size
 * here, and Svelte hears that it changed through its ResizeObserver, as a
 * browser tells it.
 */
let notify: ((entries: { target: Element }[]) => void) | undefined;
const observed = new Set<Element>(), panels = new Map<string, { width: number; height: number }>();
class Observer {
  constructor(callback: (entries: { target: Element }[]) => void) { notify = callback; }
  observe(element: Element) { observed.add(element); }
  unobserve(element: Element) { observed.delete(element); }
  disconnect() {}
}
let client: FakeClient, store: Store, calls: ReturnType<typeof vi.spyOn>;
const apps: ReturnType<typeof mount>[] = [];
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
const wait = async (ms: number) => { await vi.advanceTimersByTimeAsync(ms); await settle(); };

beforeEach(() => {
  vi.stubGlobal('ResizeObserver', Observer);
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  vi.stubGlobal('createImageBitmap', async () => ({ width: 780, height: 600, close() {} }));
  for (const [name, side] of [['clientWidth', 'width'], ['clientHeight', 'height']] as const) {
    vi.spyOn(HTMLElement.prototype, name, 'get').mockImplementation(function (this: HTMLElement) {
      return this.classList.contains('screen-area') ? panels.get(this.closest<HTMLElement>('[data-view]')?.dataset.view ?? '')?.[side] ?? 0 : 0;
    });
  }
});
afterEach(async () => {
  for (const app of apps.splice(0)) await unmount(app);
  store?.detach(); client?.close(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals();
  document.body.innerHTML = ''; panels.clear(); observed.clear();
});

/** A conversation whose agent has a tab open on a core that pushes frames, its calls counted from here. */
async function agentTab(): Promise<string> {
  client = new FakeClient({ delayMs: 0 }); store = new Store(); store.attach(client); await store.connect();
  await client.call('threads.subscribe', { threadId: 't-trace' });
  const { tabId } = await client.call('browser.command', { threadId: 't-trace', action: { kind: 'open', url: 'https://example.com/docs' } });
  calls = vi.spyOn(client, 'call');
  return tabId!;
}
/** A computer has a fine pointer and a keyboard; a phone neither. Read when a view mounts. */
function pointer(fine: boolean) {
  vi.stubGlobal('matchMedia', (media: string) => ({ media, matches: fine && media === 'not all and (pointer: coarse)', addEventListener() {}, removeEventListener() {} }));
}
/** A view of the tab in a panel of `size`, on a computer or a phone. */
function open(name: string, tabId: string, size: { width: number; height: number }, fine = true) {
  pointer(fine);
  panels.set(name, size);
  const target = document.body.appendChild(document.createElement('div'));
  target.dataset.view = name;
  apps.push(mount(RemoteBrowser, { target, props: { store, threadId: 't-trace', tabId } }));
}
/** The panel of `name` takes `size`, and the browser says so. */
async function resizePanel(name: string, size: { width: number; height: number }) {
  panels.set(name, size);
  notify?.([...observed].filter(element => element.closest(`[data-view="${name}"]`)).map(target => ({ target })));
  await settle();
}
/** The height of the screen the app shows in: a phone's keyboard and folding address bar change it. */
const screenHeight = (height: number) => vi.stubGlobal('visualViewport', { height });
/** The sizes views sent the page, in order. */
const sent = () => (calls.mock.calls as [string, { input?: RemoteBrowserInput }][])
  .filter(([method, params]) => method === 'browser.remoteInput' && ['viewport', 'reset-viewport'].includes(params.input!.kind))
  .map(([, params]) => params.input!);
/** The page's size and who gave it, as a viewer is told. */
async function page(tabId: string) {
  const { width, height, sizing } = await client.call('browser.remoteFrame', { threadId: 't-trace', tabId }) as RemoteBrowserFrame;
  return { width, height, sizing };
}
const display = (name: string) => document.querySelector<HTMLButtonElement>(`[data-view="${name}"] [data-testid=remote-browser-display]`)!;
/** A button of the Display panel: group 0 sizes (Fit this screen, Phone, Tablet, PC, Rotate), group 1 preview zoom (Fit, 100 %, 150 %, 200 %). */
const option = (name: string, group: number, index: number) => document.querySelectorAll(`[data-view="${name}"] .display-settings .options`)[group]!.querySelectorAll<HTMLButtonElement>('button')[index]!;

test('a view opened on a page nobody sized gives the page the size of its panel', async () => {
  const tabId = await agentTab();
  vi.useFakeTimers();
  open('desk', tabId, { width: 700, height: 500 });
  await wait(400);
  expect(sent()).toEqual([{ kind: 'viewport', width: 700, height: 500, fit: true, follow: true }]);
  expect(await page(tabId)).toEqual({ width: 700, height: 500, sizing: 'fit' });
  // Fit this screen is the mode the page is in.
  await wait(300);
  display('desk').click(); await settle();
  expect(option('desk', 0, 0).getAttribute('aria-pressed')).toBe('true');
  expect(document.querySelector('.display-settings strong')?.textContent).toContain('700 × 500');
});

test('the page follows its panel once the size holds, not at every pixel of a drag', async () => {
  const tabId = await agentTab();
  vi.useFakeTimers();
  open('desk', tabId, { width: 700, height: 500 });
  await wait(400);
  for (let width = 710; width <= 800; width += 10) { await resizePanel('desk', { width, height: 500 }); await wait(40); }
  expect(sent()).toHaveLength(1);
  await wait(200);
  expect(sent()).toHaveLength(1);
  await wait(60);
  expect(sent()).toEqual([{ kind: 'viewport', width: 700, height: 500, fit: true, follow: true }, { kind: 'viewport', width: 800, height: 500, fit: true, follow: true }]);
  // A window that only grows taller is followed too on a computer.
  await resizePanel('desk', { width: 800, height: 640 }); await wait(300);
  expect(sent().at(-1)).toEqual({ kind: 'viewport', width: 800, height: 640, fit: true, follow: true });
  expect(await page(tabId)).toEqual({ width: 800, height: 640, sizing: 'fit' });
});

test('a window resized while the first fit is being painted gets its final size', async () => {
  const tabId = await agentTab();
  vi.useFakeTimers();
  open('desk', tabId, { width: 700, height: 900 });
  await wait(200);
  let finish!: () => void;
  const paint = new Promise<void>(resolve => { finish = resolve; });
  vi.stubGlobal('createImageBitmap', async () => { await paint; return { width: 700, height: 900, close() {} }; });
  await wait(200);
  expect(sent()).toHaveLength(1);
  await resizePanel('desk', { width: 1200, height: 600 });
  finish();
  await wait(1000);
  expect(await page(tabId)).toEqual({ width: 1200, height: 600, sizing: 'fit' });
  expect(sent()).toHaveLength(2);
});

test('a size someone chose stays: the agent’s, then the viewer’s, until Fit this screen', async () => {
  const tabId = await agentTab();
  // The agent tests a phone layout before anyone watches.
  await client.call('browser.command', { threadId: 't-trace', tabId, action: { kind: 'resize', width: 393, height: 852 } });
  vi.useFakeTimers();
  open('desk', tabId, { width: 700, height: 500 });
  await wait(1000);
  await resizePanel('desk', { width: 900, height: 500 }); await wait(1000);
  expect(sent()).toEqual([]);
  expect(await page(tabId)).toEqual({ width: 393, height: 852, sizing: 'pinned' });
  display('desk').click(); await settle();
  expect(option('desk', 0, 0).getAttribute('aria-pressed')).toBe('false');
  // Fit this screen goes back to following the panel.
  option('desk', 0, 0).click(); await wait(400);
  expect(sent()).toEqual([{ kind: 'viewport', width: 900, height: 500, fit: true }]);
  display('desk').click(); await settle();
  expect(option('desk', 0, 0).getAttribute('aria-pressed')).toBe('true');
  // A size of the Display panel pins the page again: the panel is no longer followed.
  option('desk', 0, 1).click(); await wait(400);
  expect(sent().at(-1)).toEqual({ kind: 'viewport', width: 393, height: 700 });
  await resizePanel('desk', { width: 800, height: 500 }); await wait(1000);
  expect(sent()).toHaveLength(2);
  expect(await page(tabId)).toEqual({ width: 393, height: 700, sizing: 'pinned' });
  // The agent gives the page back: it returns to the size it was fitted to, and this view fits it to its panel as it is now.
  await client.call('browser.command', { threadId: 't-trace', tabId, action: { kind: 'reset-viewport' } });
  await wait(400);
  expect(sent().at(-1)).toEqual({ kind: 'viewport', width: 800, height: 500, fit: true, follow: true });
  expect(await page(tabId)).toEqual({ width: 800, height: 500, sizing: 'fit' });
});

test('a refused fit does not take the page back when another viewer fits it', async () => {
  const tabId = await agentTab();
  await client.call('browser.command', { threadId: 't-trace', tabId, action: { kind: 'resize', width: 768, height: 1024 } });
  vi.useFakeTimers();
  open('desk', tabId, { width: 700, height: 900 });
  open('phone', tabId, { width: 390, height: 700 }, false);
  await wait(400);
  display('desk').click(); await settle();
  calls.mockRejectedValueOnce(new Error('fit refused'));
  option('desk', 0, 0).click(); await wait(400);
  expect(await page(tabId)).toMatchObject({ sizing: 'pinned' });
  await resizePanel('desk', { width: 1200, height: 600 });
  display('phone').click(); await settle();
  option('phone', 0, 0).click(); await wait(1000);
  expect(await page(tabId)).toEqual({ width: 390, height: 700, sizing: 'fit' });
  expect(sent()).toHaveLength(2);
});

test('two views of one page: the last that acts keeps it, and neither answers the other', async () => {
  const tabId = await agentTab();
  vi.useFakeTimers();
  open('desk', tabId, { width: 1000, height: 600 });
  await wait(400);
  open('phone', tabId, { width: 390, height: 700 }, false);
  await wait(400);
  expect(sent()).toEqual([{ kind: 'viewport', width: 1000, height: 600, fit: true, follow: true }, { kind: 'viewport', width: 390, height: 700, fit: true, follow: true }]);
  // Both keep watching the page at the phone's size: nobody sends it anything more.
  await wait(5000);
  expect(sent()).toHaveLength(2);
  expect(await page(tabId)).toEqual({ width: 390, height: 700, sizing: 'fit' });
  // The computer's window grows: its view acts, and the phone's does not answer.
  await resizePanel('desk', { width: 1200, height: 600 });
  await wait(5000);
  expect(sent()).toEqual([
    { kind: 'viewport', width: 1000, height: 600, fit: true, follow: true }, { kind: 'viewport', width: 390, height: 700, fit: true, follow: true }, { kind: 'viewport', width: 1200, height: 600, fit: true, follow: true },
  ]);
  expect(await page(tabId)).toEqual({ width: 1200, height: 600, sizing: 'fit' });
  // The phone picks Tablet, and the computer's window changes meanwhile: nobody follows a pinned page.
  display('phone').click(); await settle();
  option('phone', 0, 2).click(); await wait(400);
  await resizePanel('desk', { width: 1100, height: 600 }); await wait(1000);
  // The phone's Fit this screen fits the page to the phone, and the computer's view does not take it back.
  display('phone').click(); await settle();
  option('phone', 0, 0).click(); await wait(5000);
  expect(sent().slice(3)).toEqual([{ kind: 'viewport', width: 768, height: 1024 }, { kind: 'viewport', width: 390, height: 700, fit: true }]);
  expect(await page(tabId)).toEqual({ width: 390, height: 700, sizing: 'fit' });
  // Its own window changing again is what makes it act.
  await resizePanel('desk', { width: 1000, height: 600 }); await wait(400);
  expect(sent().at(-1)).toEqual({ kind: 'viewport', width: 1000, height: 600, fit: true, follow: true });
  expect(sent()).toHaveLength(6);
});

test('on a phone, the keyboard and a folding address bar do not resize the page; turning it or the app’s own layout does', async () => {
  const tabId = await agentTab();
  vi.useFakeTimers();
  screenHeight(844);
  open('phone', tabId, { width: 390, height: 700 }, false);
  await wait(400);
  // The keyboard opens and closes, then the address bar folds: the screen's height changes with the panel's.
  screenHeight(500); await resizePanel('phone', { width: 390, height: 380 }); await wait(1000);
  screenHeight(844); await resizePanel('phone', { width: 390, height: 700 }); await wait(1000);
  screenHeight(900); await resizePanel('phone', { width: 390, height: 760 }); await wait(1000);
  expect(sent()).toEqual([{ kind: 'viewport', width: 390, height: 700, fit: true, follow: true }]);
  // The phone turns: the width changes.
  screenHeight(390); await resizePanel('phone', { width: 780, height: 330 }); await wait(400);
  expect(sent().at(-1)).toEqual({ kind: 'viewport', width: 780, height: 330, fit: true, follow: true });
  // A bar of the app goes away on the same screen: the panel grows taller, and the page follows.
  await resizePanel('phone', { width: 780, height: 360 }); await wait(400);
  expect(sent().at(-1)).toEqual({ kind: 'viewport', width: 780, height: 360, fit: true, follow: true });
  expect(sent()).toHaveLength(3);
});

test('preview zoom leaves the page’s size alone, and the panel is followed again once it fits', async () => {
  const tabId = await agentTab();
  vi.useFakeTimers();
  open('desk', tabId, { width: 700, height: 500 });
  await wait(400);
  display('desk').click(); await settle();
  option('desk', 1, 2).click(); await wait(400);
  await resizePanel('desk', { width: 900, height: 500 }); await wait(1000);
  expect(sent()).toHaveLength(1);
  display('desk').click(); await settle();
  option('desk', 1, 0).click(); await wait(400);
  expect(sent().at(-1)).toEqual({ kind: 'viewport', width: 900, height: 500, fit: true, follow: true });
});

test('a panel not laid out sends nothing; one outside 240 to 3840 sends the nearest size', async () => {
  const tabId = await agentTab();
  vi.useFakeTimers();
  open('desk', tabId, { width: 0, height: 0 });
  await wait(1000);
  expect(sent()).toEqual([]);
  await resizePanel('desk', { width: 200, height: 5000 }); await wait(400);
  await resizePanel('desk', { width: 5000, height: 100 }); await wait(400);
  expect(sent()).toEqual([{ kind: 'viewport', width: 240, height: 3840, fit: true, follow: true }, { kind: 'viewport', width: 3840, height: 240, fit: true, follow: true }]);
});

test('a view that closes leaves the page at its size, and one opened again on it sends nothing', async () => {
  const tabId = await agentTab();
  vi.useFakeTimers();
  open('desk', tabId, { width: 700, height: 500 });
  await wait(400);
  await unmount(apps.pop()!); document.body.innerHTML = '';
  await wait(2000);
  expect(sent()).toHaveLength(1);
  expect(await page(tabId)).toEqual({ width: 700, height: 500, sizing: 'fit' });
  open('desk', tabId, { width: 700, height: 500 });
  await wait(1000);
  expect(sent()).toHaveLength(1);
});

test('the picture a follow retired takes no tap: the page comes at its new size first, and takes it', async () => {
  const tabId = await agentTab();
  vi.useFakeTimers();
  vi.spyOn(HTMLCanvasElement.prototype, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, width: 700, height: 500, right: 700, bottom: 500, x: 0, y: 0, toJSON() {} } as DOMRect);
  const screen = () => document.querySelector<HTMLButtonElement>('[data-view="desk"] .screen')!;
  const tap = () => {
    for (const type of ['pointerdown', 'pointerup']) {
      const event = new MouseEvent(type, { clientX: 350, clientY: 250, button: 0, bubbles: true });
      Object.defineProperty(event, 'pointerType', { value: 'mouse' });
      screen().dispatchEvent(event);
    }
  };
  const taps = () => (calls.mock.calls as [string, { input?: RemoteBrowserInput }][]).filter(([method, params]) => method === 'browser.remoteInput' && params.input!.kind === 'tap').length;
  const replies: string[] = [];
  let retired: { disabled: boolean; taps: number } | undefined;
  const original = FakeClient.prototype.call.bind(client);
  calls.mockImplementation(((method: string, params: { input?: RemoteBrowserInput }) => {
    const reply = original(method as never, params as never);
    if (method === 'browser.remoteInput' && params.input?.kind === 'tap') void reply.then(() => replies.push('ok'), (error: Error) => replies.push(error.message));
    // Right after the agent's machine resized the page, before its stream brings the page at that size: no timer runs meanwhile.
    if (method === 'browser.remoteInput' && params.input?.kind === 'viewport' && !retired) void reply.then(async () => { await settle(); tap(); await settle(); retired = { disabled: screen().disabled, taps: taps() }; });
    return reply;
  }) as typeof client.call);
  open('desk', tabId, { width: 700, height: 500 });
  await wait(400);
  expect(sent()).toEqual([{ kind: 'viewport', width: 700, height: 500, fit: true, follow: true }]);
  // A tap on the picture of the page at its old size would be refused: it is not sent.
  expect(retired).toEqual({ disabled: true, taps: 0 });
  await wait(200);
  expect(screen().disabled).toBe(false);
  tap(); await wait(50);
  expect(taps()).toBe(1);
  expect(replies).toEqual(['ok']);
});
