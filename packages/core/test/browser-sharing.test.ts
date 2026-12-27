import { expect, spyOn, test } from 'bun:test';
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { RpcErrorCode } from '@boite/contracts';
import { connect, rpcErrorOf, type CoreClient } from '../src/client.ts';
import { Cdp } from '../src/browser/cdp.ts';
import { gpuArgs, renderScale, waitForEndpoint } from '../src/browser/chromium.ts';
import { TabSleep, type Sleeper } from '../src/browser/sleep.ts';
import { createBrowserFixture, jpegSize, picture } from './browser/fixture.ts';
import { waitFor } from './harness.ts';
import { thrown } from './settle.ts';

const browserFixture = createBrowserFixture();
const { real, url, evaluate, fakeHost } = browserFixture;

// A screencast can draw before the new profile's document can report its layout.
async function profilePicture(client: CoreClient, threadId: string, tabId: string | undefined) {
  const deadline = Date.now() + 15_000;
  for (;;) {
    try {
      return await picture(client.call('browser.remoteFrame', { threadId, tabId }));
    } catch (error) {
      const rpc = rpcErrorOf(error), isLoading = rpc?.code === RpcErrorCode.Refused && rpc.message === 'the page is loading; ask for the next frame';
      if (!isLoading || Date.now() > deadline) throw error;
      await Bun.sleep(125); // Requests on one connection must be at least 120 ms apart.
    }
  }
}

real('switching the cookies reloads the same tab in an isolated profile', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  await owner.call('threads.subscribe', { threadId });
  await agent.call('browser.command', { threadId, action: { kind: 'profile-add', name: 'Second account' } });
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  await evaluate("document.cookie = 'account=first; path=/'", tabId);
  await agent.call('browser.command', { threadId, tabId, action: { kind: 'preset', preset: 'iphone-15-pro', orientation: 'landscape' } });
  await agent.call('browser.command', { threadId, tabId, action: { kind: 'appearance', colorScheme: 'dark' } });
  expect(await thrown(agent.call('browser.command', { threadId, tabId, action: { kind: 'profile-switch', profile: 'Second account' } }))).toThrow('owner only');
  const before = await profilePicture(owner, threadId, tabId);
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
  const current = await profilePicture(owner, threadId, tabId);
  await owner.call('browser.remoteInput', { threadId, frameId: current.id, input: { kind: 'viewport', width: 700, height: 500 } });
  await owner.call('browser.command', { threadId, tabId, action: { kind: 'profile-switch', profile: 'default' } });
  expect(await evaluate('document.cookie', tabId)).toBe('account=first');
  expect(await evaluate('[innerWidth, innerHeight]', tabId)).toEqual([700, 500]);
  // The size the viewer chose stays chosen on the new profile, as another device's view sees it: the owner's
  // connection asked for a frame moments ago, and the core spaces one connection's requests (`remote-drive.ts`).
  const other = await harness.connect();
  try {
    await other.call('threads.subscribe', { threadId });
    expect(await profilePicture(other, threadId, tabId)).toMatchObject({ width: 700, height: 500, sizing: 'pinned' });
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
    expect(await profilePicture(owner, threadId, tabId)).toMatchObject({ tabId, title: 'Fixture' });
  } finally { resume.resolve(); relay.mockRestore(); }
}, 60_000);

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

real('a viewer watching while the agent changes the page size never puts the old size back', async () => {
  const { owner, agent, threadId } = browserFixture;
  // A page that keeps drawing: the screencast sends a picture only when Chrome draws one, and on macOS a still page draws few while it is resized.
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/moving') } });
  await owner.call('threads.subscribe', { threadId });
  // The panel on the browser's own machine pulls shrunken frames the whole time.
  let watching = true, frames = 0;
  const watch = (async () => {
    while (watching) {
      await owner.call('browser.remoteFrame', { threadId, tabId, maxWidth: 300, quality: 40 }).then(() => { frames++; }, () => {});
      await Bun.sleep(125);
    }
  })();
  try {
    // The race needs frames actually taken while the sizes change. Six rounds take 0.4 s on a fast machine,
    // less than three of the watcher's pulls, so the sizes keep changing until three frames came in.
    for (let round = 0; round < 6 || (frames < 3 && round < 60); round++) {
      await agent.call('browser.command', { threadId, tabId, action: { kind: 'preset', preset: 'iphone-15-pro' } });
      expect(await evaluate('[innerWidth, innerHeight]', tabId)).toEqual([393, 852]);
      await agent.call('browser.command', { threadId, tabId, action: { kind: 'preset', preset: 'iphone-15-pro', orientation: 'landscape' } });
      expect(await evaluate('[innerWidth, innerHeight]', tabId)).toEqual([852, 393]);
    }
  } finally { watching = false; await watch; }
  expect(frames).toBeGreaterThan(2);
}, 150_000);

