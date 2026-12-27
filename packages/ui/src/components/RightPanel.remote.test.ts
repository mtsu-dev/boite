import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { RemoteBrowserFrame } from '@boite/contracts';
import { browserBridge } from '../lib/browser-bridge';
import { watchAgentBrowser } from '../lib/agent-browser-watch.svelte';
import { FakeClient } from '../lib/fake-client';
import { liveViews } from '../lib/live-view.svelte';
import { rightPanel } from '../lib/right-panel.svelte';
import { Store } from '../lib/store.svelte';
import { work } from '../lib/work-prefs.svelte';
import RightPanel from './RightPanel.svelte';

let app: ReturnType<typeof mount> | undefined, store: Store;
const clients: FakeClient[] = [];
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
const frame = (title: string): RemoteBrowserFrame => ({ id: title, tabId: 'browser:tab', title, width: 760, height: 900, at: Date.now(), base64: '' });
const button = (id: string) => document.querySelector<HTMLButtonElement>(`[data-testid=${id}]`)!;

beforeEach(() => {
  Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value: function(this: HTMLDialogElement) { this.open = true; } });
  Object.defineProperty(HTMLDialogElement.prototype, 'close', { configurable: true, value: function(this: HTMLDialogElement) { this.open = false; } });
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  localStorage.clear(); rightPanel.load(); work.load(); work.setPanel('launcher'); liveViews.reset();
});

afterEach(async () => {
  if (app) await unmount(app); app = undefined;
  store?.detach(); for (const client of clients.splice(0)) client.close();
  vi.useRealTimers(); vi.restoreAllMocks(); document.body.innerHTML = '';
  localStorage.clear(); rightPanel.load(); work.load(); liveViews.reset();
});

async function phone(open = true): Promise<FakeClient> {
  // A core from before `browser.remoteStream`: these tests follow the frames the viewer asks for.
  const client = new FakeClient({ delayMs: 0, principal: 'session', missing: ['browser.remoteStream'] }); clients.push(client);
  store = new Store(); store.attach(client); await store.connect();
  if (open) await store.open('t-trace');
  store.panel.closeAll();
  return client;
}

/**
 * The conversation's agent, on the machine the phone watches. One socket plays
 * both: an agent's socket never hears `browser.remoteChanged`, so the command
 * goes out as the owner, which the browser answers the same way.
 */
async function agent(client: FakeClient, url: string, show = false): Promise<string> {
  client.becomes('owner');
  try {
    const { tabId } = await client.call('browser.command', { threadId: 't-trace', action: { kind: 'open', url } });
    if (show) await client.call('browser.command', { threadId: 't-trace', tabId, action: { kind: 'show' } });
    return tabId!;
  }
  finally { client.becomes('session'); }
}

async function showPanel(): Promise<void> {
  app = mount(RightPanel, { target: document.body, props: { store, panel: store.panel, attach: () => ({ destroy() {} }), onexit() {} } });
  await settle();
}

test('an open tab reports background activity until the agent shows it', async () => {
  const client = await phone();
  expect(store.owner).toBe(false);
  expect(browserBridge.paints).toBe(false);
  const calls = vi.spyOn(client, 'call');
  await showPanel();
  // The one Browser card is the conversation's browser, watched from anywhere.
  expect(document.querySelector('[data-testid=launch-browser]')).toBeNull();
  expect(button('launch-agent-browser').disabled).toBe(false);
  // Changes and files are read-only on a phone; tasks and the trace stay the owner's.
  expect(button('launch-files').disabled).toBe(false);
  expect(document.querySelector('[data-testid=launch-tasks]')).toBeNull();

  // A tab already open when the conversation opens does not pull the panel out.
  await agent(client, 'https://example.com/docs');
  const active = vi.fn();
  const stop = watchAgentBrowser(store, 't-trace', active); await settle();
  expect(store.panel.surfaces).toHaveLength(0);
  expect(active).toHaveBeenLastCalledWith(true);
  await agent(client, 'https://shop.example/cart'); await settle();
  expect(store.panel.surfaces).toHaveLength(0);
  expect(calls.mock.calls.some(([method]) => method === 'browser.remoteFrame')).toBe(false);
  await agent(client, 'https://example.com/third', true); await settle();
  expect(store.panel.surfaces.filter(surface => surface.kind === 'agent-browser')).toHaveLength(1);
  expect(store.panel.active?.kind).toBe('agent-browser');
  expect(liveViews.shown('agent-browser', store.threadKey('t-trace'))).toBe(true);
  stop();
});

