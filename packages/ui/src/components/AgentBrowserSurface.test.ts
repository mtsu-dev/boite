import { afterEach, beforeEach, expect, onTestFinished, test, vi } from 'vitest';
import { workspace } from '../lib/workspace.svelte';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { liveViews } from '../lib/live-view.svelte';
import { Store } from '../lib/store.svelte';
import AgentBrowserSurface from './AgentBrowserSurface.svelte';
import { agentHost } from '../lib/agent-browser-host.svelte';
import { browserPicks } from '../lib/agent-browser-watch.svelte';
import { REMOTE_WATCH_EVERY_MS } from '@boite/contracts';

let app: ReturnType<typeof mount> | undefined, client: FakeClient, store: Store;
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
const thread = 't-trace';
const query = (id: string) => document.querySelector<HTMLElement>(`[data-testid=${id}]`);

beforeEach(async () => {
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  vi.stubGlobal('createImageBitmap', async () => ({ width: 780, height: 600, close() {} }));
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
  liveViews.reset();
  client = new FakeClient({ delayMs: 0 }); store = new Store(); store.attach(client); await store.connect();
  await client.call('threads.subscribe', { threadId: thread });
});
afterEach(async () => {
  if (app) await unmount(app); app = undefined;
  store?.detach(); client?.close(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals();
  document.body.innerHTML = ''; localStorage.clear(); liveViews.reset();
});

const open = (url: string) => client.call('browser.command', { threadId: thread, action: { kind: 'open', url } });

test('nothing streams before Show; Show watches the picked tab, Hide covers it and stops the frames', async () => {
  vi.useFakeTimers();
  const calls = vi.spyOn(client, 'call');
  // The fake core pushes frames: watching a tab is asking for its stream.
  const frames = () => calls.mock.calls.filter(([method]) => method === 'browser.remoteStream');
  const sockets: ReturnType<FakeClient['frames']>[] = [], connect = client.frames.bind(client);
  vi.spyOn(client, 'frames').mockImplementation(path => {
    const socket = connect(path);
    vi.spyOn(socket, 'close'); sockets.push(socket);
    return socket;
  });
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  // The owner starts on a new tab page, as a browser opens on one.
  expect(query('agent-browser-start')!.textContent).toMatch(/Open a page in this conversation’s browser on .+/);

  const docs = await open('https://example.com/docs');
  const shop = await open('https://shop.example/cart'); await settle();
  // The cover names the machine and the agent's active tab.
  expect(query('agent-browser-cover-text')!.textContent).toMatch(/^This agent controls a browser on .+/);
  expect(query('agent-browser-cover')!.textContent).toContain('shop.example');
  await vi.advanceTimersByTimeAsync(2000); await settle();
  expect(frames()).toHaveLength(0);

  query('agent-browser-show')!.click(); await settle();
  await vi.advanceTimersByTimeAsync(300); await settle();
  expect(frames().at(-1)![1]).toMatchObject({ threadId: thread, tabId: shop.tabId });
  // A status update for the same active tab must leave the painted frame interactive.
  expect(query('remote-browser-frame')?.closest('button')?.disabled).toBe(false);
  await client.call('browser.command', { threadId: thread, tabId: shop.tabId, action: { kind: 'activate' } });
  await settle();
  expect(query('remote-browser-frame')?.closest('button')?.disabled).toBe(false);
  expect(frames()).toHaveLength(1);
  const tabs = document.querySelectorAll<HTMLButtonElement>('[data-testid=agent-browser-tab]');
  expect([...tabs].map(tab => tab.getAttribute('aria-selected'))).toEqual(['false', 'true']);
  tabs[0]!.click(); await settle();
  await vi.advanceTimersByTimeAsync(600); await settle();
  expect(frames().at(-1)![1]).toMatchObject({ tabId: docs.tabId });
  expect(sockets).toHaveLength(2);
  expect(sockets[0]!.close).toHaveBeenCalledOnce();

  query('agent-browser-hide')!.click(); await settle();
  expect(query('agent-browser-cover')).not.toBeNull();
  const before = frames().length;
  await vi.advanceTimersByTimeAsync(3000); await settle();
  expect(frames()).toHaveLength(before);
  for (const socket of sockets) expect(socket.close).toHaveBeenCalledOnce();

  // The agent closing its last tab leaves the new tab page.
  await client.call('browser.command', { threadId: thread, tabId: docs.tabId, action: { kind: 'close' } });
  await client.call('browser.command', { threadId: thread, tabId: shop.tabId, action: { kind: 'close' } }); await settle();
  expect(query('agent-browser-start')).not.toBeNull();
});

test('the tab the user works in stays on screen while the agent acts in another, and a question\'s Open picks its tab', async () => {
  const docs = await open('https://example.com/docs');
  const login = await open('https://shop.example/login');
  liveViews.show('agent-browser', store.threadKey(thread));
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  const selected = () => [...document.querySelectorAll('[data-testid=agent-browser-tab]')].map(tab => tab.getAttribute('aria-selected'));
  expect(selected()).toEqual(['false', 'true']);
  // The user clicks into the sign-in page; the agent goes on in its docs tab, which becomes its active one.
  query('remote-browser-frame')!.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
  await client.call('browser.command', { threadId: thread, tabId: docs.tabId, action: { kind: 'activate' } }); await settle();
  expect(selected()).toEqual(['false', 'true']);
  // Nor does the agent's show take the page from under the hand that just clicked it.
  await client.call('browser.command', { threadId: thread, tabId: docs.tabId, action: { kind: 'show' } }); await settle();
  expect(selected()).toEqual(['false', 'true']);
  // Open on a question names the tab it showed, and the panel goes there.
  browserPicks[store.threadKey(thread)] = docs.tabId!; await settle();
  expect(selected()).toEqual(['true', 'false']);
  expect(browserPicks[store.threadKey(thread)]).toBeUndefined();
  expect(login.tabId).toBeTruthy();
});

test.each(['key', 'wheel'] as const)('each %s the user sends to the page renews their hold on its tab, past the first click', async (gesture) => {
  // The hold counts on performance.now, which bare fake timers leave running.
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date', 'performance'] });
  const calls = vi.spyOn(client, 'call');
  const docs = await open('https://example.com/docs');
  await open('https://shop.example/login');
  liveViews.show('agent-browser', store.threadKey(thread));
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  await vi.advanceTimersByTimeAsync(300); await settle();
  const frame = query('remote-browser-frame')!;
  frame.getBoundingClientRect = () => new DOMRect(0, 0, 780, 600);
  if (gesture === 'key') {
    // The click that gave the page the keyboard is older than the hold; the key is not.
    frame.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    await vi.advanceTimersByTimeAsync(16_000); await settle();
    document.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, key: 'x' }));
  } else frame.dispatchEvent(new WheelEvent('wheel', { bubbles: true, deltaY: 50, clientX: 20, clientY: 20 }));
  await settle();
  const sent = calls.mock.calls.filter(([method]) => method === 'browser.remoteInput').at(-1)?.[1] as { input?: { kind: string } } | undefined;
  expect(sent?.input?.kind).toBe(gesture === 'key' ? 'press' : 'scroll');
  await client.call('browser.command', { threadId: thread, tabId: docs.tabId, action: { kind: gesture === 'key' ? 'show' : 'activate' } }); await settle();
  expect([...document.querySelectorAll('[data-testid=agent-browser-tab]')].map(tab => tab.getAttribute('aria-selected'))).toEqual(['false', 'true']);
});