real('the desktop app on this machine hosts the agent tabs: the core drives them through it, and they close with it', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  // Only the owner's desktop app may host: not a script, not another client.
  expect(await thrown(owner.call('browser.hostAttach', {}))).toThrow('only the desktop app on this machine');
  expect(await thrown(agent.call('browser.hostAttach', {}))).toThrow();
  const host = await fakeHost();
  // A sign-in the core kept while the app was closed.
  const file = join(harness.core.dataDir, 'browser', 'default', 'boite-cookies.json');
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, JSON.stringify([{ name: 'kept', value: 'by-core', domain: '127.0.0.1', path: '/' }]));
  try {
    await host.app.call('browser.hostAttach', {});
    expect((await agent.call('browser.command', { threadId, action: { kind: 'status' } })).value).toMatchObject({ hosted: true });
    const open = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
    expect(open.title).toBe('Fixture');
    // The app's webviews get it, and a sign-in made in them is on the core's disk too.
    expect(await evaluate('document.cookie')).toContain('kept=by-core');
    await agent.call('browser.command', { threadId, action: { kind: 'evaluate', expression: "document.cookie = 'login=hosted; max-age=3600'" } });
    await agent.call('browser.command', { threadId, action: { kind: 'navigate', url: url() } });
    const names = () => { try { return (JSON.parse(readFileSync(file, 'utf8')) as { name: string; value: string }[]).map(cookie => `${cookie.name}=${cookie.value}`); } catch { return []; } };
    for (let i = 0; i < 100 && !names().includes('login=hosted'); i++) await Bun.sleep(50);
    expect(names()).toContain('login=hosted');
    expect(host.relayed.length).toBeGreaterThan(0);
    expect(new Set(host.relayed)).toEqual(new Set(['default']));
    // The tab names the host's view, so the app shows that page itself.
    await owner.call('threads.subscribe', { threadId });
    const [tab] = (await owner.call('browser.remoteStatus', { threadId })).tabs;
    expect(tab).toMatchObject({ tabId: open.tabId, view: expect.any(String) });
    await agent.call('browser.command', { threadId, action: { kind: 'click', selector: '#go' } });
    expect(await evaluate('document.title')).toBe('clicked');
    // A viewer elsewhere still gets frames, taken through the host.
    await evaluate("document.title = 'ready for the viewer'");
    const frame = await picture(owner.call('browser.remoteFrame', { threadId }));
    // Asked for without a width, a frame has every pixel the host drew: the stand-in host is started with
    // Linux's options, so two for each CSS pixel where this machine has a render node, one without.
    const hostScale = renderScale(gpuArgs('linux'));
    expect(jpegSize(frame.base64)).toEqual({ width: frame.width * hostScale, height: frame.height * hostScale });
    const calls: string[] = [];
    const off = host.app.on('browser.hostMessage', ({ message }) => calls.push(JSON.parse(message).method));
    try {
      await owner.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'tap', x: 200 / frame.width, y: 140 / frame.height, width: frame.width, height: frame.height } });
    } finally { off(); }
    // Check the frame and look for a select in one trip through the desktop host.
    expect(calls.filter(method => method === 'Runtime.evaluate')).toEqual(['Runtime.evaluate']);
    expect(await evaluate('document.title')).toBe('clicked');
    // A reply from a connection that does not host is refused.
    expect(await thrown(owner.call('browser.hostReply', { profile: 'default', messages: ['{}'] }))).toThrow('does not host');
  } finally {
    await Promise.all([host.close(), host.close()]);
  }
  // The app is gone: its tabs went with it, and the next one opens in the core's own browser.
  for (let i = 0; i < 50 && (await owner.call('browser.remoteStatus', { threadId })).tabs.length; i++) await Bun.sleep(50);
  expect((await owner.call('browser.remoteStatus', { threadId })).tabs).toEqual([]);
  await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  expect((await owner.call('browser.remoteStatus', { threadId })).tabs[0]!.view).toBeUndefined();
}, 150_000);

