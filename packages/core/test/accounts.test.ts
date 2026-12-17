import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, spyOn, test } from 'bun:test';
import type { CoreClient } from '../src/client.ts';
import { Core } from '../src/core.ts';
import { assertDriverRunnable, setDriver } from '../src/drivers/index.ts';
import { withQuotaProbe } from '../src/quotas.ts';
import { startTestCore, waitFor } from './harness.ts';
import type { TestCore } from './harness.ts';
import { thrown } from './settle.ts';
import { countEvents } from './event-count.ts';

const ECHO_LOGIN_SCRIPT = fileURLToPath(new URL('../src/providers/shipped/echo-login.ts', import.meta.url));
// A Claude login may be in the macOS Keychain or Windows Credential Manager, so a missing file proves nothing there.
const CLAUDE_WITHOUT_SESSION_FILE = process.platform === 'darwin' || process.platform === 'win32' ? 'unknown' : 'unauthenticated';

/**
 * The shipped echo provider needs no login (`auth.kind` is "none"), so it can
 * never be unauthenticated. This user descriptor is the same fake agent with a
 * session file to earn: it is what the login flow is proved on, and it drives
 * the same script `echo.json` names.
 */
async function addLoginProvider(harness: TestCore, client: CoreClient): Promise<string> {
  const dir = join(harness.dataDir, 'providers');
  mkdirSync(dir, { recursive: true });
  writeFileSync(
    join(dir, 'echo-auth.json'),
    JSON.stringify({
      id: 'echo-auth',
      schemaVersion: 1,
      name: 'Echo with a login',
      shortName: 'EchoAuth',
      protocol: 'echo',
      roots: ['{isolationDir}'],
      profiles: {
        windows: { detect: {}, executable: [], isolation: { BOITE_ECHO_CONFIG_DIR: '{isolationDir}' } },
        linux: { detect: {}, executable: [], isolation: { BOITE_ECHO_CONFIG_DIR: '{isolationDir}' } },
        macos: { detect: {}, executable: [], isolation: { BOITE_ECHO_CONFIG_DIR: '{isolationDir}' } },
      },
      auth: { kind: 'oauth-cli', session: ['.credentials.json'] },
      login: { command: ['bun', ECHO_LOGIN_SCRIPT] },
      models: [{ id: 'echo', name: 'Echo', default: true }],
      capabilities: {
        approvals: true,
        hooks: false,
        checkpoint: false,
        images: false,
        planMode: false,
        resume: true,
      },
    }),
    'utf8',
  );
  const loaded = await client.call('providers.reload', {});
  expect(loaded.rejected).toEqual([]);
  expect(loaded.loaded.some((provider) => provider.id === 'echo-auth')).toBe(true);
  return 'echo-auth';
}

/** An isolated account of `providerId` with a session file, checked signed in. */
async function signedIn(client: CoreClient, providerId: string, label: string) {
  const account = await client.call('accounts.add', { providerId, label });
  writeFileSync(join(account.isolationDir ?? '', '.credentials.json'), '{"fake":true}', 'utf8');
  expect((await client.call('accounts.check', { accountId: account.id })).status).toBe('ok');
  return account;
}

let harness: TestCore;

beforeEach(async () => {
  harness = await startTestCore();
});

afterEach(async () => {
  await harness.stop();
});