test('a page the agent shows leaves the person typing over a phone\'s list where they are', async () => {
  const client = await phone();
  const matchMedia = window.matchMedia.bind(window);
  vi.spyOn(window, 'matchMedia').mockImplementation(query => ({ ...matchMedia(query), matches: query.includes('max-width: 720px') }));
  document.body.innerHTML = '<input value="pars"><div></div>';
  const field = document.querySelector('input')!, onshow = vi.fn();
  store.sidebarOpen = true;
  const stop = watchAgentBrowser(store, 't-trace', () => {}, onshow); await settle();
  try {
    field.focus();
    await agent(client, 'https://example.com/docs', true); await settle();
    expect(onshow).not.toHaveBeenCalled();
    expect([store.sidebarOpen, store.panel.isOpen]).toEqual([true, false]);
    expect(store.panel.asked.map(surface => surface.kind)).toEqual(['agent-browser']);
    // The panel left open under the list is not what the person looks at either.
    store.panel.openFiles();
    document.querySelector('div')!.className = 'mobile-covered';
    await agent(client, 'https://shop.example/cart', true); await settle();
    expect(onshow).not.toHaveBeenCalled();
    expect(store.panel.active?.kind).toBe('files');
    // Nor is the page itself, when it is the tab open there.
    store.panel.open('agent-browser');
    await agent(client, 'https://example.com/second', true); await settle();
    expect(onshow).not.toHaveBeenCalled();
    expect(store.sidebarOpen).toBe(true);
    field.blur();
    await agent(client, 'https://example.com/third', true); await settle();
    expect(onshow).toHaveBeenCalledOnce();
    expect([store.sidebarOpen, store.panel.active?.kind]).toEqual([false, 'agent-browser']);
  } finally { stop(); }
});

test('new agent pages leave a phone in chat or on its chosen surface, and hiding the viewer keeps every page alive', async () => {
  const client = await phone();
  const matchMedia = window.matchMedia.bind(window);
  vi.spyOn(window, 'matchMedia').mockImplementation(query => ({ ...matchMedia(query), matches: query.includes('max-width: 720px') }));
  const stop = watchAgentBrowser(store, 't-trace'); await settle();
  try {
    const first = await agent(client, 'https://example.com/docs'); await settle();
    expect(store.panel.isOpen).toBe(false);
    expect(store.panel.surfaces).toHaveLength(0);

    store.panel.openFiles();
    await agent(client, 'https://shop.example/cart'); await settle();
    expect(store.panel.active?.kind).toBe('files');
    store.panel.open('agent-browser');
    store.panel.hide();
    await agent(client, 'https://example.com/third'); await settle();
    expect(store.panel.isOpen).toBe(false);
    expect(store.panel.surfaces.filter(surface => surface.kind === 'agent-browser')).toHaveLength(1);
    expect(await client.call('browser.remoteStatus', { threadId: 't-trace' })).toMatchObject({ live: true, tabs: expect.arrayContaining([expect.objectContaining({ tabId: first })]) });
    expect((await client.call('browser.remoteStatus', { threadId: 't-trace' })).tabs).toHaveLength(3);

    await agent(client, 'https://example.com/request', true); await settle();
    expect(store.panel.isOpen).toBe(true);
    expect(store.panel.active?.kind).toBe('agent-browser');
  } finally { stop(); }
});