test('the owner opens a page from a new tab, watches it without a cover and closes it with its ×', async () => {
  const calls = vi.spyOn(client, 'call');
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  await open('https://example.com/docs'); await settle();
  query('agent-browser-new')!.click(); await settle();
  expect(query('agent-browser-draft')).not.toBeNull();
  const field = query('agent-browser-start-address') as HTMLInputElement;
  expect(document.activeElement).toBe(field);
  // + stays in the strip while a draft is open: it goes back to that draft, typing kept.
  field.value = 'kept'; field.dispatchEvent(new Event('input', { bubbles: true })); field.blur();
  query('agent-browser-new')!.click(); await settle();
  expect(document.querySelectorAll('[data-testid=agent-browser-draft]')).toHaveLength(1);
  expect(document.activeElement).toBe(field);
  expect(field.value).toBe('kept');
  const submit = () => query('agent-browser-start')!.dispatchEvent(new SubmitEvent('submit', { bubbles: true, cancelable: true }));
  const opens = () => calls.mock.calls.filter(([method, params]) => method === 'browser.command' && (params as { action: { kind: string } }).action.kind === 'open');
  const before = opens().length;
  // A file address is refused on the spot and the draft stays.
  field.value = 'file:///etc/passwd'; field.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  submit(); await settle();
  expect(query('agent-browser-start')!.textContent).toContain('Enter a web address');
  expect(opens()).toHaveLength(before);
  // Enter pressed twice opens one tab.
  field.value = 'shop.example/cart'; field.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  submit(); submit(); await settle();
  expect(opens()).toHaveLength(before + 1);
  expect(calls).toHaveBeenCalledWith('browser.command', { threadId: thread, action: { kind: 'open', url: 'https://shop.example/cart', manual: true } });
  // His own page opens live, on the tab he just made.
  expect(query('agent-browser-cover')).toBeNull();
  expect(query('remote-browser')).not.toBeNull();
  const tabs = () => [...document.querySelectorAll<HTMLButtonElement>('[data-testid=agent-browser-tab]')];
  expect(tabs().map(tab => tab.getAttribute('aria-selected'))).toEqual(['false', 'true']);
  const opened = (await client.call('browser.remoteStatus', { threadId: thread })).tabs.at(-1)!;
  document.querySelectorAll<HTMLButtonElement>('[data-testid=agent-browser-close]')[1]!.click(); await settle();
  expect(calls).toHaveBeenCalledWith('browser.command', { threadId: thread, tabId: opened.tabId, action: { kind: 'close', manual: true } });
  expect(tabs()).toHaveLength(1);
  // The double submit left nothing stuck: the next new tab opens again.
  query('agent-browser-new')!.click(); await settle();
  const again = query('agent-browser-start-address') as HTMLInputElement;
  again.value = 'example.org'; again.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  submit(); await settle();
  expect(opens()).toHaveLength(before + 2);
});

