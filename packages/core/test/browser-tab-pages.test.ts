import { expect, spyOn } from 'bun:test';
import { Cdp } from '../src/browser/cdp.ts';
import { TabSleep, type Sleeper } from '../src/browser/sleep.ts';
import { createBrowserFixture, seen } from './browser/fixture.ts';
import { waitFor } from './harness.ts';
import { thrown } from './settle.ts';

const browserFixture = createBrowserFixture();
const { real, url, evaluate } = browserFixture;

// The Windows queue shard keeps the files that name Windows (scripts/ci/core-shards.ts), and this one stays in it.

real('switching the cookies reloads the same tab in an isolated profile', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  await owner.call('threads.subscribe', { threadId });
  await agent.call('browser.command', { threadId, action: { kind: 'profile-add', name: 'Second account' } });
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  await evaluate("document.cookie = 'account=first; path=/'", tabId);
  await agent.call('browser.command', { threadId, tabId, action: { kind: 'preset', preset: 'iphone-15-pro', orientation: 'landscape' } });
  await agent.call('browser.command', { threadId, tabId, action: { kind: 'appearance', colorScheme: 'dark' } });
  expect(await thrown(agent.call('browser.command', { threadId, tabId, action: { kind: 'profile-switch', profile: 'Second account' } }))).toThrow('owner only');
  const before = await seen(owner, { threadId, tabId });
  const switched = await owner.call('browser.command', { threadId, tabId, action: { kind: 'profile-switch', profile: 'Second account' } });
  expect(await evaluate('[innerWidth, innerHeight, matchMedia("(prefers-color-scheme: dark)").matches]', tabId)).toEqual([852, 393, true]);
  expect(switched.title).toBe('Fixture');
  expect((await owner.call('browser.remoteStatus', { threadId })).tabs).toEqual([
    expect.objectContaining({ tabId, profileName: 'Second account', url: url(), active: true }),
  ]);
  expect(await evaluate('document.cookie', tabId)).not.toContain('account=first');
  expect(await thrown(owner.call('browser.remoteInput', {
    threadId, frameId: before.id, input: { kind: 'reload' },
  }))).toThrow('refresh the live browser');
  await evaluate("document.cookie = 'account=second; path=/'", tabId);
  const current = await seen(owner, { threadId, tabId });
  await owner.call('browser.remoteInput', { threadId, frameId: current.id, input: { kind: 'viewport', width: 700, height: 500 } });
  await owner.call('browser.command', { threadId, tabId, action: { kind: 'profile-switch', profile: 'default' } });
  expect(await evaluate('document.cookie', tabId)).toBe('account=first');
  expect(await evaluate('[innerWidth, innerHeight]', tabId)).toEqual([700, 500]);
  // The size the viewer chose stays chosen on the new profile, as another device's view sees it: the owner's
  // connection asked for a frame moments ago, and the core spaces one connection's requests (`remote-drive.ts`).
  const other = await harness.connect();
  try {
    await other.call('threads.subscribe', { threadId });
    expect(await seen(other, { threadId, tabId })).toMatchObject({ width: 700, height: 500, sizing: 'pinned' });
  } finally { other.close(); }
}, 150_000);

real('a frame asked for before a profile change cannot reopen the retired screencast', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  await owner.call('threads.subscribe', { threadId });
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  if (!tabId) throw new Error('no browser tab');
  harness.core.browser.sleepAfterMs = 40;
  await evaluate("document.title = 'Old profile'", tabId);
  await waitFor(() => harness.core.browser.asleep(tabId), 5000);
  const awake = Promise.withResolvers<void>(), resume = Promise.withResolvers<void>();
  const wake = TabSleep.prototype.wake;
  // Hold the frame after the real wake, outside the deadline for each DevTools call.
  // Starting the other profile can take longer than that deadline.
  const relay = spyOn(TabSleep.prototype, 'wake').mockImplementationOnce(async function (this: TabSleep<Sleeper>, tab) {
    await wake.call(this, tab);
    awake.resolve();
    await resume.promise;
  });
  try {
    const pending = thrown(owner.call('browser.remoteFrame', { threadId, tabId }));
    await Promise.race([awake.promise, pending.then(rethrow => rethrow())]);
    await owner.call('browser.command', { threadId, tabId, action: { kind: 'profile-switch', profile: 'private' } });
    resume.resolve();
    expect(await pending).toThrow('browser tab changed profiles');
    await Bun.sleep(125);
    expect(await seen(owner, { threadId, tabId })).toMatchObject({ tabId, title: 'Fixture' });
  } finally { resume.resolve(); relay.mockRestore(); }
}, 120_000);