// Windows has no signal that freezes a process.
(process.platform === 'win32' ? test.skip : real)('a desktop host whose browser answers nothing, not even SIGTERM, still closes', async () => {
  const host = await fakeHost('shell', [], undefined, true);
  try {
    // Stopped in the group of the CI runner, it can take the whole runner down on macOS (docs/internals/ci.md): it leads its own.
    const group = Bun.spawnSync(['ps', '-o', 'pgid=', '-p', String(host.process.pid)]).stdout.toString().trim();
    expect(group).toBe(String(host.process.pid));
    host.process.kill('SIGSTOP');
    await host.close();
    expect(host.process.signalCode).toBe('SIGKILL');
  } finally { host.process.kill('SIGKILL'); }
}, 150_000);

real('a desktop host that cannot connect to the core removes its browser and temporary profile', async () => {
  await browserFixture.harness.server.stop();
  let host: { process: Bun.Subprocess; dir: string } | undefined;
  const spawn = Bun.spawn;
  const capture = spyOn(Bun, 'spawn').mockImplementation(((...args: unknown[]) => {
    const process = Reflect.apply(spawn, Bun, args) as Bun.Subprocess;
    const command = args[0];
    if (Array.isArray(command)) {
      const profile = command.find((arg: unknown) => typeof arg === 'string' && arg.startsWith('--user-data-dir=') && arg.includes('boite-host-')) as string | undefined;
      if (profile) host = { process, dir: profile.slice('--user-data-dir='.length) };
    }
    return process;
  }) as typeof Bun.spawn);
  try {
    expect(await thrown(fakeHost())).toThrow();
    expect(host).toBeDefined();
    expect(host!.process.exitCode).not.toBeNull();
    expect(existsSync(host!.dir)).toBe(false);
  } finally {
    capture.mockRestore();
    // The regression also cleans up the browser when run against the leaking fixture.
    if (host) {
      let socket: Cdp | undefined;
      const stuck = setTimeout(() => host!.process.kill('SIGKILL'), 10_000);
      try {
        if (host.process.exitCode === null) {
          socket = await Cdp.connect(await waitForEndpoint(host.dir, host.process.exited));
          await socket.send('Browser.close').catch(() => {});
        }
      } catch { /* the captured process still has its kill fallback */ }
      finally { await host.process.exited; clearTimeout(stuck); socket?.close(); }
      rmSync(host.dir, { recursive: true, force: true });
    }
  }
}, 150_000);