test('the arrow keys move along the tab strip, which is one Tab stop and keeps the shown tab in view', async () => {
  const seen: string[] = [];
  Element.prototype.scrollIntoView = function (this: Element) { seen.push(this.textContent ?? ''); };
  onTestFinished(() => { delete (Element.prototype as { scrollIntoView?: unknown }).scrollIntoView; });
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  for (const page of ['one', 'two', 'three']) await open(`https://example.com/${page}`);
  await settle();
  const tabs = () => [...document.querySelectorAll<HTMLButtonElement>('[data-testid=agent-browser-tab]')];
  const selected = () => tabs().findIndex(tab => tab.getAttribute('aria-selected') === 'true');
  const press = (key: string) => (document.activeElement as HTMLElement).dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
  tabs()[0]!.click(); await settle();
  expect(tabs().map(tab => tab.tabIndex)).toEqual([0, -1, -1]);
  tabs()[0]!.focus();
  press('ArrowRight'); await settle();
  expect([selected(), tabs().indexOf(document.activeElement as HTMLButtonElement)]).toEqual([1, 1]);
  expect(tabs().map(tab => tab.tabIndex)).toEqual([-1, 0, -1]);
  press('End'); await settle();
  expect(selected()).toBe(2);
  press('ArrowRight'); await settle();
  expect(selected()).toBe(0);
  press('ArrowLeft'); await settle();
  expect(document.activeElement).toBe(tabs()[2]);
  expect(seen.at(-1)).toContain('example.com/three');
});

