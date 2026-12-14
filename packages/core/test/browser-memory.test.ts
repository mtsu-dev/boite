import { expect } from 'bun:test';
import { createBrowserFixture, picture } from './browser/fixture.ts';

// The memory guard and the agent browser together, on a real browser: what it
// stops when the machine runs short. A file of its own, as browser.test.ts is
// near the 300 s file deadline (docs/internals/ci.md#core-and-ui-shards).
const browserFixture = createBrowserFixture();
const { real, url, evaluate } = browserFixture;

/** What a page holds of a sign-in: a session cookie, its tab's session storage, the site's local storage, and this document's own state. */
const SIGN_IN = `document.cookie = 'sid=test-session; path=/'; sessionStorage.setItem('token', 'test-token'); localStorage.setItem('user', 'test-user'); window.alive = 'same document'`;
const SIGNED_IN = `[document.cookie, sessionStorage.getItem('token'), localStorage.getItem('user')]`;

real('under memory pressure the guard spares the tab in use and sheds a sleeping one, which loads again still signed in', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  const browser = harness.core.browser;
  browser.sleepAfterMs = 300;
  const crashed: string[] = [];
  const record = harness.core.logs.record.bind(harness.core.logs);
  harness.core.logs.record = (level, message, context = {}, at) => { if (context.event === 'browser.tab-crashed') crashed.push(message); record(level, message, context, at); };
  // A tab opened first and left alone: it falls asleep.
  const idle = (await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/shop') } })).tabId!;
  await evaluate(SIGN_IN, idle);
  // The tab the owner is looking at, where they just signed in.
  const used = (await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } })).tabId!;
  await evaluate(SIGN_IN, used);
  // A heavy page, as a mail or video site is: its renderer is the browser's largest process.
  await evaluate('window.heap = new Uint8Array(300 * 1024 * 1024).fill(1); heap.length', used);
  await owner.call('threads.subscribe', { threadId });
  const watch = () => picture(owner.call('browser.remoteFrame', { threadId, tabId: used, maxWidth: 300, quality: 40 }));
  await watch();
  for (const end = Date.now() + 30_000; !browser.asleep(idle) && Date.now() < end;) await Bun.sleep(50);
  expect(browser.asleep(idle)).toBe(true);
  expect(browser.asleep(used)).toBe(false);
  // Woken again, the sleeping tab stays awake for the rest of the test.
  browser.sleepAfterMs = 600_000;

  // The machine falls under its reserve with the browser as the heaviest scope, as on 2026-12-14.
  const procs = harness.core.procs;
  harness.core.settings.set({ memoryProtection: true, memoryReserveMb: 256 });
  const machine = procs.platform.machineMemory.bind(procs.platform);
  procs.platform.machineMemory = () => ({ totalBytes: machine()?.totalBytes ?? 8 * 1024 ** 3, availableBytes: 1 });
  const stopped: unknown[] = [];
  const spared: unknown[] = [];
  const off = harness.core.bus.onAny((name, payload) => {
    if (name === 'resources.memory' && (payload as { kind: string }).kind === 'killed') stopped.push(payload);
    if (name === 'core.log' && (payload as { event?: string }).event === 'memory.nothing-killable') spared.push((payload as { threadId?: string }).threadId);
  });
  const underReserve = () => {
    try {
      (procs as unknown as { sampleLoad(): void }).sampleLoad();
    } finally {
      procs.platform.machineMemory = machine;
    }
  };
  underReserve();
  // The guard did something about it: it stopped the sleeping tab's page, the one nobody uses.
  expect(stopped).toEqual([expect.objectContaining({ threadId: 'system:browser', reason: 'machine' })]);
  for (const end = Date.now() + 15_000; crashed.length === 0 && Date.now() < end;) await Bun.sleep(50);
  // The page in use is the same document, still signed in: nothing of the browser it needs was stopped.
  expect(await evaluate(`[window.alive, ...${SIGNED_IN}]`, used)).toEqual(['same document', 'sid=test-session', 'test-token', 'test-user']);
  // The sleeping page loads again when next used, with its cookie and both storages.
  expect(await evaluate(`[window.alive ?? 'reloaded', location.pathname, ...${SIGNED_IN}]`, idle)).toEqual(['reloaded', '/shop', 'sid=test-session', 'test-token', 'test-user']);
  expect(crashed).toHaveLength(1);

  // Still short, with only the tab in use left: the guard stops nothing of the browser.
  procs.platform.machineMemory = () => ({ totalBytes: machine()?.totalBytes ?? 8 * 1024 ** 3, availableBytes: 1 });
  underReserve();
  off();
  expect(stopped).toHaveLength(1);
  expect(spared).toContain('system:browser');
  expect(await evaluate('window.alive', used)).toBe('same document');
  expect(crashed).toHaveLength(1);
}, 150_000);

// A page and the windows it opened share a renderer when they show the same
// site: unloading a sleeping one would reload the one in use. Two windows stay
// together after the page that opened them closed.
for (const watched of ['opener', 'window', 'sibling window'] as const) {
  real(`under memory pressure the guard keeps a sleeping tab that shares a renderer with the watched ${watched}`, async () => {
    const { harness, owner, agent, threadId } = browserFixture;
    const browser = harness.core.browser;
    browser.sleepAfterMs = 300;
    const opener = (await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } })).tabId!;
    await evaluate("window.open('/popup?one', 'one'); window.open('/popup?two', 'two'); true", opener);
    const windows: Record<string, string | undefined> = {};
    for (const end = Date.now() + 10_000; !(windows.one && windows.two) && Date.now() < end; await Bun.sleep(50)) {
      for (const tab of ((await agent.call('browser.command', { threadId, action: { kind: 'status' } })).value as { tabs: Array<{ url: string; tabId: string }> }).tabs) {
        if (tab.url.startsWith(url('/popup?'))) windows[tab.url.slice(tab.url.indexOf('?') + 1)] = tab.tabId;
      }
    }
    const [one, two] = [windows.one!, windows.two!];
    expect(await evaluate('opener.document.title', one)).toBe('Fixture');
    if (watched === 'sibling window') await agent.call('browser.command', { threadId, tabId: opener, action: { kind: 'close' } });
    const [used, idle] = watched === 'opener' ? [opener, one] : watched === 'window' ? [one, opener] : [two, one];
    await evaluate(SIGN_IN, used);
    await owner.call('threads.subscribe', { threadId });
    await picture(owner.call('browser.remoteFrame', { threadId, tabId: used, maxWidth: 300, quality: 40 }));
    for (const end = Date.now() + 30_000; !browser.asleep(idle) && Date.now() < end;) await Bun.sleep(50);
    expect(browser.asleep(idle)).toBe(true);
    browser.sleepAfterMs = 600_000;

    const procs = harness.core.procs;
    harness.core.settings.set({ memoryProtection: true, memoryReserveMb: 256 });
    const machine = procs.platform.machineMemory.bind(procs.platform);
    procs.platform.machineMemory = () => ({ totalBytes: machine()?.totalBytes ?? 8 * 1024 ** 3, availableBytes: 1 });
    const stopped: unknown[] = [];
    const off = harness.core.bus.onAny((name, payload) => {
      if (name === 'resources.memory' && (payload as { kind: string }).kind === 'killed') stopped.push(payload);
    });
    try {
      (procs as unknown as { sampleLoad(): void }).sampleLoad();
    } finally {
      procs.platform.machineMemory = machine;
      off();
    }
    expect(stopped).toEqual([]);
    expect(await evaluate('window.alive', used)).toBe('same document');
  }, 90_000);
}