real('a viewer on another device watches and drives the tab, and hears it come and go', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  const { grant } = await owner.call('pairing.grant', {});
  const phone = await connect(harness.url, '', { grant, client: { name: 'pwa', version: 'test' } });
  try {
    expect(await thrown(phone.call('browser.remoteStatus', { threadId }))).toThrow('subscribe');
    await phone.call('threads.subscribe', { threadId });
    expect(await phone.call('browser.remoteStatus', { threadId })).toEqual({ live: false, tabs: [], available: true });
    // A cold browser start can take longer than the default wait on a slow runner.
    const shown = phone.next('browser.remoteChanged', event => event.threadId === threadId && event.live, 30_000);
    const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
    expect((await shown).tabs[0]).toMatchObject({ tabId, profile: 'default', active: true });
    expect(await thrown(phone.call('browser.command', { threadId, tabId, action: { kind: 'profile-switch', profile: 'private' } }))).toThrow('owner only');
    const frame = await picture(phone.call('browser.remoteFrame', { threadId }));
    expect(frame).toMatchObject({ tabId, title: 'Fixture', url: url() });
    // Asked for without a width, a frame has every pixel the browser drew: two for each CSS pixel on a GPU, one in software.
    expect(jpegSize(frame.base64)).toEqual({ width: frame.width * renderScale(), height: frame.height * renderScale() });
    await Bun.sleep(150);
    // A narrow viewer gets a frame no wider than it shows, of the same page.
    const small = await picture(phone.call('browser.remoteFrame', { threadId, tabId, maxWidth: 400, quality: 40 }));
    expect(jpegSize(small.base64).width).toBe(400);
    expect([small.width, small.height]).toEqual([frame.width, frame.height]);
    expect(await thrown(phone.call('browser.remoteInput', { threadId, frameId: 'unknown', input: { kind: 'key', key: 'Enter' } }))).toThrow('refresh');
    expect(await thrown(phone.call('browser.remoteInput', { threadId, frameId: small.id, input: { kind: 'tap', x: .5, y: .5, width: small.width + 1, height: small.height } }))).toThrow('viewport');
    // The button spans 100..300 × 100..180 CSS pixels.
    await phone.call('browser.remoteInput', { threadId, frameId: small.id, input: { kind: 'tap', x: 200 / small.width, y: 140 / small.height, width: small.width, height: small.height } });
    expect(await evaluate('document.title')).toBe('clicked');
    // The tab is the viewer's now: the agent's clicks and keys keep off it, its reads still answer, and its active tab stays.
    expect(await thrown(agent.call('browser.command', { threadId, tabId, action: { kind: 'press', key: 'Tab' } }))).toThrow(`the user is using browser tab ${tabId}`);
    expect(await thrown(agent.call('browser.command', { threadId, tabId, action: { kind: 'close' } }))).toThrow(`the user is using browser tab ${tabId}`);
    // Claiming to be the panel changes nothing: only the owner's own call is the user's.
    expect(await thrown(agent.call('browser.command', { threadId, tabId, action: { kind: 'close', manual: true } }))).toThrow(`the user is using browser tab ${tabId}`);
    expect((await agent.call('browser.command', { threadId, tabId, action: { kind: 'snapshot' } })).value).toBeDefined();
    // A computer's keyboard, mouse and clipboard: keys as key events, a paste, a selection read back.
    await Bun.sleep(150);
    let live = await picture(phone.call('browser.remoteFrame', { threadId, tabId }));
    // A frame takes input for 5 s; a viewer shows a newer one long before that, so this one does too.
    const current = async () => {
      if (Date.now() - live.at > 1500) { await Bun.sleep(150); live = await picture(phone.call('browser.remoteFrame', { threadId, tabId })); }
      return live.id;
    };
    const act = async (input: Parameters<typeof phone.call<'browser.remoteInput'>>[1]['input']) => phone.call('browser.remoteInput', { threadId, frameId: await current(), input });
    const selection = async () => phone.call('browser.remoteSelection', { threadId, frameId: await current() });
    const at = (x: number, y: number) => ({ x: x / live.width, y: y / live.height, width: live.width, height: live.height });
    await evaluate('window.keys = []; addEventListener("keydown", e => keys.push(e.key))');
    await act({ kind: 'tap', ...at(150, 230) });
    await act({ kind: 'press', keys: ['h', 'i', 'Space', 'A', 'x', 'Backspace'] });
    expect(await evaluate('document.querySelector("#name").value')).toBe('hi A');
    expect(await evaluate('keys.join(",")')).toBe('h,i, ,A,x,Backspace');
    await act({ kind: 'text', text: ' é\u{1F600} pasted' });
    expect(await evaluate('document.querySelector("#name").value')).toBe('hi A é\u{1F600} pasted');
    expect(await selection()).toEqual({ text: '', truncated: false });
    await act({ kind: 'select-all' });
    expect(await selection()).toEqual({ text: 'hi A é\u{1F600} pasted', truncated: false });
    // A double click selects the word under it, and a key replaces the selection.
    await act({ kind: 'tap', ...at(104, 230) });
    await act({ kind: 'tap', ...at(104, 230), count: 2 });
    expect((await selection()).text.trim()).toBe('hi');
    await act({ kind: 'press', keys: ['Delete'] });
    expect(String(await evaluate('document.querySelector("#name").value')).trim()).toBe('A é\u{1F600} pasted');
    // A drag selects page text; a password field's selection is never read.
    await act({ kind: 'drag', from: { x: 100 / live.width, y: 369 / live.height }, to: { x: 480 / live.width, y: 369 / live.height }, width: live.width, height: live.height });
    expect((await selection()).text).toBe('Select these words');
    // The viewer's own mouse, sent as it moves: the page sees each point of the path, hovering then held,
    // and a release on a frame newer than the press, as a captcha's puzzle piece needs.
    await evaluate('getSelection().removeAllRanges(); window.trail = []; addEventListener("mousemove", e => trail.push([e.buttons, Math.round(e.clientX)]))');
    await act({ kind: 'pointer', action: 'move', ...at(60, 369), buttons: 0 });
    await act({ kind: 'pointer', action: 'down', ...at(100, 369) });
    for (const x of [170, 260, 390]) await act({ kind: 'pointer', action: 'move', ...at(x, 369), buttons: 1 });
    await Bun.sleep(150);
    live = await picture(phone.call('browser.remoteFrame', { threadId, tabId }));
    await act({ kind: 'pointer', action: 'up', ...at(480, 369) });
    expect((await selection()).text).toBe('Select these words');
    expect(await evaluate('JSON.stringify(trail)')).toBe(JSON.stringify([[0, 60], [0, 100], [1, 170], [1, 260], [1, 390]]));
    expect(await thrown(act({ kind: 'pointer', action: 'move', ...at(10, 10), buttons: 2 as 1 }))).toThrow('buttons');
    // A held button is let go even after the viewer's frames expired, and when the viewer leaves mid-drag;
    // a release with nothing held still needs a live frame.
    await evaluate('getSelection().removeAllRanges(); window.ups = []; addEventListener("mouseup", e => ups.push(Math.round(e.clientX)))');
    const release = (frameId: string) => phone.call('browser.remoteInput', { threadId, frameId, input: { kind: 'pointer', action: 'up', ...at(10, 10) } });
    expect(await thrown(release('expired'))).toThrow('refresh');
    await act({ kind: 'pointer', action: 'down', ...at(100, 369) });
    await act({ kind: 'pointer', action: 'move', ...at(220, 369), buttons: 1 });
    await release('expired');
    expect(await evaluate('JSON.stringify(ups)')).toBe('[220]');
    // A press on selected text would start a native drag, which swallows the release.
    await evaluate('getSelection().removeAllRanges()');
    // A viewer that leaves holding the button, or while its press is still on the way, lets go of the page.
    const leave = async (x: number, pressing: boolean) => {
      const tablet = await connect(harness.url, '', { grant: (await owner.call('pairing.grant', {})).grant, client: { name: 'pwa', version: 'test' } });
      await tablet.call('threads.subscribe', { threadId });
      await Bun.sleep(150);
      const held = await picture(tablet.call('browser.remoteFrame', { threadId, tabId }));
      const count = Number(await evaluate('ups.length'));
      // A busy page holds the press's read of it while the viewer goes.
      if (pressing) await evaluate('setTimeout(() => { const t = Date.now(); while (Date.now() - t < 600); })');
      const press = tablet.call('browser.remoteInput', { threadId, frameId: held.id, input: { kind: 'pointer', action: 'down', x: x / held.width, y: 369 / held.height, width: held.width, height: held.height } });
      if (pressing) { void press.catch(() => {}); await Bun.sleep(100); } else await press;
      tablet.close();
      for (let i = 0; i < 50 && Number(await evaluate('ups.length')) <= count; i++) await Bun.sleep(100);
    };
    await leave(100, false);
    await leave(120, true);
    expect(await evaluate('JSON.stringify(ups)')).toBe('[220,100,120]');
    // A viewer that switches tabs mid-drag lets go on the tab it pressed, not on the one it shows now.
    await act({ kind: 'pointer', action: 'down', ...at(140, 369) });
    const other = (await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } })).tabId;
    await evaluate('window.ups = []; addEventListener("mouseup", e => ups.push(Math.round(e.clientX)))', other);
    await Bun.sleep(150);
    const onOther = await picture(phone.call('browser.remoteFrame', { threadId, tabId: other }));
    await phone.call('browser.remoteInput', { threadId, frameId: onOther.id, input: { kind: 'pointer', action: 'up', x: 300 / onOther.width, y: 369 / onOther.height, width: onOther.width, height: onOther.height } });
    expect(await evaluate('JSON.stringify(ups)', other)).toBe('[]');
    // The viewer just drove it, so the panel's ×, not the agent, closes it.
    await owner.call('browser.command', { threadId, tabId: other, action: { kind: 'close', manual: true } });
    expect(await evaluate('JSON.stringify(ups)', tabId)).toBe('[220,100,120,140]');
    await evaluate('document.querySelector("#name").type = "password"');
    await act({ kind: 'tap', ...at(150, 230) });
    await act({ kind: 'select-all' });
    expect(await evaluate('document.querySelector("#name").selectionEnd > 0')).toBe(true);
    expect(await selection()).toEqual({ text: '', truncated: false });
    expect(await thrown(act({ kind: 'press', keys: ['Hyper+a'] }))).toThrow('remote press');
    expect(await thrown(phone.call('browser.remoteSelection', { threadId, frameId: 'unknown' }))).toThrow('refresh');
    expect(await thrown(phone.call('browser.remoteInput', { threadId, frameId: small.id, input: { kind: 'navigate', url: 'javascript:alert(1)' } }))).toThrow('HTTP');
    // A viewer never gets the agent's own command, which can run scripts.
    expect(await thrown(phone.call('browser.command', { threadId, action: { kind: 'evaluate', expression: '1' } }))).toThrow();
    const gone = phone.next('browser.remoteChanged', event => event.threadId === threadId && !event.live, 30_000);
    await owner.call('threads.archive', { threadId });
    expect((await gone).tabs).toEqual([]);
  } finally { phone.close(); }
}, 150_000);