test('a refused address stops being called wrong once edited, and a page gone at once leaves its address to try again', async () => {
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  const field = query('agent-browser-start-address') as HTMLInputElement;
  const type = async (text: string) => { field.value = text; field.dispatchEvent(new Event('input', { bubbles: true })); await settle(); };
  const submit = async () => { query('agent-browser-start')!.dispatchEvent(new SubmitEvent('submit', { bubbles: true, cancelable: true })); await settle(); };
  await type('file:///etc/passwd'); await submit();
  expect(query('agent-browser-start')!.querySelector('.failure')).not.toBeNull();
  await type('example.c');
  expect(query('agent-browser-start')!.querySelector('.failure')).toBeNull();
  await type('example.com'); await submit();
  await vi.waitFor(() => expect(document.querySelectorAll('[data-testid=agent-browser-tab]')).toHaveLength(1));
  // Its browser stops before the page is used: the draft comes back with what was typed.
  const { tabs } = await client.call('browser.remoteStatus', { threadId: thread });
  await client.call('browser.command', { threadId: thread, tabId: tabs[0]!.tabId, action: { kind: 'close' } }); await settle();
  await vi.waitFor(() => expect((query('agent-browser-start-address') as HTMLInputElement).value).toBe('example.com'));
  // + starts a draft of its own, empty.
  await open('https://example.org/'); await settle();
  query('agent-browser-new')!.click(); await settle();
  expect((query('agent-browser-start-address') as HTMLInputElement).value).toBe('');
});

test('the draft says the page is loading while its browser starts', async () => {
  let release = () => {};
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: { action?: { kind: string } }) => {
    if (method === 'browser.command' && params.action?.kind === 'open') await new Promise<void>(done => { release = done; });
    return call(method as never, params as never);
  }) as typeof client.call);
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  const field = query('agent-browser-start-address') as HTMLInputElement;
  field.value = 'example.com'; field.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  query('agent-browser-start')!.dispatchEvent(new SubmitEvent('submit', { bubbles: true, cancelable: true })); await settle();
  expect(query('agent-browser-start')!.querySelector('[role=status]')!.textContent).toBe('Page loading');
  release(); await settle();
  await vi.waitFor(() => expect(query('agent-browser-start')).toBeNull());
});

test('a full tab strip says so instead of a draft, and closing a tab already gone shows no error', async () => {
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  const opened = [];
  for (let i = 0; i < 8; i++) opened.push(await open(`https://example.com/${i}`));
  await settle();
  query('agent-browser-new')!.click(); await settle();
  expect(query('agent-browser-draft')).toBeNull();
  expect(document.querySelector('.failure.banner')!.textContent).toBe('A conversation has at most 8 browser tabs. Close one to open another.');
  // The tab went with its browser before the click reached the core: the strip reads the tabs again, quietly.
  const gone = opened[0]!.tabId!;
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: { action?: { kind: string }; tabId?: string }) => {
    if (method === 'browser.command' && params.action?.kind === 'close' && params.tabId === gone) {
      await call('browser.command', { threadId: thread, tabId: gone, action: { kind: 'close' } } as never);
      throw new Error(`no browser tab ${gone} in this conversation; browser status lists them`);
    }
    return call(method as never, params as never);
  }) as typeof client.call);
  document.querySelector<HTMLButtonElement>('[data-testid=agent-browser-close]')!.click(); await settle();
  await vi.waitFor(() => expect(document.querySelectorAll('[data-testid=agent-browser-tab]')).toHaveLength(7));
  expect(document.querySelector('.failure')).toBeNull();
});

test('a show event without a live tab keeps the owner’s new-tab draft', async () => {
  const subscriptions = vi.spyOn(client, 'on');
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  await open('https://example.com/docs'); await settle();
  query('agent-browser-new')!.click(); await settle();
  const field = query('agent-browser-start-address') as HTMLInputElement;
  field.value = 'example.org'; field.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  const show = subscriptions.mock.calls.find(([event]) => event === 'browser.remoteChanged')![1];
  show({ threadId: thread, live: false, tabs: [], show: true });
  await open('https://example.com/next'); await settle();
  expect(query('agent-browser-draft')).not.toBeNull();
  expect((query('agent-browser-start-address') as HTMLInputElement).value).toBe('example.org');
});

