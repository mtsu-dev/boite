import { expect, spyOn, test } from 'bun:test';
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { Cdp } from '../src/browser/cdp.ts';
import { gpuArgs, renderScale, waitForEndpoint } from '../src/browser/chromium.ts';
import { createBrowserFixture, jpegSize, seen } from './browser/fixture.ts';
import { thrown } from './settle.ts';

const browserFixture = createBrowserFixture();
const { real, url, evaluate, fakeHost } = browserFixture;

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
    const frame = await seen(owner, { threadId });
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