real('a tap on a <select> answers its options for the viewer to draw, since Chrome draws its own list outside every frame', async () => {
  const { owner, agent, threadId } = browserFixture;
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  await owner.call('threads.subscribe', { threadId });
  const frame = await picture(owner.call('browser.remoteFrame', { threadId, tabId }));
  await evaluate('window.changes = []; document.querySelector("#day").addEventListener("change", e => changes.push(e.target.value))', tabId);
  // The list spans 100..220 × 420..452 CSS pixels.
  const on = { x: 160 / frame.width, y: 436 / frame.height, width: frame.width, height: frame.height };
  const reply = await owner.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'tap', ...on } });
  expect(reply.picker).toMatchObject({ selected: 1, options: [{ label: '1' }, { label: '20' }, { label: '21', disabled: true }, { label: '22', hidden: true }, { label: 'Thirty', group: 'Late' }] });
  const rect = reply.picker!.rect;
  expect([rect.x * frame.width, rect.y * frame.height, rect.width * frame.width, rect.height * frame.height].map(Math.round)).toEqual([100, 420, 120, 32]);
  expect(await evaluate('document.activeElement.id', tabId)).toBe('day');
  expect(await thrown(owner.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'choose', ...on, index: 2, label: '21' } }))).toThrow('option');
  // A list the page rewrote while the viewer showed it: the option at that index reads otherwise.
  await evaluate('document.querySelector("#day").options[0].text = "Zero"', tabId);
  expect(await thrown(owner.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'choose', ...on, index: 0, label: '1' } }))).toThrow('the list changed');
  await owner.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'choose', ...on, index: 4, label: 'Thirty' } });
  expect(await evaluate('[document.querySelector("#day").value, changes.join()]', tabId)).toEqual(['30', '30']);
  // Anywhere else a tap stays a click.
  expect(await owner.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'tap', x: 200 / frame.width, y: 140 / frame.height, width: frame.width, height: frame.height } })).toEqual({ ok: true });
  expect(await evaluate('document.title', tabId)).toBe('clicked');
}, 150_000);