test('the desktop of the machine that runs the browser shows the page at once, without a cover', async () => {
  vi.useFakeTimers();
  const calls = vi.spyOn(client, 'call');
  store.localCore = true;
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  await open('https://example.com/docs'); await settle();
  await vi.advanceTimersByTimeAsync(300); await settle();
  expect(query('agent-browser-cover')).toBeNull();
  expect(query('agent-browser-hide')).toBeNull();
  expect(calls.mock.calls.some(([method]) => method === 'browser.remoteStream')).toBe(true);
});

test('the cookies pill changes the selected tab to another profile on its machine', async () => {
  await client.call('settings.set', { browserProfiles: [{ id: 'work', name: 'Work' }] });
  const { tabId } = await open('https://example.com/docs');
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  expect(query('agent-browser-cookies')?.dataset.profile).toBe('default');
  query('agent-browser-cookie-menu')!.click(); await settle();
  document.querySelector<HTMLButtonElement>('[role=menuitem][data-value=work]')!.click(); await settle();
  expect(query('agent-browser-cookies')?.textContent).toContain('Work');
  expect((await client.call('browser.remoteStatus', { threadId: thread })).tabs).toMatchObject([
    { tabId, profile: 'work', url: 'https://example.com/docs' },
  ]);
});

test('a paired phone watches the agent tabs but cannot open or close one', async () => {
  store.detach(); client.close();
  client = new FakeClient({ delayMs: 0, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
  await client.call('threads.subscribe', { threadId: thread });
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  expect(query('agent-browser-none')!.textContent).toContain('The agent has no browser open');
  client.becomes('owner'); await open('https://example.com/docs'); client.becomes('session'); await settle();
  expect(query('agent-browser-cover')).not.toBeNull();
  expect(query('agent-browser-new')).toBeNull();
  expect(query('agent-browser-close')).toBeNull();
});

test('a machine with no browser to run says so and why', async () => {
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'browser.remoteStatus') return Promise.resolve({ live: false, tabs: [], available: false, reason: 'no Chromium-based browser was found' });
    return original(method as never, params as never);
  }) as typeof client.call);
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  expect(query('agent-browser-unavailable')!.textContent).toMatch(/^\s*No agent browser on .+/);
  expect(query('agent-browser-reason')!.textContent).toBe('no Chromium-based browser was found');
});

// A tab this app hosts shows its own webview and asks for no frames, so the
// core would not know anyone looks at it and would freeze it under the
// user's eyes: the surface tells it while the window is visible.
test('a hosted tab shown natively keeps telling the core it is watched, while the window is visible', async () => {
  vi.useFakeTimers();
  const tab = await open('https://example.com/docs');
  const call = client.call.bind(client);
  const calls = vi.spyOn(client, 'call').mockImplementation((async (method: string, params: unknown) => {
    const reply = await call(method as never, params as never);
    return method === 'browser.remoteStatus' ? { ...(reply as object), tabs: (reply as { tabs: object[] }).tabs.map(one => ({ ...one, view: 'agent-1' })) } : reply;
  }) as never);
  const watches = () => calls.mock.calls.filter(([method]) => method === 'browser.remoteWatch');
  store.localCore = true; agentHost.active = true;
  try {
    app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
    expect(query('agent-browser-native')).not.toBeNull();
    expect(watches().at(-1)![1]).toEqual({ threadId: thread, tabId: tab.tabId });
    const shown = watches().length;
    await vi.advanceTimersByTimeAsync(REMOTE_WATCH_EVERY_MS * 2); await settle();
    expect(watches().length).toBe(shown + 2);
    vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
    await vi.advanceTimersByTimeAsync(REMOTE_WATCH_EVERY_MS * 2); await settle();
    expect(watches().length).toBe(shown + 2);
    vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
    // A new tab's draft covers the page: nobody sees it, so it may sleep.
    query('agent-browser-new')!.click(); await settle();
    expect(query('agent-browser-native')).toBeNull();
    const drafted = watches().length;
    await vi.advanceTimersByTimeAsync(REMOTE_WATCH_EVERY_MS * 2); await settle();
    expect(watches().length).toBe(drafted);
    query('agent-browser-draft-close')!.click(); await settle();
    expect(watches().length).toBe(drafted + 1);
    await unmount(app); app = undefined;
    await vi.advanceTimersByTimeAsync(REMOTE_WATCH_EVERY_MS * 2); await settle();
    expect(watches().length).toBe(drafted + 1);
  } finally { store.localCore = false; agentHost.active = false; }
});