describe('accounts', () => {
  test('removing an account stops discovery processes that still use its directory', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const account = await client.call('accounts.add', { providerId, label: 'Failed account' });
    const restore = setDriver('echo', {
      protocol: 'echo',
      startTurn: () => { throw new Error('not a turn'); },
      probe: async ctx => {
        const child = ctx.spawnChild(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], { cwd: account.isolationDir! });
        await new Promise<void>(resolve => child.once('close', () => resolve()));
        return { models: [], probedAt: Date.now() };
      },
    });
    const probing = client.call('providers.probe', { providerId, accountId: account.id }).then(() => 'completed', () => 'refused');
    try {
      await waitFor(() => harness.core.procs.liveCount(`probe:${providerId}:${account.id}`) === 1);
      await client.call('accounts.remove', { accountId: account.id });
      expect(harness.core.procs.liveCount(`probe:${providerId}:${account.id}`)).toBe(0);
      expect(await probing).toBe('refused');
      expect(existsSync(account.isolationDir!)).toBe(false);
    } finally {
      await harness.core.procs.stopAndWait(`probe:${providerId}:${account.id}`);
      restore();
    }
  });

  test('removing an account stops its quota reads and resets, and waits for them, before deleting its directory', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const account = await client.call('accounts.add', { providerId, label: 'Quota account' });
    const owners = [`quota:${account.id}`, `quota-reset:${account.id}`];
    const settled: string[] = [];
    const reads = [false, true].map(reset => withQuotaProbe(harness.core, harness.core.accounts.require(account.id), 'echo', async ctx => {
      const child = ctx.spawnChild(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], { cwd: account.isolationDir! });
      await new Promise<void>(resolve => child.once('close', () => resolve()));
      // The read notices its process died and would start the next one.
      ctx.spawnChild(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], { cwd: account.isolationDir! });
      return 'read';
    }, reset).then(() => settled.push('completed'), () => settled.push('refused')));
    try {
      await waitFor(() => owners.every(owner => harness.core.procs.liveCount(owner) === 1));
      // A quota child runs the executable a turn would: it holds the install lease like one.
      expect(harness.core.providers.installs.leaseCount(providerId)).toBe(2);
      await client.call('accounts.remove', { accountId: account.id });
      expect(settled).toEqual(['refused', 'refused']);
      expect(owners.map(owner => harness.core.procs.liveCount(owner))).toEqual([0, 0]);
      expect(harness.core.providers.installs.leaseCount(providerId)).toBe(0);
      expect(existsSync(account.isolationDir!)).toBe(false);
    } finally {
      for (const owner of owners) await harness.core.procs.stopAndWait(owner);
      await Promise.all(reads);
    }
  });

  test('an account whose quota read could not be stopped is not removed until it stops', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const account = await client.call('accounts.add', { providerId, label: 'Quota account' });
    const owner = `quota:${account.id}`;
    const realStop = harness.core.procs.stopAndWait.bind(harness.core.procs);
    // The backend refuses to stop this owner's processes, as a timeout or a refused job would.
    const stop = spyOn(harness.core.procs, 'stopAndWait').mockImplementation(async (threadId) => {
      if (threadId === owner) throw new Error(`processes of ${owner} did not exit within five seconds`);
      return realStop(threadId);
    });
    const read = withQuotaProbe(harness.core, harness.core.accounts.require(account.id), 'echo', async ctx => {
      const child = ctx.spawnChild(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], { cwd: account.isolationDir! });
      await new Promise<void>(resolve => child.once('close', () => resolve()));
      return 'read';
    }, false).catch(() => 'refused');
    try {
      await waitFor(() => harness.core.procs.liveCount(owner) === 1);
      expect(await thrown(client.call('accounts.remove', { accountId: account.id }))).toThrow(`processes of ${owner} did not stop`);
      expect(existsSync(account.isolationDir!)).toBe(true);
      expect((await client.call('accounts.list', {})).some(listed => listed.id === account.id)).toBe(true);
      // Once its processes stop, the account goes.
      stop.mockRestore();
      await client.call('accounts.remove', { accountId: account.id });
      expect(existsSync(account.isolationDir!)).toBe(false);
    } finally {
      stop.mockRestore();
      await realStop(owner);
      await read;
    }
  });

  test.skipIf(process.platform !== 'linux')('a quota read whose descendant keeps its pipes open still finishes and releases the account', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const account = await client.call('accounts.add', { providerId, label: 'Leaky quota' });
    let descendant = 0;
    const started = Date.now();
    try {
      const read = await withQuotaProbe(harness.core, harness.core.accounts.require(account.id), 'echo', async ctx => {
        // The descendant leaves the child's process group and inherits its stdout, so `close` never comes while it lives.
        const child = ctx.spawnChild('/bin/sh', ['-c', 'setsid sleep 20 & echo $!; exit 0']);
        descendant = Number(await new Promise<string>(resolve => child.stdout.once('data', chunk => resolve(String(chunk).trim()))));
        return 'read';
      });
      expect(read).toBe('read');
      expect(Date.now() - started).toBeLessThan(10_000);
      expect(harness.core.providers.installs.leaseCount(providerId)).toBe(0);
    } finally {
      if (descendant > 0) try { process.kill(descendant); } catch { /* already gone */ }
    }
  }, 20_000);

  test('piped sign-in links and output contain no terminal control sequences', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const script = join(harness.dataDir, 'colored-login.ts');
    writeFileSync(script, `console.log('\\x1b[4mhttps://example.invalid/device\\x1b[0m');`);
    harness.core.providers.require(providerId).login = { command: [process.execPath, script] };
    const account = await client.call('accounts.add', { providerId, label: 'Colored login' });
    const line = client.next('account.login', event => event.accountId === account.id && event.url !== null);
    await client.call('accounts.login', { accountId: account.id });
    expect(await line).toMatchObject({ url: 'https://example.invalid/device', output: 'https://example.invalid/device' });
  });

  test('a refused Claude sign-in releases the account without waiting for an auth check', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const descriptor = harness.core.providers.require(providerId);
    descriptor.protocol = 'claude-sdk';
    const login = join(harness.dataDir, 'refused-login.ts');
    const status = join(harness.dataDir, 'waiting-status.ts');
    writeFileSync(login, "console.error('Sign-in denied'); process.exit(1);");
    writeFileSync(status, 'setInterval(() => {}, 1000);');
    descriptor.login = { command: [process.execPath, login] };
    for (const profile of Object.values(descriptor.profiles)) {
      if (profile) { profile.executable = [{ kind: 'file', value: process.execPath }]; profile.launch = { args: [status] }; }
    }
    const account = await client.call('accounts.add', { providerId, label: 'Refused login' });
    const finished = client.next('account.login', event => event.accountId === account.id && event.state === 'failed', 5000);
    await client.call('accounts.login', { accountId: account.id });
    expect(await finished).toMatchObject({ output: 'Sign-in denied', exitCode: 1 });
    expect(await client.call('accounts.logins', {})).toEqual([]);
    await client.call('accounts.remove', { accountId: account.id });
    expect(existsSync(account.isolationDir!)).toBe(false);
    expect(harness.core.providers.installs.leaseCount(providerId)).toBe(0);
  });

  test('a fresh check that a reload overtakes with a new setup answers for that setup, not the one it started under', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const descriptor = harness.core.providers.require(providerId);
    descriptor.protocol = 'claude-sdk';
    const gate = join(harness.dataDir, 'old-setup-may-answer');
    const old = join(harness.dataDir, 'old-auth-status.ts');
    const next = join(harness.dataDir, 'new-auth-status.ts');
    writeFileSync(old, `while (!(await Bun.file(${JSON.stringify(gate)}).exists())) await Bun.sleep(10);\nconsole.log(JSON.stringify({ loggedIn: true, email: 'old@example.com' }));`);
    writeFileSync(next, `console.log(JSON.stringify({ loggedIn: true, email: 'new@example.com' }));`);
    for (const profile of Object.values(descriptor.profiles)) {
      if (profile) { profile.executable = [{ kind: 'path', value: 'bun' }]; profile.launch = { args: [old] }; }
    }
    const account = await client.call('accounts.add', { providerId, label: 'Claude check' });
    const checked = client.call('accounts.check', { accountId: account.id, refresh: true });
    await waitFor(() => harness.core.procs.liveCount(`check:${account.id}`) > 0);
    // What a reload that passed leaves: the registry holds a new descriptor whose program answers for another login.
    const changed = structuredClone(descriptor);
    for (const profile of Object.values(changed.profiles)) if (profile) profile.launch = { args: [next] };
    const entries = (harness.core.providers as unknown as { entries: Map<string, { descriptor: typeof descriptor }> }).entries;
    entries.set(providerId, { ...entries.get(providerId)!, descriptor: changed });
    writeFileSync(gate, '');
    expect(await checked).toMatchObject({ status: 'ok', identity: 'new@example.com' });
    expect(harness.core.accounts.list().find((entry) => entry.id === account.id)?.identity).toBe('new@example.com');
  });

  test('a fresh check that ends while a reload that then fails holds a new setup answers for the setup that stays', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const providers = harness.core.providers;
    const descriptor = providers.require(providerId);
    descriptor.protocol = 'claude-sdk';
    const gate = join(harness.dataDir, 'old-setup-may-answer');
    const old = join(harness.dataDir, 'old-auth-status.ts');
    const next = join(harness.dataDir, 'new-auth-status.ts');
    writeFileSync(old, `while (!(await Bun.file(${JSON.stringify(gate)}).exists())) await Bun.sleep(10);\nconsole.log(JSON.stringify({ loggedIn: true, email: 'old@example.com' }));`);
    writeFileSync(next, `console.log(JSON.stringify({ loggedIn: true, email: 'new@example.com' }));`);
    for (const profile of Object.values(descriptor.profiles)) {
      if (profile) { profile.executable = [{ kind: 'path', value: 'bun' }]; profile.launch = { args: [old] }; }
    }
    const account = await client.call('accounts.add', { providerId, label: 'Claude check' });
    const checked = client.call('accounts.check', { accountId: account.id, refresh: true });
    await waitFor(() => harness.core.procs.liveCount(`check:${account.id}`) > 0);
    // A reload reads a setup whose program answers for another login, then holds until its version reads fail.
    const load = providers.load.bind(providers);
    const settle = providers.settle.bind(providers);
    let armed = false;
    let fail: ((error: Error) => void) | undefined;
    spyOn(providers, 'settle').mockImplementation(() => {
      if (!armed) return settle();
      armed = false;
      return new Promise<void>((_, reject) => { fail = reject; });
    });
    spyOn(providers, 'load').mockImplementation(() => {
      armed = true;
      const loaded = load();
      const read = providers.require(providerId);
      read.protocol = 'claude-sdk';
      for (const profile of Object.values(read.profiles)) if (profile) { profile.executable = [{ kind: 'path', value: 'bun' }]; profile.launch = { args: [next] }; }
      return loaded;
    });
    const reloaded = client.call('providers.reload', {}).then(() => 'passed', () => 'failed');
    await waitFor(() => fail !== undefined);
    // The check fails the reload only once it waits on it, or once it answered without waiting.
    const between = spyOn(providers, 'betweenReloads');
    let settled = false;
    void checked.finally(() => { settled = true; });
    writeFileSync(gate, '');
    await waitFor(() => between.mock.calls.length > 0 || settled);
    fail!(new Error('the version read failed'));
    expect(await reloaded).toBe('failed');
    expect(await checked).toMatchObject({ status: 'ok', identity: 'old@example.com' });
    expect(harness.core.accounts.list().find((entry) => entry.id === account.id)?.identity).toBe('old@example.com');
  });

  test('a fresh check is judged and stored in the step that waited for no reload, so none can start in between', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const providers = harness.core.providers;
    const descriptor = providers.require(providerId);
    descriptor.protocol = 'claude-sdk';
    const script = join(harness.dataDir, 'claude-auth-status.ts');
    writeFileSync(script, `console.log(JSON.stringify({ loggedIn: true, email: 'work@example.com' }));`);
    for (const profile of Object.values(descriptor.profiles)) {
      if (profile) { profile.executable = [{ kind: 'path', value: 'bun' }]; profile.launch = { args: [script] }; }
    }
    const account = await client.call('accounts.add', { providerId, label: 'Claude check' });
    // Whether a write runs inside a step `betweenReloads` gave: past its synchronous part, a reload may already have begun.
    let inside = false;
    const between = providers.betweenReloads.bind(providers);
    spyOn(providers, 'betweenReloads').mockImplementation(<T,>(write: () => T) => between(() => {
      inside = true;
      try { return write(); } finally { inside = false; }
    }));
    const stored: boolean[] = [];
    const put = harness.core.journal.putAccount.bind(harness.core.journal);
    spyOn(harness.core.journal, 'putAccount').mockImplementation((next) => {
      if (next.id === account.id) stored.push(inside);
      return put(next);
    });
    expect(await client.call('accounts.check', { accountId: account.id, refresh: true })).toMatchObject({ status: 'ok', identity: 'work@example.com' });
    expect(stored).toEqual([true]);
  });

  test('a fresh check whose answer waits on a reload keeps a sign-in refusal the agent recorded meanwhile', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const providers = harness.core.providers;
    const gate = join(harness.dataDir, 'check-may-answer');
    const script = join(harness.dataDir, 'gated-auth-status.ts');
    writeFileSync(script, `while (!(await Bun.file(${JSON.stringify(gate)}).exists())) await Bun.sleep(10);\nconsole.log(JSON.stringify({ loggedIn: true, email: 'work@example.com' }));`);
    const asClaude = (descriptor: ReturnType<typeof providers.require>): void => {
      descriptor.protocol = 'claude-sdk';
      for (const profile of Object.values(descriptor.profiles)) if (profile) { profile.executable = [{ kind: 'path', value: 'bun' }]; profile.launch = { args: [script] }; }
    };
    asClaude(providers.require(providerId));
    const account = await client.call('accounts.add', { providerId, label: 'Claude check' });
    const checked = client.call('accounts.check', { accountId: account.id, refresh: true });
    await waitFor(() => harness.core.procs.liveCount(`check:${account.id}`) > 0);
    // A reload that reads the same setup holds, so the agent's answer waits for it.
    const load = providers.load.bind(providers);
    const settle = providers.settle.bind(providers);
    let armed = false;
    let pass: (() => void) | undefined;
    spyOn(providers, 'settle').mockImplementation(() => {
      if (!armed) return settle();
      armed = false;
      return new Promise<void>((resolve) => { pass = resolve; });
    });
    spyOn(providers, 'load').mockImplementation(() => { armed = true; const loaded = load(); asClaude(providers.require(providerId)); return loaded; });
    const reloaded = client.call('providers.reload', {});
    await waitFor(() => pass !== undefined);
    writeFileSync(gate, '');
    await waitFor(() => harness.core.procs.liveCount(`check:${account.id}`) === 0);
    harness.core.accounts.authenticationFailed(account.id);
    pass!();
    await reloaded;
    expect((await checked).status).toBe('unauthenticated');
    expect(harness.core.journal.getSetting(`account-auth-rejected:${account.id}`)).toBe(true);
  });

  test('a fresh check overtaken by the gateway starting to serve its agent answers as the gateway does', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const descriptor = harness.core.providers.require(providerId);
    descriptor.protocol = 'claude-sdk';
    const gate = join(harness.dataDir, 'check-may-answer');
    const script = join(harness.dataDir, 'gated-auth-status.ts');
    writeFileSync(script, `while (!(await Bun.file(${JSON.stringify(gate)}).exists())) await Bun.sleep(10);\nconsole.log(JSON.stringify({ loggedIn: false }));`);
    for (const profile of Object.values(descriptor.profiles)) if (profile) { profile.executable = [{ kind: 'path', value: 'bun' }]; profile.launch = { args: [script] }; }
    const account = await client.call('accounts.add', { providerId, label: 'Claude check' });
    const checked = client.call('accounts.check', { accountId: account.id, refresh: true });
    await waitFor(() => harness.core.procs.liveCount(`check:${account.id}`) > 0);
    await client.call('settings.set', { subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: 'http://127.0.0.1:9/v1', dashboardUrl: 'http://127.0.0.1:9/admin/#quotas' } });
    await waitFor(() => harness.core.accounts.require(account.id).status === 'ok');
    writeFileSync(gate, '');
    expect((await checked).status).toBe('ok');
    expect(harness.core.accounts.require(account.id).status).toBe('ok');
  });

  test('the check that ends a sign-in is newer than a refusal a turn recorded while it ran', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const descriptor = harness.core.providers.require(providerId);
    descriptor.protocol = 'claude-sdk';
    const gate = join(harness.dataDir, 'check-may-answer');
    const script = join(harness.dataDir, 'gated-auth-status.ts');
    writeFileSync(script, `while (!(await Bun.file(${JSON.stringify(gate)}).exists())) await Bun.sleep(10);\nconsole.log(JSON.stringify({ loggedIn: true, email: 'work@example.com' }));`);
    for (const profile of Object.values(descriptor.profiles)) if (profile) { profile.executable = [{ kind: 'path', value: 'bun' }]; profile.launch = { args: [script] }; }
    const account = await client.call('accounts.add', { providerId, label: 'Claude check' });
    const signedIn = harness.core.accounts.verify(account.id, true);
    await waitFor(() => harness.core.procs.liveCount(`check:${account.id}`) > 0);
    // A turn started on the credentials from before the sign-in is refused meanwhile.
    harness.core.accounts.authenticationFailed(account.id);
    writeFileSync(gate, '');
    expect(await signedIn).toMatchObject({ status: 'ok', identity: 'work@example.com' });
    expect(harness.core.journal.getSetting(`account-auth-rejected:${account.id}`)).not.toBe(true);
  });

  test('the check that ends a sign-in keeps a refusal recorded after the agent answered', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const providers = harness.core.providers;
    const gate = join(harness.dataDir, 'check-may-answer');
    const script = join(harness.dataDir, 'gated-auth-status.ts');
    writeFileSync(script, `while (!(await Bun.file(${JSON.stringify(gate)}).exists())) await Bun.sleep(10);\nconsole.log(JSON.stringify({ loggedIn: true, email: 'work@example.com' }));`);
    const asClaude = (descriptor: ReturnType<typeof providers.require>): void => {
      descriptor.protocol = 'claude-sdk';
      for (const profile of Object.values(descriptor.profiles)) if (profile) { profile.executable = [{ kind: 'path', value: 'bun' }]; profile.launch = { args: [script] }; }
    };
    asClaude(providers.require(providerId));
    const account = await client.call('accounts.add', { providerId, label: 'Claude check' });
    const signedIn = harness.core.accounts.verify(account.id, true);
    await waitFor(() => harness.core.procs.liveCount(`check:${account.id}`) > 0);
    // A reload that reads the same setup holds, so the agent's answer waits for it.
    const load = providers.load.bind(providers);
    const settle = providers.settle.bind(providers);
    let armed = false;
    let pass: (() => void) | undefined;
    spyOn(providers, 'settle').mockImplementation(() => {
      if (!armed) return settle();
      armed = false;
      return new Promise<void>((resolve) => { pass = resolve; });
    });
    spyOn(providers, 'load').mockImplementation(() => { armed = true; const loaded = load(); asClaude(providers.require(providerId)); return loaded; });
    const reloaded = client.call('providers.reload', {});
    await waitFor(() => pass !== undefined);
    const between = spyOn(providers, 'betweenReloads');
    writeFileSync(gate, '');
    // Once the check waits on the reload, the agent has answered.
    await waitFor(() => between.mock.calls.length > 0);
    // A turn on the new login is refused after that answer: that is the newer word.
    harness.core.accounts.authenticationFailed(account.id);
    pass!();
    await reloaded;
    expect((await signedIn).status).toBe('unauthenticated');
    expect(harness.core.journal.getSetting(`account-auth-rejected:${account.id}`)).toBe(true);
  });

  test('a Codex check that ends a sign-in keeps a refusal recorded once Codex answered, while its process still closes', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const descriptor = harness.core.providers.require(providerId);
    descriptor.protocol = 'codex-appserver';
    const answered = join(harness.dataDir, 'codex-answered');
    const gate = join(harness.dataDir, 'codex-may-close');
    const server = join(harness.dataDir, 'slow-close-codex.ts');
    // Answers `account/read`; once its input closes it still waits on a gate before it exits.
    writeFileSync(server, `import { existsSync } from 'node:fs';
const out = (payload: unknown) => process.stdout.write(JSON.stringify(payload) + '\\n');
const decoder = new TextDecoder();
let buffer = '';
for await (const chunk of Bun.stdin.stream()) {
  buffer += decoder.decode(chunk, { stream: true });
  for (let at = buffer.indexOf('\\n'); at >= 0; at = buffer.indexOf('\\n')) {
    const message = JSON.parse(buffer.slice(0, at));
    buffer = buffer.slice(at + 1);
    if (message.method === 'initialize') out({ id: message.id, result: {} });
    if (message.method === 'account/read') out({ id: message.id, result: { account: { type: 'chatgpt', email: 'work@example.com' }, requiresOpenaiAuth: true } });
  }
}
while (!existsSync(${JSON.stringify(gate)})) await Bun.sleep(10);
`);
    for (const profile of Object.values(descriptor.profiles)) if (profile) { profile.executable = [{ kind: 'path', value: 'bun' }]; profile.launch = { args: [server] }; }
    const account = await client.call('accounts.add', { providerId, label: 'Codex check' });
    // The stop the reader asks once it has its answer is noted, not sent: no signal reaches a child alike on every system.
    const spawnChild = harness.core.procs.spawnChild.bind(harness.core.procs);
    spyOn(harness.core.procs, 'spawnChild').mockImplementation((owner, command, args, options) => {
      const child = spawnChild(owner, command, args, options);
      if (owner === `check:${account.id}`) child.kill = (() => { writeFileSync(answered, ''); return true; }) as typeof child.kill;
      return child;
    });
    const signedIn = harness.core.accounts.verify(account.id, true);
    // Codex answered and was told to stop; it has not closed yet.
    await waitFor(() => existsSync(answered));
    expect(harness.core.procs.liveCount(`check:${account.id}`)).toBeGreaterThan(0);
    harness.core.accounts.authenticationFailed(account.id);
    writeFileSync(gate, '');
    expect((await signedIn).status).toBe('unauthenticated');
    expect(harness.core.journal.getSetting(`account-auth-rejected:${account.id}`)).toBe(true);
  });

  test('a sign-in that ends while a removal of its provider waits on a reload that fails still checks and succeeds', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const providers = harness.core.providers;
    const descriptor = providers.require(providerId);
    descriptor.protocol = 'claude-sdk';
    const status = join(harness.dataDir, 'auth-status.ts');
    writeFileSync(status, `console.log(JSON.stringify({ loggedIn: true, email: 'work@example.com' }));`);
    for (const profile of Object.values(descriptor.profiles)) if (profile) { profile.executable = [{ kind: 'path', value: 'bun' }]; profile.launch = { args: [status] }; }
    const gate = join(harness.dataDir, 'login-may-end');
    const login = join(harness.dataDir, 'gated-login.ts');
    writeFileSync(login, `while (!(await Bun.file(${JSON.stringify(gate)}).exists())) await Bun.sleep(10);`);
    descriptor.login = { command: [process.execPath, login] };
    const account = await client.call('accounts.add', { providerId, label: 'Claude sign-in' });
    const finished = client.next('account.login', event => event.accountId === account.id && event.state !== 'running', 10000);
    await client.call('accounts.login', { accountId: account.id });
    // A reload that no longer finds the provider's file, as a removal does, holds; the file is back for the restore.
    const file = join(harness.dataDir, 'providers', 'echo-auth.json');
    const kept = readFileSync(file, 'utf8');
    const load = providers.load.bind(providers);
    const settle = providers.settle.bind(providers);
    let armed = false;
    let fail: ((error: Error) => void) | undefined;
    spyOn(providers, 'settle').mockImplementation(() => {
      if (!armed) return settle();
      armed = false;
      return new Promise<void>((_, reject) => { fail = reject; });
    });
    spyOn(providers, 'load').mockImplementation(() => {
      armed = true;
      rmSync(file);
      try { return load(); } finally { writeFileSync(file, kept); }
    });
    const reloaded = client.call('providers.reload', {}).then(() => 'passed', () => 'failed');
    await waitFor(() => fail !== undefined);
    expect(providers.get(providerId)).toBeUndefined();
    // The reload fails only once the sign-in's end waits on it, or once it ended without waiting.
    const between = spyOn(providers, 'betweenReloads');
    let settled = false;
    void finished.finally(() => { settled = true; });
    writeFileSync(gate, '');
    await waitFor(() => between.mock.calls.length > 0 || settled);
    fail!(new Error('the version read failed'));
    expect(await reloaded).toBe('failed');
    expect(await finished).toMatchObject({ state: 'done' });
    expect(harness.core.accounts.require(account.id)).toMatchObject({ status: 'ok', identity: 'work@example.com' });
  });

  test('a fresh Claude check reads the CLI login and email instead of trusting a session file', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const descriptor = harness.core.providers.require(providerId);
    descriptor.protocol = 'claude-sdk';
    const script = join(harness.dataDir, 'claude-auth-status.ts');
    writeFileSync(script, `console.log(JSON.stringify({ loggedIn: process.argv.includes('--json'), email: 'work@example.com' }));`);
    for (const profile of Object.values(descriptor.profiles)) {
      if (profile) { profile.executable = [{ kind: 'path', value: 'bun' }]; profile.launch = { args: [script] }; }
    }
    const account = await client.call('accounts.add', { providerId, label: 'Claude check' });
    expect(account.status).toBe('unauthenticated');
    expect(await client.call('accounts.check', { accountId: account.id, refresh: true })).toMatchObject({ status: 'ok', identity: 'work@example.com' });
    harness.core.accounts.authenticationFailed(account.id);
    expect((await client.call('accounts.check', { accountId: account.id })).status).toBe('unauthenticated');
    expect(await client.call('accounts.check', { accountId: account.id, refresh: true })).toMatchObject({ status: 'ok', identity: 'work@example.com' });
    // The fresh CLI answer also clears the persisted refusal for later passive reads.
    writeFileSync(join(account.isolationDir!, '.credentials.json'), '{}');
    expect((await client.call('accounts.check', { accountId: account.id })).status).toBe('ok');
    expect(harness.core.procs.liveCount(`check:${account.id}`)).toBe(0);
    expect(harness.core.providers.installs.leaseCount(providerId)).toBe(0);
  });

  test('the first list reads, in the background and once per run, the identity of an account that may be signed in', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const descriptor = harness.core.providers.require(providerId);
    descriptor.protocol = 'claude-sdk';
    const reads = join(harness.dataDir, 'identity-reads.log');
    const script = join(harness.dataDir, 'claude-auth-status.ts');
    writeFileSync(script, `import { appendFileSync } from 'node:fs';\nappendFileSync(${JSON.stringify(reads)}, process.cwd() + '\\n');\nconsole.log(JSON.stringify({ loggedIn: true, email: 'work@example.com' }));`);
    for (const profile of Object.values(descriptor.profiles)) {
      if (profile) { profile.executable = [{ kind: 'path', value: 'bun' }]; profile.launch = { args: [script] }; }
    }
    // macOS can report /private/var for a child started under /var.
    const read = () => existsSync(reads) ? readFileSync(reads, 'utf8').split('\n').filter(Boolean).map(dir => realpathSync(dir)) : [];
    const account = await signedIn(client, providerId, 'Adopted');
    const isolationDir = realpathSync(account.isolationDir!);
    const signedOut = await client.call('accounts.add', { providerId, label: 'Signed out' });
    expect(signedOut.status).toBe('unauthenticated');
    expect(harness.core.accounts.require(account.id).identity).toBeNull();
    const updated = client.next('accounts.updated', (event) => event.id === account.id && event.identity === 'work@example.com');

    const listed = await client.call('accounts.list', {});
    expect(listed.find((entry) => entry.id === account.id)?.identity).toBeNull();
    expect((await updated).status).toBe('ok');
    expect(harness.core.accounts.require(account.id).identity).toBe('work@example.com');
    expect(read()).toEqual([isolationDir]);

    await client.call('accounts.list', {});
    await Bun.sleep(100);
    expect(read()).toEqual([isolationDir]);
    expect(harness.core.accounts.require(signedOut.id)).toMatchObject({ status: 'unauthenticated', identity: null });
    await waitFor(() => harness.core.procs.liveCount(`check:${account.id}`) === 0);
  });

  test('a background identity read that fails leaves the account as it was and tells nobody', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const descriptor = harness.core.providers.require(providerId);
    descriptor.protocol = 'claude-sdk';
    const reads = join(harness.dataDir, 'identity-reads.log');
    const script = join(harness.dataDir, 'claude-auth-status.ts');
    writeFileSync(script, `import { appendFileSync } from 'node:fs';\nappendFileSync(${JSON.stringify(reads)}, 'read\\n');\nconsole.log('not json');`);
    for (const profile of Object.values(descriptor.profiles)) {
      if (profile) { profile.executable = [{ kind: 'path', value: 'bun' }]; profile.launch = { args: [script] }; }
    }
    const account = await signedIn(client, providerId, 'Adopted');
    const updated: string[] = [];
    client.on('accounts.updated', (event) => { if (event.id === account.id) updated.push(event.status); });
    await client.call('accounts.list', {});
    await waitFor(() => existsSync(reads));
    await waitFor(() => harness.core.procs.liveCount(`check:${account.id}`) === 0);
    await Bun.sleep(100);
    expect(harness.core.accounts.require(account.id)).toMatchObject({ status: 'ok', identity: null });
    expect(updated).toEqual([]);
  });

  test('an account the journal refuses leaves no directory behind', async () => {
    const client = await harness.connect();
    const accounts = join(harness.dataDir, 'accounts');
    const before = existsSync(accounts) ? readdirSync(accounts).sort() : [];
    const refuse = spyOn(harness.core.journal, 'putAccount').mockImplementation(() => { throw new Error('the journal refused the write'); });
    expect(await thrown(client.call('accounts.add', { providerId: 'echo', label: 'Refused' }))).toThrow('Something went wrong');
    refuse.mockRestore();
    expect(existsSync(accounts) ? readdirSync(accounts).sort() : []).toEqual(before);
  });

  test('renaming preserves the account and broadcasts the trimmed label', async () => {
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'echo', label: 'Before' });
    const updated = client.next('accounts.updated', entry => entry.id === account.id && entry.label === 'Work');
    expect(await client.call('accounts.rename', { accountId: account.id, label: ' Work ' })).toEqual({ ...account, label: 'Work' });
    expect((await updated).label).toBe('Work');
    expect(await thrown(client.call('accounts.rename', { accountId: account.id, label: ' ' }))).toThrow('label');
    expect(harness.core.accounts.require(account.id).label).toBe('Work');
  });

  test('first start creates one default account per available provider', async () => {
    const client = await harness.connect();
    const accounts = await client.call('accounts.list', {});
    const echo = accounts.find((account) => account.providerId === 'echo');
    expect(echo).toBeDefined();
    expect(echo?.label).toBe('Default');
    expect(echo?.isolationDir).toBeNull();
    expect(echo?.status).toBe('ok');
  });

  test('a removed terminal default stays removed even when its CLI signs in later', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const provider = harness.core.providers.require(providerId);
    for (const profile of Object.values(provider.profiles)) {
      if (profile) profile.executable = [{ kind: 'path', value: 'bun' }];
    }
    const own = join(harness.dataDir, 'own-cli');
    const defaultLocation = harness.core.accounts.defaultLocation.bind(harness.core.accounts);
    harness.core.accounts.defaultLocation = entry => entry.id === providerId ? own : defaultLocation(entry);
    harness.core.accounts.ensureDefaults();
    expect(harness.core.accounts.list().filter(account => account.providerId === providerId)).toEqual([]);
    provider.login!.terminal = true;
    harness.core.accounts.ensureDefaults();
    const account = harness.core.accounts.list().find(entry => entry.providerId === providerId)!;
    expect(account).toMatchObject({ label: 'Default', isolationDir: null, status: 'unauthenticated' });
    await client.call('accounts.remove', { accountId: account.id });
    provider.login!.terminal = false;
    mkdirSync(own, { recursive: true });
    writeFileSync(join(own, '.credentials.json'), '{}');
    harness.core.accounts.ensureDefaults();
    harness.core.accounts.ensureDefaults();
    expect(harness.core.accounts.list().filter(entry => entry.providerId === providerId)).toEqual([]);
    expect(readFileSync(join(own, '.credentials.json'), 'utf8')).toBe('{}');
    const isolated = await client.call('accounts.add', { providerId, label: 'New sign-in' });
    expect(isolated.isolationDir).not.toBeNull();
    await client.call('accounts.remove', { accountId: isolated.id });
    harness.core.accounts.ensureDefaults();
    expect(harness.core.accounts.list().filter(entry => entry.providerId === providerId)).toEqual([]);
    const restored = await client.call('accounts.add', { providerId, label: 'My CLI', useDefaultLocation: true });
    expect(restored).toMatchObject({ isolationDir: null, status: 'ok' });
    harness.core.accounts.ensureDefaults();
    expect(harness.core.accounts.list().filter(entry => entry.providerId === providerId)).toEqual([restored]);
  });

  test('removing a default survives provider reloads and core restart without disabling other providers', async () => {
    const client = await harness.connect();
    const account = harness.core.accounts.list().find(entry => entry.providerId === 'echo')!;
    await client.call('accounts.remove', { accountId: account.id });
    for (let i = 0; i < 2; i++) await client.call('providers.reload', {});
    expect(harness.core.accounts.list().filter(entry => entry.providerId === 'echo')).toEqual([]);
    expect(harness.core.providers.available().some(provider => provider.id === 'echo')).toBe(true);
    const providerId = await addLoginProvider(harness, client);
    const provider = harness.core.providers.require(providerId);
    provider.auth = { kind: 'none' };
    for (const profile of Object.values(provider.profiles)) {
      if (profile) profile.executable = [{ kind: 'file', value: process.execPath }];
    }
    harness.core.accounts.ensureDefaults();
    const other = harness.core.accounts.list().find(entry => entry.providerId === providerId)!;
    expect(other).toMatchObject({ label: 'Default', isolationDir: null, status: 'ok' });

    await harness.core.close();
    const restarted = new Core({ dataDir: harness.dataDir, token: harness.token });
    try {
      expect(restarted.accounts.list().filter(entry => entry.providerId === 'echo')).toEqual([]);
      const restored = restarted.accounts.add({ providerId: 'echo', label: 'Use echo again', useDefaultLocation: true });
      restarted.accounts.ensureDefaults();
      expect(restarted.accounts.list().filter(entry => entry.providerId === 'echo')).toEqual([restored]);
      expect(restarted.accounts.require(other.id)).toEqual(other);
    } finally { await restarted.close(); }
  });

  test('the default opencode account reads its own login, an isolated one with none still runs free models', async () => {
    const client = await harness.connect();
    const isolated = await client.call('accounts.add', {
      providerId: 'opencode',
      label: 'Isolated opencode',
      useDefaultLocation: false,
    });
    // XDG_DATA_HOME points at the account directory, so opencode would write
    // its auth.json under <isolationDir>/opencode/, and nothing is there yet.
    // OpenCode serves free models with no login, so the account is not signed out.
    expect(isolated.status).toBe('unknown');
    mkdirSync(join(isolated.isolationDir ?? '', 'opencode'), { recursive: true });
    writeFileSync(join(isolated.isolationDir ?? '', 'opencode', 'auth.json'), '{}', 'utf8');
    expect((await client.call('accounts.check', { accountId: isolated.id })).status).toBe('ok');
    rmSync(join(isolated.isolationDir ?? '', 'opencode', 'auth.json'));
    expect((await client.call('accounts.check', { accountId: isolated.id })).status).toBe('unknown');
    expect(harness.core.accounts.accountEnv(harness.core.accounts.require(isolated.id), harness.core.providers.require('opencode'))).toEqual({
      XDG_DATA_HOME: isolated.isolationDir ?? '',
      XDG_CONFIG_HOME: isolated.isolationDir ?? '',
      // Subagents are Boite conversations: OpenCode's own task tool is denied.
      OPENCODE_CONFIG_CONTENT: '{"permission":{"task":"deny"}}',
    });

    const accounts = await client.call('accounts.list', {});
    const fallback = accounts.find((entry) => entry.providerId === 'opencode' && entry.isolationDir === null);
    const authFile = join(homedir(), '.local', 'share', 'opencode', 'auth.json');
    if (fallback === undefined || !existsSync(authFile)) {
      console.log(`no opencode login at ${authFile}, the default account assertion is skipped`);
      return;
    }
    expect(fallback.status).toBe('ok');
  });

  test('an agent that runs free models with no login is offered without a sign-in', async () => {
    const client = await harness.connect();
    const providers = (await client.call('providers.list', {})).loaded;
    for (const providerId of ['opencode', 'opencode-v2']) {
      expect(providers.find((provider) => provider.id === providerId)?.signInOptional).toBe(true);
      const account = await client.call('accounts.add', { providerId, label: `Free ${providerId}`, useDefaultLocation: false });
      expect(account.status).toBe('unknown');
      // Nothing refuses a turn on it: the driver check passes with no login on disk.
      expect(() => assertDriverRunnable('acp', { ...providers.find((provider) => provider.id === providerId)!, available: true }, harness.core.accounts.require(account.id), () => null)).not.toThrow();
    }
    // A provider that needs its login keeps reading signed out.
    expect(providers.find((provider) => provider.id === 'claude')?.signInOptional).toBeUndefined();
  });

  test('an isolated account gets its own directory and is unauthenticated until the session file exists', async () => {
    const client = await harness.connect();
    const account = await client.call('accounts.add', {
      providerId: 'claude',
      label: 'Second',
      useDefaultLocation: false,
    });
    expect(account.isolationDir).toBe(join(harness.dataDir, 'accounts', account.id));

    const before = await client.call('accounts.check', { accountId: account.id });
    expect(before.status).toBe(CLAUDE_WITHOUT_SESSION_FILE);

    writeFileSync(join(account.isolationDir ?? '', '.credentials.json'), '{"fake":true}', 'utf8');
    const after = await client.call('accounts.check', { accountId: account.id });
    expect(after.status).toBe('ok');
  });

  test('an isolated pi account is runnable before pi has written its credential store', async () => {
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'pi', label: 'Second', useDefaultLocation: false });
    const auth = join(account.isolationDir!, 'auth.json');

    // Keys may come from the environment or models.json: no file is no proof of a missing login.
    expect(existsSync(auth)).toBe(false);
    expect(account.status).toBe('unknown');
    expect((await client.call('accounts.check', { accountId: account.id })).status).toBe('unknown');

    // pi writes its store on its first start, from the sign-in terminal too: the account then reads signed in.
    writeFileSync(auth, '{}', 'utf8');
    expect((await client.call('accounts.check', { accountId: account.id })).status).toBe('ok');
  });

  test('an isolated pi account copies global prompts and keeps its own models', () => {
    const source = join(harness.dataDir, 'pi-profile');
    mkdirSync(source);
    const prompts = ['AGENTS.md', 'APPEND_SYSTEM.md', 'SYSTEM.md'];
    for (const file of prompts) writeFileSync(join(source, file), file, 'utf8');
    writeFileSync(join(source, 'models.json'), '{}', 'utf8');

    const originalDir = process.env.PI_CODING_AGENT_DIR;
    const hostAgents = process.env.BOITE_HOST_AGENTS;
    process.env.PI_CODING_AGENT_DIR = source;
    process.env.BOITE_HOST_AGENTS = '1';
    try {
      const account = harness.core.accounts.add({ providerId: 'pi', label: 'Second', useDefaultLocation: false });
      for (const file of prompts) expect(readFileSync(join(account.isolationDir!, file), 'utf8')).toBe(file);
      expect(existsSync(join(account.isolationDir!, 'models.json'))).toBe(false);
    } finally {
      if (originalDir === undefined) delete process.env.PI_CODING_AGENT_DIR;
      else process.env.PI_CODING_AGENT_DIR = originalDir;
      if (hostAgents === undefined) delete process.env.BOITE_HOST_AGENTS;
      else process.env.BOITE_HOST_AGENTS = hostAgents;
    }
  });

  test('a check that finds the same status writes nothing and tells nobody, and a changed one does both', async () => {
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'claude', label: 'Checked', useDefaultLocation: false });
    const updated: string[] = [];
    client.on('accounts.updated', (event) => updated.push(event.status));
    const rows = countEvents(harness.core.journal, 'account.checked');

    for (let index = 0; index < 3; index += 1) {
      expect((await client.call('accounts.check', { accountId: account.id })).status).toBe(CLAUDE_WITHOUT_SESSION_FILE);
    }
    expect(countEvents(harness.core.journal, 'account.checked')).toBe(rows);

    writeFileSync(join(account.isolationDir ?? '', '.credentials.json'), '{"fake":true}', 'utf8');
    expect((await client.call('accounts.check', { accountId: account.id })).status).toBe('ok');
    await waitFor(() => updated.length === 1);
    expect(updated).toEqual(['ok']);
    expect(countEvents(harness.core.journal, 'account.checked')).toBe(rows + 1);
  });

  test('removing an account forgets the sign-in refusals counted for it', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const refused = await client.call('accounts.add', { providerId, label: 'Refused then removed', useDefaultLocation: false });
    harness.core.accounts.authenticationFailed(refused.id);
    expect(harness.core.accounts.refusalsRecorded(refused.id)).toBe(1);
    await client.call('accounts.remove', { accountId: refused.id });
    expect(harness.core.accounts.refusalsRecorded(refused.id)).toBe(0);
  });

  test('a profile whose login lives outside any file reads unknown rather than unauthenticated', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const os = process.platform === 'win32' ? 'windows' : process.platform === 'darwin' ? 'macos' : 'linux';
    // Read signed out under the old rule, the way an upgraded core finds them in its journal.
    const stale = await client.call('accounts.add', { providerId, label: 'Read before', useDefaultLocation: false });
    const refused = await client.call('accounts.add', { providerId, label: 'Refused by the agent', useDefaultLocation: false });
    harness.core.accounts.authenticationFailed(refused.id);
    expect([stale.status, harness.core.accounts.require(refused.id).status]).toEqual(['unauthenticated', 'unauthenticated']);
    const file = join(harness.dataDir, 'providers', 'echo-auth.json');
    const raw = JSON.parse(readFileSync(file, 'utf8')) as { profiles: Record<string, Record<string, unknown>> };
    raw.profiles[os]!['session'] = [];
    writeFileSync(file, JSON.stringify(raw), 'utf8');
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    expect(harness.core.accounts.require(stale.id).status).toBe('unauthenticated');
    // A restart on the same data reads the stale one again; the agent's refusal still wins.
    const copy = mkdtempSync(join(tmpdir(), 'boite-accounts-restart-'));
    let restarted: Core | undefined;
    try {
      harness.core.journal.db.query('VACUUM INTO ?').run(join(copy, 'journal.db'));
      mkdirSync(join(copy, 'providers'));
      copyFileSync(file, join(copy, 'providers', 'echo-auth.json'));
      restarted = new Core({ dataDir: copy, token: harness.token });
      expect(restarted.accounts.require(stale.id).status).toBe('unknown');
      expect(restarted.accounts.require(refused.id).status).toBe('unauthenticated');
    } finally {
      await restarted?.close();
      rmSync(copy, { recursive: true, force: true });
    }

    const account = await client.call('accounts.add', { providerId, label: 'Keychain', useDefaultLocation: false });
    expect(account.status).toBe('unknown');
    expect((await client.call('accounts.check', { accountId: account.id })).status).toBe('unknown');
    // A session file still proves the login.
    const session = join(account.isolationDir ?? '', '.credentials.json');
    writeFileSync(session, '{}', 'utf8');
    expect((await client.call('accounts.check', { accountId: account.id })).status).toBe('ok');
    // The CLI moving that login into the system store leaves the account usable.
    rmSync(session);
    expect((await client.call('accounts.check', { accountId: account.id })).status).toBe('unknown');

    // Claude keeps its login in the macOS Keychain, and in Windows Credential
    // Manager once its CLI turns that store on, rather than in .credentials.json.
    const shipped = JSON.parse(readFileSync(join(import.meta.dir, '../src/providers/shipped/claude.json'), 'utf8')) as {
      profiles: Record<string, { session?: string[] }>;
    };
    expect(shipped.profiles['macos']?.session).toEqual([]);
    expect(shipped.profiles['windows']?.session).toEqual([]);
    expect(shipped.profiles['linux']?.session).toBeUndefined();
  });

  test('a profile session list that is not an array of strings is refused with the file and the field', async () => {
    const client = await harness.connect();
    await addLoginProvider(harness, client);
    const file = join(harness.dataDir, 'providers', 'echo-auth.json');
    const raw = JSON.parse(readFileSync(file, 'utf8')) as { profiles: Record<string, Record<string, unknown>> };
    raw.profiles['linux']!['session'] = 'keychain';
    writeFileSync(file, JSON.stringify(raw), 'utf8');
    const loaded = await client.call('providers.reload', {});
    expect(loaded.rejected[0]).toMatchObject({ file, field: 'profiles.linux.session' });
  });

  test('the isolation environment substitutes the account directory', async () => {
    const client = await harness.connect();
    const account = await client.call('accounts.add', {
      providerId: 'claude',
      label: 'Isolated',
      useDefaultLocation: false,
    });
    const provider = harness.core.providers.require('claude');
    const env = harness.core.accounts.accountEnv(
      harness.core.accounts.require(account.id),
      provider,
    );
    expect(env['CLAUDE_CONFIG_DIR']).toBe(account.isolationDir ?? '');

    const shared = harness.core.accounts.accountEnv(
      { ...harness.core.accounts.require(account.id), isolationDir: null },
      provider,
    );
    expect(shared).toEqual({});
  });

  test('accounts.updated reaches a connected client', async () => {
    const client = await harness.connect();
    const seen = client.next('accounts.updated', (account) => account.label === 'Watched');
    await client.call('accounts.add', { providerId: 'echo', label: 'Watched', useDefaultLocation: true });
    expect((await seen).label).toBe('Watched');
  });

  test('removing an account drops it from the list', async () => {
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'echo', label: 'Doomed' });
    await client.call('accounts.remove', { accountId: account.id });
    const accounts = await client.call('accounts.list', {});
    expect(accounts.some((entry) => entry.id === account.id)).toBe(false);
    expect(existsSync(account.isolationDir ?? '')).toBe(false);
  });

  test('removing an account keeps its threads off every other account of the agent until one is chosen in them', async () => {
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'echo', label: 'Used' });
    const other = harness.core.accounts.list().find(entry => entry.providerId === 'echo' && entry.id !== account.id)!;
    const project = await client.call('projects.add', { path: harness.dataDir });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id });
    await client.call('threads.archive', { threadId: thread.id, archived: true });
    expect(await client.call('accounts.threads', { accountId: account.id })).toEqual({ count: 1 });
    await client.call('accounts.remove', { accountId: account.id });
    expect(existsSync(account.isolationDir ?? '')).toBe(false);
    await client.call('threads.archive', { threadId: thread.id, archived: false });
    // A work login and a personal one of the same agent look alike: the other account never takes the thread unasked.
    expect(await thrown(client.call('turns.start', { threadId: thread.id, prompt: 'hello' }))).toThrow('was removed');
    expect((await client.call('threads.get', { threadId: thread.id })).accountId).toBe(account.id);
    expect(harness.core.journal.listTurns(thread.id)).toEqual([]);
    const moved = await client.call('threads.update', { threadId: thread.id, accountId: other.id });
    expect(moved.accountId).toBe(other.id);
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: 'hello' });
    expect(turn.execution?.accountId).toBe(other.id);
    await harness.core.scheduler.stopAndWait(thread.id);
  });

  test('a thread whose agent has no account left waits for one to be chosen', async () => {
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'echo', label: 'Used' });
    const project = await client.call('projects.add', { path: harness.dataDir });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id });
    for (const entry of harness.core.accounts.list().filter(entry => entry.providerId === 'echo')) {
      await client.call('accounts.remove', { accountId: entry.id });
    }
    expect(await thrown(client.call('turns.start', { threadId: thread.id, prompt: 'hello' }))).toThrow('was removed');
    expect(await thrown(client.call('threads.update', { threadId: thread.id, model: null }))).toThrow('was removed');
    expect((await client.call('threads.update', { threadId: thread.id, title: 'Kept' })).title).toBe('Kept');
    const fresh = await client.call('accounts.add', { providerId: 'echo', label: 'Fresh' });
    const moved = await client.call('threads.update', { threadId: thread.id, accountId: fresh.id });
    expect(moved.accountId).toBe(fresh.id);
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: 'hello' });
    expect(turn.threadId).toBe(thread.id);
    await harness.core.scheduler.stopAndWait(thread.id);
  });

  test('an Antigravity CLI account from an older Boite leaves at startup, and its thread waits for another account', async () => {
    const client = await harness.connect();
    const echo = harness.core.accounts.list().find(entry => entry.providerId === 'echo')!;
    const project = await client.call('projects.add', { path: harness.dataDir });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: echo.id });
    await client.call('turns.start', { threadId: thread.id, prompt: 'hello from agy' });
    await waitFor(() => harness.core.threads.require(thread.id).status === 'idle');
    // What the retired provider left: its default account, a conversation on it and its quota switch.
    harness.core.journal.putAccount({ id: 'acc_agy', providerId: 'antigravity-cli', label: 'Default', isolationDir: null, status: 'ok', identity: null, createdAt: 1 });
    harness.core.journal.putThread({ ...harness.core.threads.require(thread.id), providerId: 'antigravity-cli', accountId: 'acc_agy', model: 'default', sessionId: 'agy-conversation' });
    harness.core.journal.setSetting('quota-accounts', { 'quota:antigravity-cli': true, [echo.id]: false });
    client.close();
    await harness.server.stop();
    await harness.core.close();

    const next = new Core({ dataDir: harness.dataDir, token: harness.token });
    try {
      expect(next.accounts.list().some(entry => entry.providerId === 'antigravity-cli')).toBe(false);
      expect(next.journal.getSetting('quota-accounts')).toEqual({ [echo.id]: false });
      expect((await next.quotas.list()).some(row => row.accountId === 'quota:antigravity-cli' || row.providerId === 'antigravity-cli')).toBe(false);
      expect(next.threads.get(thread.id).messages.some(message => message.role === 'user')).toBe(true);
      expect(next.threads.list({}).some(entry => entry.id === thread.id)).toBe(true);
      expect(next.threads.compactRefusal(next.threads.require(thread.id))).toContain('not installed');
      // The refusal of a removed account; the model picker's switch moves it.
      expect(() => next.threads.startTurn(thread.id, 'hello again')).toThrow('was removed');
      const moved = next.threads.update({ threadId: thread.id, accountId: echo.id });
      expect(moved).toMatchObject({ providerId: 'echo', accountId: echo.id, sessionId: null });
      await next.logs.flush();
      expect(await next.logs.select(record => record.message.includes('unknown provider'), 10)).toEqual([]);
    } finally { await next.close(); }
  });

  test('a thread whose account signed out refuses its next turn rather than run on another signed-in account of its agent', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const first = await signedIn(client, providerId, 'First');
    const second = await signedIn(client, providerId, 'Second');
    const project = await client.call('projects.add', { path: harness.dataDir });
    const thread = await client.call('threads.create', { projectId: project.id, providerId, accountId: first.id });
    rmSync(join(first.isolationDir ?? '', '.credentials.json'));
    expect((await client.call('accounts.check', { accountId: first.id })).status).toBe('unauthenticated');

    expect(await thrown(client.call('turns.start', { threadId: thread.id, prompt: 'hello' }))).toThrow(/not (signed|logged) in/);
    expect((await client.call('threads.get', { threadId: thread.id })).accountId).toBe(first.id);
    expect(harness.core.journal.listTurns(thread.id)).toEqual([]);
    // Choosing the other account in the thread is the way on.
    await client.call('threads.update', { threadId: thread.id, accountId: second.id });
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: 'hello' });
    expect(turn.execution?.accountId).toBe(second.id);
    await harness.core.scheduler.stopAndWait(thread.id);
  });

  test('a completed sign-in gives the account a new login revision that a routine check keeps and its removal drops', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const script = join(harness.dataDir, 'quick-login.ts');
    writeFileSync(script, 'process.exit(0);');
    harness.core.providers.require(providerId).login = { command: [process.execPath, script] };
    const account = await client.call('accounts.add', { providerId, label: 'Signed in' });
    writeFileSync(join(account.isolationDir!, '.credentials.json'), '{}');
    const { accountLoginRevision } = await import('../src/account-login-revision.ts');
    expect(await client.call('accounts.check', { accountId: account.id })).toMatchObject({ status: 'ok' });
    expect(accountLoginRevision(harness.core, account.id)).toBeNull();
    const finished = client.next('account.login', event => event.accountId === account.id && event.state === 'done', 5000);
    await client.call('accounts.login', { accountId: account.id });
    await finished;
    const signedIn = accountLoginRevision(harness.core, account.id);
    expect(signedIn).toEqual(expect.any(String));
    expect(await client.call('accounts.check', { accountId: account.id, refresh: true })).toMatchObject({ status: 'ok' });
    expect(accountLoginRevision(harness.core, account.id)).toBe(signedIn);
    await client.call('accounts.remove', { accountId: account.id });
    expect(accountLoginRevision(harness.core, account.id)).toBeNull();
  });

  test('a sign-in that leaves the row as it was still shows in the row every client reads, so one that missed its event sees it', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const script = join(harness.dataDir, 'quick-login.ts');
    writeFileSync(script, 'process.exit(0);');
    harness.core.providers.require(providerId).login = { command: [process.execPath, script] };
    const account = await client.call('accounts.add', { providerId, label: 'Signed in' });
    writeFileSync(join(account.isolationDir!, '.credentials.json'), '{}');
    const before = await client.call('accounts.check', { accountId: account.id });
    expect(before).toMatchObject({ status: 'ok' });
    expect(before.loginRevision).toBeUndefined();
    const updated = client.next('accounts.updated', event => event.id === account.id, 5000);
    const finished = client.next('account.login', event => event.accountId === account.id && event.state === 'done', 5000);
    await client.call('accounts.login', { accountId: account.id });
    await finished;
    const event = await updated;
    const listed = (await client.call('accounts.list', {})).find(row => row.id === account.id)!;
    // The same status and identity: the revision alone says another login may have signed in.
    expect({ ...listed, loginRevision: undefined }).toEqual({ ...before, loginRevision: undefined });
    expect(listed.loginRevision).toEqual(expect.any(String));
    expect(event.loginRevision).toBe(listed.loginRevision);
    expect((await client.call('accounts.check', { accountId: account.id })).loginRevision).toBe(listed.loginRevision);
    expect((await client.call('accounts.rename', { accountId: account.id, label: 'Renamed' })).loginRevision).toBe(listed.loginRevision);
    // Never in the stored row: the journal keeps the account as it was.
    expect(harness.core.journal.getAccount(account.id)).not.toHaveProperty('loginRevision');
  });

  test('a running login can be listed and cancelled', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const account = await client.call('accounts.add', { providerId, label: 'Cancel login' });
    await client.call('accounts.login', { accountId: account.id });
    const state = await client.call('accounts.logins', {});
    expect(harness.core.providers.installs.leaseCount(providerId)).toBe(1);
    expect(state.some((run) => run.accountId === account.id && run.state === 'running')).toBe(true);
    await client.call('accounts.loginCancel', { accountId: account.id });
    expect(await client.call('accounts.logins', {})).toEqual([]);
    expect(harness.core.providers.installs.leaseCount(providerId)).toBe(0);
    await waitFor(() => harness.core.procs.liveCount(`login:${account.id}`) === 0);
  });

  test('CLI login strips unsetEnv before spawning the real child', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const descriptor = harness.core.providers.require(providerId);
    for (const profile of Object.values(descriptor.profiles)) {
      if (profile) profile.unsetEnv = ['BOITE_TEST_UNSET'];
    }
    const script = join(harness.dataDir, 'check-login-env.ts');
    writeFileSync(script, "console.log(process.env.BOITE_TEST_UNSET === undefined ? 'environment isolated' : 'environment leaked');");
    descriptor.login = { command: [process.execPath, script] };
    const account = await client.call('accounts.add', { providerId, label: 'Environment' });
    process.env.BOITE_TEST_UNSET = 'test-only-sentinel';
    try {
      const finished = client.next('account.login', (event) => event.accountId === account.id && event.state !== 'running');
      await client.call('accounts.login', { accountId: account.id });
      expect((await finished).output).toBe('environment isolated');
    } finally { delete process.env.BOITE_TEST_UNSET; }
  });

  test('accounts.login runs the provider command, takes a pasted code and leaves the account ok', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const account = await client.call('accounts.add', {
      providerId,
      label: 'To log in',
      useDefaultLocation: false,
    });
    expect(account.status).toBe('unauthenticated');

    const lines: string[] = [];
    client.on('account.login', (event) => {
      if (event.accountId === account.id && event.output.length > 0) lines.push(event.output);
    });
    const started = client.next('account.login', (event) => event.accountId === account.id);
    const withUrl = client.next(
      'account.login',
      (event) => event.accountId === account.id && event.url !== null,
    );
    const withSignIn = client.next(
      'account.login',
      (event) => event.accountId === account.id && event.url !== null && event.url.includes('/login'),
    );

    expect(await client.call('accounts.login', { accountId: account.id })).toEqual({ ok: true });
    expect((await started).state).toBe('running');
    // The terms page is printed first and gives way to the link that signs in.
    expect((await withUrl).url).toBe('https://example.invalid/terms');
    const link = await withSignIn;
    expect(link.url).toBe('https://example.invalid/login?code=echo');
    expect(link.output).toContain('https://example.invalid/login?code=echo');

    const finished = client.next('account.login', (event) => event.accountId === account.id && event.state !== 'running');
    const updated = client.next('accounts.updated', (entry) => entry.id === account.id && entry.status === 'ok');
    await client.call('accounts.loginInput', { accountId: account.id, text: 'pasted-code' });

    const exit = await finished;
    expect(exit.state).toBe('done');
    expect(exit.exitCode).toBe(0);
    expect((await updated).status).toBe('ok');
    expect(existsSync(join(account.isolationDir ?? '', '.credentials.json'))).toBe(true);
    expect(lines.some((line) => line.includes('Paste the code'))).toBe(true);

    // The login process is a traced process of its own synthetic thread.
    await waitFor(() => harness.core.journal.listProcesses(`login:${account.id}`, 10).length > 0);
    const traced = await client.call('trace.get', { threadId: `login:${account.id}` });
    expect(traced.length).toBe(1);
    expect(traced[0]?.commandLine).toContain('echo-login.ts');
  });

  test('a second login while one runs is refused, and so is one on the default account', async () => {
    const client = await harness.connect();
    const providerId = await addLoginProvider(harness, client);
    const account = await client.call('accounts.add', {
      providerId,
      label: 'Busy',
      useDefaultLocation: false,
    });

    await client.call('accounts.login', { accountId: account.id });
    let refusal = '';
    try {
      await client.call('accounts.login', { accountId: account.id });
    } catch (error) {
      refusal = error instanceof Error ? error.message : String(error);
    }
    expect(refusal).toContain('already running');

    // The shipped echo descriptor resolves `{shippedDir}` to the script beside it.
    const echo = harness.core.providers.require('echo');
    expect(echo.login?.command?.[0]).toBe('bun');
    expect(existsSync(echo.login?.command?.[1] ?? '')).toBe(true);

    const accounts = await client.call('accounts.list', {});
    const fallback = accounts.find((entry) => entry.providerId === 'echo' && entry.isolationDir === null);
    expect(fallback).toBeDefined();
    let onDefault = '';
    try {
      await client.call('accounts.login', { accountId: fallback?.id ?? '' });
    } catch (error) {
      onDefault = error instanceof Error ? error.message : String(error);
    }
    expect(onDefault).toContain('own Echo CLI, outside Boite');
  });

  test('a login command with no argv is refused at load, with the file and the field', async () => {
    const client = await harness.connect();
    const dir = join(harness.dataDir, 'providers');
    mkdirSync(dir, { recursive: true });
    const file = join(dir, 'broken-login.json');
    writeFileSync(
      file,
      JSON.stringify({
        id: 'broken-login',
        schemaVersion: 1,
        name: 'Broken',
        shortName: 'Broken',
        protocol: 'echo',
        roots: ['{isolationDir}'],
        profiles: { windows: { detect: {}, executable: [], isolation: {} } },
        auth: { kind: 'none' },
        login: { command: [] },
        models: [{ id: 'echo', name: 'Echo', default: true }],
        capabilities: {
          approvals: false,
          hooks: false,
          checkpoint: false,
          images: false,
          planMode: false,
          resume: false,
        },
      }),
      'utf8',
    );

    const loaded = await client.call('providers.reload', {});
    const rejected = loaded.rejected.find((entry) => entry.file === file);
    expect(rejected?.field).toBe('login.command');
    expect(rejected?.message).toContain('must name an executable');
  });
});