real('a viewer of a still page gets no new picture until the page draws, and the frame it holds stays usable', async () => {
  const { owner, agent, threadId } = browserFixture;
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  await owner.call('threads.subscribe', { threadId });
  // A shrunk frame: Chrome scaled a captured clip differently on each capture, so a still page never looked still.
  let held = await picture(owner.call('browser.remoteFrame', { threadId, tabId, maxWidth: 400 }));
  expect(jpegSize(held.base64).width).toBe(400);
  // The core refuses a viewer's requests closer than 120 ms apart, and a running screencast answers the first one faster.
  await Bun.sleep(150);
  // Chrome on macOS draws the freshly loaded page once more: the viewer holds the picture after which nothing comes.
  for (let settle = 0; settle < 10; settle++) {
    const next = await owner.call('browser.remoteFrame', { threadId, tabId, maxWidth: 400, after: held.id });
    if ('unchanged' in next) break;
    held = next;
    await Bun.sleep(150);
  }
  const started = Date.now();
  for (let i = 0; i < 6; i++) {
    expect(await owner.call('browser.remoteFrame', { threadId, tabId, maxWidth: 400, after: held.id })).toMatchObject({ unchanged: true, id: held.id, tabId });
  }
  // Six answers, each after a second of waiting: past the 5 s a frame is valid for input when nobody refreshes it.
  expect(Date.now() - started).toBeGreaterThan(5000);
  await owner.call('browser.remoteInput', { threadId, frameId: held.id, input: { kind: 'tap', x: 200 / held.width, y: 140 / held.height, width: held.width, height: held.height } });
  expect(await evaluate('document.title')).toBe('clicked');
  // The click drew the pressed button and back; the next picture shows the page as it now is.
  await evaluate('document.body.style.background = "rgb(200, 30, 30)"');
  let shown = held.id, base64 = held.base64;
  const until = Date.now() + 3000;
  while (base64 === held.base64 && Date.now() < until) {
    const next = await owner.call('browser.remoteFrame', { threadId, tabId, maxWidth: 400, after: shown });
    if (!('unchanged' in next)) { shown = next.id; base64 = next.base64; }
    await Bun.sleep(150);
  }
  expect(base64).not.toBe(held.base64);
}, 150_000);