test('the page state shows under the toolbar, so the address field stays where it was', async () => {
  vi.useFakeTimers();
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: any) => {
    const reply = original(method as never, params as never);
    if (method !== 'browser.remoteStatus') return reply;
    return (reply as Promise<any>).then(status => ({ ...status, tabs: status.tabs.map((tab: object) => ({ ...tab, health: { loading: true, failedScripts: 0 } })) }));
  }) as typeof client.call);
  const on = client.on.bind(client);
  vi.spyOn(client, 'on').mockImplementation(((name: string, handler: (event: any) => void) => on(name as never, (name === 'browser.remoteChanged'
    ? (event: any) => handler({ ...event, tabs: event.tabs.map((tab: object) => ({ ...tab, health: { loading: true, failedScripts: 0 } })) })
    : handler) as never)) as typeof client.on);
  store.localCore = true;
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  await open('https://example.com/docs'); await settle();
  await vi.advanceTimersByTimeAsync(300); await settle();
  const health = document.querySelector('.page-health')!, nav = query('remote-browser-nav')!;
  expect(health).not.toBeNull();
  // After the toolbar in the document: a line that comes and goes pushes the page, not the address.
  expect(nav.compareDocumentPosition(health) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

test('this computer, named in the new-tab sentence, reads in lower case', async () => {
  const before = workspace.machines;
  workspace.machines = [{ id: 'local', label: 'This computer', store }];
  onTestFinished(() => { workspace.machines = before; });
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  await open('https://example.com/docs'); await settle();
  query('agent-browser-new')!.click(); await settle();
  const hint = query('agent-browser-start')!.textContent ?? '';
  expect(hint).toContain('browser on this computer.');
});

test('a page waiting on a passkey shows a sheet over the cover and the page, counts down and Cancel refuses it', async () => {
  vi.useFakeTimers();
  const docs = await open('https://example.com/docs');
  const shop = await open('https://shop.example/cart');
  const ask = (tabId: string | undefined, call: string) => client.call('browser.command', { threadId: thread, ...(tabId ? { tabId } : {}), action: { kind: 'evaluate', expression: `navigator.credentials.${call}({ publicKey: {} })` } });
  app = mount(AgentBrowserSurface, { target: document.body, props: { store, threadId: thread } }); await settle();
  expect(query('agent-browser-passkey')).toBeNull();
  await ask(shop.tabId, 'get'); await settle();
  // Over the cover: someone who never showed the page still sees what it waits for.
  const sheet = query('agent-browser-passkey')!;
  expect(query('agent-browser-cover')).not.toBeNull();
  expect(sheet.getAttribute('role')).toBe('region');
  expect(sheet.querySelector('[role=alert]')!.textContent).toBe('shop.example asks to sign in with a passkey');
  expect(sheet.textContent).toContain('shop.example asks to sign in with a passkey');
  expect(query('agent-browser-passkey-left')!.textContent).toBe('Refused in 120 s without an answer');
  await vi.advanceTimersByTimeAsync(5000); await settle();
  expect(query('agent-browser-passkey-left')!.textContent).toBe('Refused in 115 s without an answer');

  // Another tab's request marks that tab in the strip; only the tab on screen carries the sheet.
  await ask(docs.tabId, 'create'); await settle();
  const tabs = document.querySelectorAll<HTMLButtonElement>('[data-testid=agent-browser-tab]');
  expect([...tabs].map(tab => !!tab.querySelector('.waits'))).toEqual([true, true]);
  tabs[0]!.click(); await settle();
  expect(query('agent-browser-passkey')!.dataset.kind).toBe('create');
  expect(query('agent-browser-passkey')!.textContent).toContain('example.com wants to make a passkey');
  expect(query('agent-browser-passkey')!.textContent).toContain('For Sam Example');

  query('agent-browser-show')!.click(); await settle();
  expect(query('remote-browser-frame') ?? query('agent-browser-cover')).not.toBeNull();
  expect(query('agent-browser-passkey')).not.toBeNull();
  query('agent-browser-passkey-cancel')!.click(); await settle();
  expect(query('agent-browser-passkey')).toBeNull();
  const { value } = await client.call('browser.command', { threadId: thread, action: { kind: 'passkey', decision: 'status' } });
  expect((value as { requests: { tabId: string }[] }).requests.map(one => one.tabId)).toEqual([shop.tabId]);

  // A request answered elsewhere meanwhile is no failure: the sheet just goes.
  tabs[1]!.click(); await settle();
  const [request] = (value as { requests: { id: string }[] }).requests;
  await client.call('browser.command', { threadId: thread, action: { kind: 'passkey', decision: 'cancel', requestId: request!.id } });
  await settle();
  expect(query('agent-browser-passkey')).toBeNull();
  expect(document.querySelector('[role=alert]')).toBeNull();
  // Unanswered, the request goes after its two minutes.
  await ask(shop.tabId, 'get'); await settle();
  expect(query('agent-browser-passkey')).not.toBeNull();
  await vi.advanceTimersByTimeAsync(120_000); await settle();
  expect(query('agent-browser-passkey')).toBeNull();
});

test('the demo browser answers passkey requests as the core does', async () => {
  const tab = await open('https://shop.example/login');
  const run = (action: object) => client.call('browser.command', { threadId: thread, action: action as never });
  await run({ kind: 'evaluate', expression: 'navigator.credentials.create({ publicKey: {} })' });
  const [request] = ((await run({ kind: 'passkey', decision: 'status' })).value as { requests: { id: string; tabId: string; rpId: string }[] }).requests;
  expect(request).toMatchObject({ tabId: tab.tabId, rpId: 'shop.example' });
  await expect(run({ kind: 'passkey', decision: 'use', requestId: request!.id, passkeys: [{ credentialId: 'AQ', rpId: 'shop.example', privateKey: 'AQ' }] })).rejects.toThrow('makes a passkey: answer it with create or cancel');
  const made = (await run({ kind: 'passkey', decision: 'create', requestId: request!.id })).value as { passkey: { rpId: string; privateKey: string; userName: string } };
  expect(made.passkey).toMatchObject({ rpId: 'shop.example', userName: 'sam@example.com' });
  await crypto.subtle.importKey('pkcs8', Uint8Array.from(atob(made.passkey.privateKey.replace(/-/g, '+').replace(/_/g, '/')), c => c.charCodeAt(0)), { name: 'ECDSA', namedCurve: 'P-256' }, false, ['sign']);
  await run({ kind: 'evaluate', expression: 'navigator.credentials.get({ publicKey: {} })' });
  const [signIn] = ((await run({ kind: 'passkey', decision: 'status' })).value as { requests: { id: string }[] }).requests;
  await expect(run({ kind: 'passkey', decision: 'use', requestId: signIn!.id, passkeys: [{ credentialId: 'AQ', rpId: 'shop.example', privateKey: 'AQ' }] })).rejects.toThrow('none of the 1 passkeys given is for shop.example with the userHandle a sign-in that names no credential needs; the request still waits');
  expect((await run({ kind: 'passkey', decision: 'use', requestId: signIn!.id, passkeys: [{ credentialId: 'AQ', rpId: 'other.example', privateKey: 'AQ', userHandle: 'AQ' }, { credentialId: 'AQ', rpId: 'Shop.Example', privateKey: 'AQ', userHandle: 'AQ' }] })).value).toEqual({ ok: true, credentialId: 'AQ', rpId: 'shop.example' });
  await expect(client.call('browser.remotePasskeyCancel', { threadId: thread, requestId: signIn!.id })).rejects.toThrow(`no passkey request ${signIn!.id} waits`);
  // Leaving the page drops its request.
  await run({ kind: 'evaluate', expression: 'navigator.credentials.get({ publicKey: {} })' });
  await run({ kind: 'navigate', url: 'https://shop.example/' });
  expect(((await run({ kind: 'passkey', decision: 'status' })).value as { requests: unknown[] }).requests).toEqual([]);
});