real('a manual page reports a document refusal and a late script failure independently', async () => {
  const { owner, agent, threadId } = browserFixture;
  await owner.call('threads.subscribe', { threadId });
  const { tabId } = await owner.call('browser.command', { threadId, action: { kind: 'open', url: url('/page-health'), manual: true } });
  type Tabs = Awaited<ReturnType<typeof owner.call<'browser.remoteStatus'>>>['tabs'];
  const mine = (tabs: Tabs) => tabs.find(tab => tab.tabId === tabId);
  /** The tabs the owner sees, once this tab is `ready` or 5 s went by. */
  const until = async (ready: (value: ReturnType<typeof mine>) => boolean) => {
    const deadline = Date.now() + 5000;
    let tabs = (await owner.call('browser.remoteStatus', { threadId })).tabs;
    while (!ready(mine(tabs)) && Date.now() < deadline) { await Bun.sleep(25); tabs = (await owner.call('browser.remoteStatus', { threadId })).tabs; }
    return tabs;
  };
  expect(mine(await until(value => value?.health?.httpError === 403))?.health).toEqual({ loading: true, httpError: 403, failedScripts: 0 });
  browserFixture.releaseLaterDialog();
  expect(mine(await until(value => value?.health?.loading === false))?.health).toEqual({ loading: false, httpError: 403, failedScripts: 1 });
  // The page's title is read once its document is parsed, and the answer can come after its load.
  expect(await until(value => value?.title === 'Restricted')).toEqual([expect.objectContaining({ tabId, title: 'Restricted' })]);
  await agent.call('browser.command', { threadId, tabId, action: { kind: 'navigate', url: url() } });
  expect(mine(await until(value => value?.health?.httpError === undefined && value?.health?.loading === false))?.health).toEqual({ loading: false, failedScripts: 0 });
}, 30_000);

// Chrome names a committed document by its address until it hears its title, and says so from the browser
// process, while DOMContentLoaded comes from the page's: on a loaded runner the address can come after the
// title was read, and Chrome never sends this page's title itself.
// Chrome shows an address half decoded, keeping escapes such as `%25`, `%3A` or `%5C`: the late report there is still an address.
const addresses = [
  { when: 'while', path: '/page-health', shown: '/page-health' },
  { when: 'after', path: '/caf%C3%A9%20bio%20100%25', shown: '/café bio 100%25' },
  { when: 'after', path: '/page-health?search=r%C3%A9sum%C3%A9%20C%3A%5CUsers', shown: '/page-health?search=résumé C%3A%5CUsers' },
] as const;
for (const { when, path, shown } of addresses) {
  real(`a page keeps its own title when the browser names it by its address ${when} the title is read (${path})`, async () => {
    const { owner, threadId } = browserFixture;
    await owner.call('threads.subscribe', { threadId });
    const reported: string[] = [];
    const title = async () => (await owner.call('browser.remoteStatus', { threadId })).tabs[0]?.title;
    // Every address report of the page waits for `release`, so it reaches the core only at the chosen moment.
    const held: Array<() => void> = [], reads: Promise<unknown>[] = [];
    let holding = true, committed = false, asked = false, released = 0, read: unknown, before: string | undefined;
    const release = (shown: string | undefined) => { holding = false; before = shown; released = held.length; for (const info of held.splice(0)) info(); };
    const on = Cdp.prototype.on, send = Cdp.prototype.send;
    const listen = spyOn(Cdp.prototype, 'on').mockImplementation(function (this: Cdp, method: string, listener: Parameters<Cdp['on']>[1]) {
      if (method === 'Page.frameNavigated') return on.call(this, method, (params, session) => {
        const frame = params.frame as { url: string; parentId?: string };
        if (!frame.parentId && frame.url.endsWith(path)) committed = true;
        listener(params, session);
      });
      if (method !== 'Target.targetInfoChanged') return on.call(this, method, listener);
      return on.call(this, method, (params, session) => {
        const info = params.targetInfo as { url: string; title: string };
        if (holding && info.url.endsWith(path)) { reported.push(info.title); held.push(() => listener(params, session)); }
        else listener(params, session);
      });
    });
    const relay = spyOn(Cdp.prototype, 'send').mockImplementation(async function <T>(this: Cdp, method: string, params: Record<string, unknown> = {}, session?: string, timeoutMs?: number): Promise<T> {
      const reply = send.call(this, method, params, session, timeoutMs) as Promise<T>;
      if (method !== 'Runtime.evaluate' || params.expression !== 'document.title') return reply;
      if (!committed || asked) { reads.push(reply.catch(() => {})); return reply; }
      asked = true;
      // What the core awaits: the reply once the address is released, so the read is judged after it.
      const relayed = (async () => {
        read = await reply;
        // The page's first title read has its answer and the core has not taken it yet.
        if (when === 'while') { await waitFor(() => held.length > 0); release(await title()); }
        return read as T;
      })();
      reads.push(relayed.catch(() => {}));
      return relayed;
    });
    try {
      const { tabId } = await owner.call('browser.command', { threadId, action: { kind: 'open', url: url(path), manual: true } });
      browserFixture.releaseLaterDialog();
      const status = async () => (await owner.call('browser.remoteStatus', { threadId })).tabs.find(tab => tab.tabId === tabId);
      const until = async (ready: (value: Awaited<ReturnType<typeof status>>) => boolean) => {
        const deadline = Date.now() + 5000;
        let value = await status();
        while (!ready(value) && Date.now() < deadline) { await Bun.sleep(25); value = await status(); }
        return value;
      };
      // The core took the page's title before it hears the address.
      if (when === 'after') release((await until(value => value?.title === 'Restricted' && held.length > 0))?.title);
      await until(value => value?.health?.loading === false);
      // Every title read the page was asked for has answered before the title is judged.
      for (let i = 0; i < reads.length; i++) { await reads[i]; await Bun.sleep(0); }
      expect(read).toEqual({ result: expect.objectContaining({ value: 'Restricted' }) });
      expect(released).toBeGreaterThan(0);
      expect(reported).toContain(`${new URL(url()).host}${shown}`);
      if (when === 'while') expect(before).not.toBe('Restricted');
      else expect(before).toBe('Restricted');
      expect(await status()).toMatchObject({ tabId, title: 'Restricted', health: { loading: false, httpError: 403 } });
    } finally { relay.mockRestore(); listen.mockRestore(); if (holding) release(undefined); }
  }, 30_000);
}