real('two viewers of one tab each get frames as wide and as light as they asked', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/moving') } });
  await owner.call('threads.subscribe', { threadId });
  const { grant } = await owner.call('pairing.grant', {});
  const phone = await connect(harness.url, '', { grant, client: { name: 'pwa', version: 'test' } });
  try {
    await phone.call('threads.subscribe', { threadId });
    // The desktop panel and a phone on a slow link watch the same tab at once.
    for (let round = 0; round < 3; round++) {
      const [wide, narrow] = await Promise.all([
        picture(owner.call('browser.remoteFrame', { threadId, tabId, maxWidth: 800, quality: 80 })),
        picture(phone.call('browser.remoteFrame', { threadId, tabId, maxWidth: 400, quality: 30 })),
      ]);
      expect(jpegSize(wide.base64).width).toBe(800);
      expect(jpegSize(narrow.base64).width).toBe(400);
      // A quarter of the pixels at a lower quality: far fewer bytes, whatever the other viewer asked.
      expect(narrow.base64.length * 2).toBeLessThan(wide.base64.length);
      await Bun.sleep(150);
    }
  } finally { phone.close(); }
}, 150_000);

real('a recording keeps every picture of a page that draws slower than the take', async () => {
  const { agent, threadId } = browserFixture;
  // Skipping every second picture leaves half of them, plus the one that opens the take: 5.2 a second of 10, 1.6 of 2.5.
  // An encoder that falls behind drops pictures by design, down to 1.9 a second of 10 on a loaded Intel macOS runner,
  // where a page at 10 would measure the runner. Of 2.5 that runner kept 1.98 at worst, so macOS sees that skip too.
  const { hz, least } = process.platform === 'darwin' ? { hz: 2.5, least: 1.8 } : { hz: 10, least: 6 };
  await agent.call('browser.command', { threadId, action: { kind: 'open', url: url(`/ticking?hz=${hz}`) } });
  await agent.call('browser.command', { threadId, action: { kind: 'recording-start' } });
  await Bun.sleep(5000);
  const { recording, tabId } = await agent.call('browser.command', { threadId, action: { kind: 'recording-stop' } });
  const rate = (recording!.frames ?? 0) / (recording!.durationMs / 1000);
  expect(rate).toBeGreaterThan(least);
  await agent.call('browser.command', { threadId, tabId, action: { kind: 'recording-discard', recordingId: recording!.id } });
}, 150_000);