test('an open viewer follows a replacement client without reusing old frames or pointer gestures', async () => {
  const oldClient = await phone();
  const nextClient = new FakeClient({ delayMs: 0, principal: 'session', missing: ['browser.remoteStream'] }); clients.push(nextClient); await nextClient.connect();
  let resolveOld!: (value: RemoteBrowserFrame) => void;
  let captures = 0;
  const status = { live: true, available: true, tabs: [{ tabId: 'browser:tab', url: 'https://example.com/', title: 'Example', profile: 'default', active: true }] };
  const originalOld = oldClient.call.bind(oldClient), originalNext = nextClient.call.bind(nextClient);
  const oldCalls = vi.spyOn(oldClient, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'browser.remoteStatus') return Promise.resolve(status);
    if (method !== 'browser.remoteFrame') return originalOld(method as never, params as never);
    if (++captures === 1) return Promise.resolve(frame('Original machine'));
    return new Promise<RemoteBrowserFrame>(resolve => { resolveOld = resolve; });
  }) as typeof oldClient.call);
  const nextCalls = vi.spyOn(nextClient, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'browser.remoteStatus') return Promise.resolve(status);
    if (method === 'browser.remoteInput') return Promise.resolve({ ok: true });
    if (method !== 'browser.remoteFrame') return originalNext(method as never, params as never);
    return Promise.resolve(frame('Replacement machine'));
  }) as typeof nextClient.call);
  vi.useFakeTimers(); liveViews.show('agent-browser', store.threadKey('t-trace')); store.panel.open('agent-browser'); await showPanel();
  await vi.advanceTimersByTimeAsync(1); await settle();
  expect(oldCalls).toHaveBeenCalledWith('browser.remoteFrame', { threadId: 't-trace', tabId: 'browser:tab' });
  const screen = document.querySelector<HTMLButtonElement>('.screen')!;
  Object.defineProperty(screen, 'setPointerCapture', { configurable: true, value() {} });
  screen.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, button: 0, clientX: 20, clientY: 20 }));
  await vi.advanceTimersByTimeAsync(300); await settle();
  expect(captures).toBe(2);

  store.attach(nextClient); await settle();
  document.querySelector<HTMLButtonElement>('.keys button')!.click(); await settle();
  // The app tells a new client its language and experiments; nothing of the browser goes out yet.
  const browserCalls = () => nextCalls.mock.calls.filter(([method]) => method !== 'client.preferences');
  expect(browserCalls().filter(([method]) => method !== 'browser.remoteStatus')).toHaveLength(0);
  resolveOld(frame('Obsolete machine')); await settle();
  expect(document.querySelector('[data-testid=remote-browser-frame]')).toBeNull();
  await vi.advanceTimersByTimeAsync(1800); await settle();
  // A moving page is polled several times a second; every request goes to the replacement.
  expect(nextCalls).toHaveBeenCalledWith('browser.remoteFrame', { threadId: 't-trace', tabId: 'browser:tab' });
  expect(browserCalls().every(([method]) => method === 'browser.remoteFrame' || method === 'browser.remoteStatus')).toBe(true);
  expect(document.querySelector('[data-testid=remote-browser-frame]')).not.toBeNull();
  document.querySelector<HTMLButtonElement>('.screen')!.dispatchEvent(new MouseEvent('pointerup', { bubbles: true, button: 0, clientX: 80, clientY: 80 }));
  await settle();
  expect(nextCalls.mock.calls.filter(([method]) => method === 'browser.remoteInput')).toHaveLength(0);
  document.querySelector<HTMLButtonElement>('.keys button')!.click(); await settle();
  expect(nextCalls).toHaveBeenCalledWith('browser.remoteInput', { threadId: 't-trace', frameId: 'Replacement machine', input: { kind: 'scroll', x: 0, y: -500 } });
  await vi.advanceTimersByTimeAsync(700); await settle();
  expect(oldCalls.mock.calls.filter(([method]) => method === 'browser.remoteFrame')).toHaveLength(2);
});