real('a title read that a later title overtook is dropped, even when the page went back to the title it had', async () => {
  const { owner, agent, threadId } = browserFixture;
  await owner.call('threads.subscribe', { threadId });
  const address = url().replace(/^http:\/\//, '').replace(/\/$/, '');
  const held: Array<() => void> = [], reads: Promise<unknown>[] = [];
  const asked = Promise.withResolvers<void>(), sent = Promise.withResolvers<void>(), answer = Promise.withResolvers<void>();
  let armed = false, committed = false, intercepted = false, read: unknown;
  /** Says what Chrome says when the page sets its title; this Chrome does not, on a document it reported by its address. */
  let report = (_title: string) => {};
  const on = Cdp.prototype.on, send = Cdp.prototype.send;
  const listen = spyOn(Cdp.prototype, 'on').mockImplementation(function (this: Cdp, method: string, listener: Parameters<Cdp['on']>[1]) {
    if (method === 'Page.frameNavigated') return on.call(this, method, (params, session) => {
      if (armed && !(params.frame as { parentId?: string }).parentId) committed = true;
      listener(params, session);
    });
    if (method !== 'Target.targetInfoChanged') return on.call(this, method, listener);
    return on.call(this, method, (params, session) => {
      const info = params.targetInfo as { url: string; title: string };
      if (info.url === url()) report = title => listener({ targetInfo: { ...info, title } }, session);
      if (armed && info.title === address) held.push(() => listener(params, session));
      else listener(params, session);
    });
  });
  const relay = spyOn(Cdp.prototype, 'send').mockImplementation(async function <T>(this: Cdp, method: string, params: Record<string, unknown> = {}, session?: string, timeoutMs?: number): Promise<T> {
    if (method !== 'Runtime.evaluate' || params.expression !== 'document.title' || !armed) return send.call(this, method, params, session, timeoutMs) as Promise<T>;
    if (!committed || intercepted) { const reply = send.call(this, method, params, session, timeoutMs) as Promise<T>; reads.push(reply.catch(() => {})); return reply; }
    intercepted = true;
    const relayed = (async () => {
      asked.resolve();
      await sent.promise;
      read = await send.call(this, method, params, session, timeoutMs);
      await answer.promise;
      return read as T;
    })();
    reads.push(relayed.catch(() => {}));
    return relayed;
  });
  try {
    const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
    const status = async () => (await owner.call('browser.remoteStatus', { threadId })).tabs.find(tab => tab.tabId === tabId);
    const until = async (ready: (value: Awaited<ReturnType<typeof status>>) => boolean) => {
      const deadline = Date.now() + 5000;
      let value = await status();
      while (!ready(value) && Date.now() < deadline) { await Bun.sleep(25); value = await status(); }
      return value;
    };
    expect(await until(value => value?.title === 'Fixture')).toMatchObject({ title: 'Fixture' });
    // The same page again: until it is read, the tab keeps 'Fixture'. Chrome's address for it waits, so it cannot publish anything.
    armed = true;
    await owner.call('browser.command', { threadId, action: { kind: 'open', url: url(), reuse: true, manual: true } });
    await asked.promise;
    // A -> B: the read reaches the page while it says B.
    await evaluate("document.title = 'Other'", tabId);
    report('Other');
    expect(await until(value => value?.title === 'Other')).toMatchObject({ title: 'Other' });
    sent.resolve();
    await waitFor(() => read !== undefined);
    // B -> A: the page goes back, and the core publishes it before the read's B arrives.
    await evaluate("document.title = 'Fixture'", tabId);
    report('Fixture');
    expect(await until(value => value?.title === 'Fixture')).toMatchObject({ title: 'Fixture' });
    answer.resolve();
    for (let i = 0; i < reads.length; i++) { await reads[i]; await Bun.sleep(0); }
    expect(read).toEqual({ result: expect.objectContaining({ value: 'Other' }) });
    expect(await status()).toMatchObject({ tabId, title: 'Fixture' });
    // Only the page's first read: a title Chrome heard from the page is not read again.
    expect(reads).toHaveLength(1);
  } finally { sent.resolve(); answer.resolve(); relay.mockRestore(); listen.mockRestore(); armed = false; for (const info of held.splice(0)) info(); }
}, 30_000);