real('a take stopped as soon as it starts still holds a video', async () => {
  const { agent, threadId } = browserFixture;
  await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/moving') } });
  await agent.call('browser.command', { threadId, action: { kind: 'recording-start' } });
  const { recording, tabId } = await agent.call('browser.command', { threadId, action: { kind: 'recording-stop' } });
  expect(recording).toMatchObject({ mime: 'video/mp4', reason: 'stopped' });
  const { value } = await agent.call('browser.command', { threadId, tabId, action: { kind: 'recording-read', recordingId: recording!.id, offset: 0, maxBytes: 1024 } });
  expect(Buffer.from((value as { base64: string }).base64, 'base64').subarray(4, 8).toString()).toBe('ftyp');
  await agent.call('browser.command', { threadId, tabId, action: { kind: 'recording-discard', recordingId: recording!.id } });
}, 60_000);

real('a recording is an MP4 made in the browser itself, and one left running when the turn ends is thrown away', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/moving') } });
  const beforeStart = Date.now();
  await agent.call('browser.command', { threadId, action: { kind: 'recording-start' } });
  const afterStart = Date.now();
  expect(await thrown(agent.call('browser.command', { threadId, action: { kind: 'recording-start' } }))).toThrow('already running');
  // A slow encoder drops frames by design: 20 to 30 a second on an idle machine, 2 on a loaded Intel macOS runner.
  // The take lasts 4 s, then until it has drawn more than 10; a take that draws nothing still fails at the deadline.
  await Bun.sleep(4000);
  let drawn = await harness.core.browser.recordedFrames(tabId!);
  for (const deadline = Date.now() + 60_000; drawn <= 10 && Date.now() < deadline; drawn = await harness.core.browser.recordedFrames(tabId!)) await Bun.sleep(250);
  const beforeStop = Date.now();
  const { recording } = await agent.call('browser.command', { threadId, action: { kind: 'recording-stop' } });
  const afterStop = Date.now();
  expect(recording).toMatchObject({ mime: 'video/mp4', codec: 'h264', reason: 'stopped', frameRate: 30 });
  expect(recording!.bytes).toBeGreaterThan(1000);
  expect(recording!.frames).toBeGreaterThanOrEqual(drawn);
  expect(recording!.frames).toBeGreaterThan(10);
  // The take lasted from its start to its stop, as the calls around them saw it.
  expect(recording!.durationMs).toBeGreaterThanOrEqual(beforeStop - afterStart);
  expect(recording!.durationMs).toBeLessThanOrEqual(afterStop - beforeStart);
  const chunk = (await agent.call('browser.command', { threadId, tabId, action: { kind: 'recording-read', recordingId: recording!.id, offset: 0, maxBytes: 1024 } })).value as { base64: string; nextOffset: number; done: boolean };
  expect(Buffer.from(chunk.base64, 'base64').subarray(4, 8).toString()).toBe('ftyp');
  expect(chunk).toMatchObject({ nextOffset: 1024, done: false });
  await agent.call('browser.command', { threadId, tabId, action: { kind: 'recording-discard', recordingId: recording!.id } });
  await agent.call('browser.command', { threadId, action: { kind: 'recording-start' } });
  const finished = owner.next('turn.finished', row => row.threadId === threadId, 10_000);
  await owner.call('turns.start', { threadId, prompt: 'hello' });
  await finished; await Bun.sleep(300);
  expect(await thrown(agent.call('browser.command', { threadId, action: { kind: 'recording-stop' } }))).toThrow('discarded');
}, 150_000);
