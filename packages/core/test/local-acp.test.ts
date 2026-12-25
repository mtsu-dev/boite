import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, beforeEach, expect, spyOn, test } from 'bun:test';
import { RpcErrorCode, type RpcEvents } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { countProcesses, readScriptedLog } from './scripted-provider.ts';
import { InstallManager, type InstallSink } from '../src/providers/install.ts';
import { settleRemovals } from '../src/providers/removals.ts';
import { savedCatalogContext } from '../src/providers/saved-catalogs.ts';
import * as paths from '../src/paths.ts';

/** The fake ACP agent, started the way an owner would type it: `bun <fixture>`. */
const FAKE_AGENT = fileURLToPath(new URL('./fixtures/acp-agent.ts', import.meta.url));

let harness: TestCore;
let client: CoreClient;
let logFile = '';

beforeEach(async () => {
  // Only the descriptor's own environment may tell the agent where to log.
  delete process.env['ACP_FAKE_LOG'];
  harness = await startTestCore();
  client = await harness.connect();
  logFile = join(harness.dataDir, 'local-acp.log');
});

afterEach(async () => {
  await harness.stop();
});

async function refusal(call: Promise<unknown>): Promise<{ code: number; data: Record<string, unknown> }> {
  try {
    await call;
  } catch (error) {
    const { rpc } = error as { rpc: { code: number; data: Record<string, unknown> } };
    return { code: rpc.code, data: rpc.data };
  }
  throw new Error('the call was answered');
}

test('a local ACP command becomes a provider that runs a turn with its literal arguments and environment, and leaves again', async () => {
  const updates: RpcEvents['providers.updated'][] = [];
  client.on('providers.updated', (payload) => updates.push(payload));

  // A permissive umask, so the mode check below fails on a file written without its own mode.
  const umask = process.umask(0o022);
  const added = await client.call('providers.addLocal', {
    name: '  Local Fake  ',
    command: 'bun',
    args: [FAKE_AGENT, 'two words', '$HOME', '--profile=acp'],
    env: { ACP_FAKE_LOG: logFile, ACP_FAKE_ARGV: '1' },
  }).finally(() => process.umask(umask));
  expect(added.providerId).toBe('local-fake');
  expect(added.rejected).toEqual([]);
  expect(added.loaded.find((entry) => entry.id === 'local-fake')).toMatchObject({
    name: 'Local Fake', protocol: 'acp', source: 'user', available: true, login: false, enabled: true,
  });
  expect(updates.at(-1)?.loaded.some((entry) => entry.id === 'local-fake')).toBe(true);
  const file = join(harness.dataDir, 'providers', 'local-fake.json');
  expect(JSON.parse(readFileSync(file, 'utf8'))).toMatchObject({ id: 'local-fake', protocol: 'acp', auth: { kind: 'none' } });
  // Its environment values are plain text: only the owner reads the file.
  if (process.platform !== 'win32') expect(statSync(file).mode & 0o777).toBe(0o600);

  // No login of its own: the default account is the agent's own configuration.
  const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'local-fake');
  expect(account).toMatchObject({ isolationDir: null, status: 'ok' });

  const project = await client.call('projects.add', { path: harness.dataDir, name: 'local' });
  const thread = await client.call('threads.create', { projectId: project.id, providerId: 'local-fake', accountId: account!.id, title: 'local' });
  const processes = countProcesses(client, thread.id);
  await client.call('threads.subscribe', { threadId: thread.id });
  const finished = client.next('turn.finished', (turn) => turn.threadId === thread.id, 20_000);
  await client.call('turns.start', { threadId: thread.id, prompt: 'hello' });
  expect((await finished).status).toBe('done');
  expect(readScriptedLog(logFile)).toContain(`argv ${JSON.stringify(['two words', '$HOME', '--profile=acp'])}`);

  const removed = await client.call('providers.removeLocal', { providerId: 'local-fake' });
  expect(removed.loaded.some((entry) => entry.id === 'local-fake')).toBe(false);
  expect(existsSync(file)).toBe(false);
  expect(updates.at(-1)?.loaded.some((entry) => entry.id === 'local-fake')).toBe(false);
  // The warm agent is released with it, and the account waits for the same id to load again.
  await waitFor(() => processes.started.length > 0 && processes.exited.length === processes.started.length);
  expect((await client.call('accounts.list', {})).some((entry) => entry.id === account!.id)).toBe(true);
});

test('agy acp finds a per-user install outside PATH and keeps the CLI configuration', async () => {
  const windows = process.platform === 'win32';
  const bin = windows ? join(harness.dataDir, 'agy', 'bin') : join(harness.dataDir, '.local', 'bin');
  const agy = join(bin, windows ? 'agy.exe' : 'agy');
  mkdirSync(bin, { recursive: true });
  const fixture = fileURLToPath(new URL('./fixtures/antigravity-agent.ts', import.meta.url));
  if (windows) writeFileSync(agy, '');
  else writeFileSync(agy, `#!/bin/sh
[ "$1" = acp ] && [ "$#" = 1 ] && [ "$GOOGLE_CLOUD_PROJECT" = example-project ] || exit 1
export AGY_FAKE_LOG="${logFile}"
exec "${process.execPath}" "${fixture}"
`, { mode: 0o700 });
  const home = spyOn(paths, 'homePath').mockReturnValue(harness.dataDir);
  const original = { PATH: process.env.PATH, LOCALAPPDATA: process.env.LOCALAPPDATA, GOOGLE_CLOUD_PROJECT: process.env.GOOGLE_CLOUD_PROJECT, GEMINI_HOME: process.env.GEMINI_HOME };
  try {
    process.env.PATH = harness.dataDir;
    process.env.LOCALAPPDATA = harness.dataDir;
    process.env.GOOGLE_CLOUD_PROJECT = 'example-project';
    process.env.GEMINI_HOME = harness.dataDir;
    mkdirSync(join(harness.dataDir, 'antigravity-acp'));
    const providerId = 'antigravity';
    const input = { providerId, label: 'Work', antigravityCli: 'agy' };
    const missing = await refusal(client.call('accounts.add', { ...input, antigravityCli: join(bin, 'missing', 'agy') }));
    expect(missing.data['field']).toBe('antigravityCli');
    const account = await client.call('accounts.add', input);
    expect(account).toMatchObject({ providerId, isolationDir: null, status: 'ok' });
    expect(harness.core.providers.summary(providerId)).toMatchObject({ available: true, executable: agy });
    expect((await client.call('accounts.list', {})).filter(a => a.providerId === providerId)).toHaveLength(1);
    expect((await refusal(client.call('accounts.add', input))).code).toBe(RpcErrorCode.Refused);
    const personal = await client.call('accounts.add', { providerId, label: 'Personal' });
    expect(personal.isolationDir).not.toBeNull();
    expect(harness.core.accounts.accountEnv(personal, harness.core.providers.require(providerId))['GEMINI_HOME']).toBe(personal.isolationDir!);
    expect(harness.core.providers.list().loaded.filter(p => p.id.startsWith('antigravity'))).toHaveLength(1);
    // The interactive login uses the linked executable itself, without the ACP server arguments.
    const login = { accountId: account.id, cols: 80, rows: 24 };
    const open = spyOn(harness.core.terminals, 'open').mockImplementation((id, options) => {
      options.onExit?.();
      return { id, cwd: options.cwd, output: '' };
    });
    // An empty file stands for the CLI on Windows: it lists nothing.
    const listed = windows ? null : client.next('providers.probed', probed => probed.accountId === account.id, 20_000);
    try {
      await client.call('accounts.loginTerminal', login);
      expect(open).toHaveBeenCalledWith('login:' + account.id, expect.objectContaining({ type: [agy], cwd: harness.dataDir }));
      expect(open.mock.calls[0]?.[1].env?.['GOOGLE_CLOUD_PROJECT']).toBe('example-project');
      expect(open.mock.calls[0]?.[1].env?.['GEMINI_HOME']).toBe(harness.dataDir);
      expect((await refusal(client.call('accounts.loginTerminal', { ...login, accountId: personal.id }))).code).toBe(RpcErrorCode.Refused);
      expect(open).toHaveBeenCalledTimes(1);
    } finally { open.mockRestore(); }
    const limits = await harness.core.quotas.list();
    expect(limits.find(row => row.accountId === account.id)).toMatchObject({ status: 'unsupported', error: null });
    const project = await client.call('projects.add', { path: harness.dataDir, name: 'local' });
    // A personal sign-in can outlive the managed installation. Only the CLI is installed here.
    writeFileSync(join(personal.isolationDir!, 'antigravity-acp', 'acp_token.json'), '{}');
    expect((await client.call('accounts.check', { accountId: personal.id })).status).toBe('ok');
    const managed = await client.call('threads.create', { projectId: project.id, providerId, accountId: personal.id, title: 'personal' });
    const unavailable = await refusal(client.call('turns.start', { threadId: managed.id, prompt: 'personal' }));
    expect(unavailable.code).toBe(RpcErrorCode.Unavailable);
    expect(harness.core.journal.listTurns(managed.id)).toEqual([]);
    const thread = await client.call('threads.create', { projectId: project.id, providerId, accountId: account.id, title: 'local' });
    const core = harness.core;
    const env = () => core.accounts.accountEnv(account, core.providers.require(providerId));
    // The sign-in reads the models behind its answer: the gateway must refuse a list already kept too.
    await listed;
    const gateway = { kind: 'douane', baseUrl: 'http://127.0.0.1:9/v1', dashboardUrl: 'http://127.0.0.1:9/admin/' } as const;
    core.settings.set({ subscriptionProxy: { ...gateway, enabled: true } });
    try {
      expect(env).toThrow(/gateway/);
      expect((await refusal(client.call('accounts.loginTerminal', login))).code).toBe(RpcErrorCode.Refused);
      expect(savedCatalogContext(core, providerId, account.id)).toBeNull();
      expect((await refusal(client.call('providers.probe', { providerId, accountId: account.id }))).code).toBe(RpcErrorCode.Refused);
      expect((await refusal(client.call('turns.start', { threadId: thread.id, prompt: 'blocked' }))).code).toBe(RpcErrorCode.Refused);
      expect(core.journal.listTurns(thread.id)).toEqual([]);
    } finally { core.settings.set({ subscriptionProxy: { ...gateway, enabled: false } }); }
    renameSync(agy, agy + '.offline');
    try {
      expect(env).toThrow(/Reconnect the Antigravity CLI/);
      expect(savedCatalogContext(core, providerId, account.id)).toBeNull();
    } finally { renameSync(agy + '.offline', agy); }
    if (windows) return;
    await client.call('providers.probe', { providerId, accountId: account.id });
    await client.call('threads.subscribe', { threadId: thread.id });
    const finished = client.next('turn.finished', (turn) => turn.threadId === thread.id, 20_000);
    await client.call('turns.start', { threadId: thread.id, prompt: 'hello' });
    const result = await finished;
    expect(result.status, JSON.stringify(result)).toBe('done');
    const log = readScriptedLog(logFile);
    expect(log).toContain('env GEMINI_HOME=' + harness.dataDir);
    expect(log).not.toContain('authenticate oauth-personal');
    await client.call('accounts.remove', { accountId: account.id });
    expect(harness.core.providers.summary(providerId)?.available).toBe(false);
    expect(existsSync(agy)).toBe(true);
    expect((await client.call('accounts.add', { ...input, antigravityCli: agy })).isolationDir).toBeNull();
  } finally {
    home.mockRestore();
    for (const [key, value] of Object.entries(original)) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
  }
});

test('a local ACP command is refused with its field before anything is written', async () => {
  const add = (patch: Record<string, unknown>) =>
    refusal(client.call('providers.addLocal', { name: 'Mine', command: 'bun', args: [], env: {}, ...patch }));

  expect(await add({ name: 'Echo' })).toMatchObject({ code: RpcErrorCode.InvalidParams, data: { field: 'name', providerId: 'echo' } });
  expect(await add({ name: '   ' })).toMatchObject({ code: RpcErrorCode.InvalidParams, data: { field: 'name' } });
  expect(await add({ command: join('relative', 'agent') })).toMatchObject({ code: RpcErrorCode.InvalidParams, data: { field: 'command' } });
  expect(await add({ command: 'no-such-agent-anywhere' })).toMatchObject({
    code: RpcErrorCode.InvalidParams, data: { field: 'command', expected: 'a program this machine can start' },
  });
  expect(await add({ command: join(harness.dataDir, 'missing-agent') })).toMatchObject({ code: RpcErrorCode.InvalidParams, data: { field: 'command' } });
  expect(await add({ args: ['ok', ''] })).toMatchObject({ code: RpcErrorCode.InvalidParams, data: { field: 'args[1]' } });
  expect(await add({ env: { '1BAD': 'x' } })).toMatchObject({ code: RpcErrorCode.InvalidParams, data: { field: 'env.1BAD' } });
  expect(await add({ env: { GOOD: '' } })).toMatchObject({ code: RpcErrorCode.InvalidParams, data: { field: 'env.GOOD' } });
  expect(existsSync(join(harness.dataDir, 'providers'))).toBe(false);

  // A file written by hand under that id is never overwritten.
  mkdirSync(join(harness.dataDir, 'providers'), { recursive: true });
  writeFileSync(join(harness.dataDir, 'providers', 'mine.json'), '{ "not": "loaded" }', 'utf8');
  expect(await add({})).toMatchObject({ code: RpcErrorCode.InvalidParams, data: { field: 'name', providerId: 'mine' } });
  expect(readFileSync(join(harness.dataDir, 'providers', 'mine.json'), 'utf8')).toBe('{ "not": "loaded" }');

  // A default account that cannot be stored fails the reload after the provider loaded: neither the file nor the provider stays.
  const ensureDefaults = harness.core.accounts.ensureDefaults.bind(harness.core.accounts);
  let failed = false;
  harness.core.accounts.ensureDefaults = () => {
    if (failed) return ensureDefaults();
    failed = true;
    throw new Error('the journal refused the write');
  };
  expect((await add({ name: 'Unstored' })).code).toBe(RpcErrorCode.Internal);
  expect(failed).toBe(true);
  expect(existsSync(join(harness.dataDir, 'providers', 'unstored.json'))).toBe(false);
  expect((await client.call('providers.list', {})).loaded.some((entry) => entry.id === 'unstored')).toBe(false);
});

test('removing a provider is refused for a shipped one, an unknown one and one with a turn running', async () => {
  expect(await refusal(client.call('providers.removeLocal', { providerId: 'echo' }))).toMatchObject({ code: RpcErrorCode.Refused, data: { field: 'providerId' } });
  expect(await refusal(client.call('providers.removeLocal', { providerId: 'nope' }))).toMatchObject({ code: RpcErrorCode.NotFound });

  await client.call('providers.addLocal', { name: 'Slow', command: 'bun', args: [FAKE_AGENT], env: { ACP_FAKE_LOG: logFile } });
  const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'slow')!;
  const project = await client.call('projects.add', { path: harness.dataDir, name: 'local' });
  const thread = await client.call('threads.create', { projectId: project.id, providerId: 'slow', accountId: account.id, title: 'slow' });
  await client.call('turns.start', { threadId: thread.id, prompt: '[slow]' });
  await waitFor(() => readScriptedLog(logFile).includes('waiting for cancel'), 20_000);
  expect(await refusal(client.call('providers.removeLocal', { providerId: 'slow' }))).toMatchObject({ code: RpcErrorCode.Refused, data: { providerId: 'slow' } });
  expect(existsSync(join(harness.dataDir, 'providers', 'slow.json'))).toBe(true);
  await client.call('turns.stop', { threadId: thread.id });
  await waitFor(() => !['queued', 'running', 'waiting'].includes(harness.core.threads.get(thread.id).status));
  expect((await client.call('providers.removeLocal', { providerId: 'slow' })).loaded.some((entry) => entry.id === 'slow')).toBe(false);
});

test('a local ACP command added while reloads run or wait is written only at its turn, so a refused account fails its own add', async () => {
  const gates: (() => void)[] = [];
  const settle = spyOn(harness.core.providers, 'settle').mockImplementation(() => new Promise<void>((resolve) => { gates.push(resolve); }));
  // The journal refuses the new provider's default account once.
  const ensureDefaults = harness.core.accounts.ensureDefaults.bind(harness.core.accounts);
  let refused = false;
  harness.core.accounts.ensureDefaults = () => {
    if (!refused && harness.core.providers.get('queued') !== undefined) {
      refused = true;
      throw new Error('the journal refused the write');
    }
    return ensureDefaults();
  };
  const outcome = (call: Promise<unknown>) => call.then(() => 'ok', (error: { rpc?: { code: number } }) => `failed ${error.rpc?.code}`);
  const running = outcome(client.call('providers.reload', {}));
  await waitFor(() => gates.length === 1);
  const waiting = outcome(client.call('providers.reload', {}));
  const added = outcome(client.call('providers.addLocal', { name: 'Queued', command: 'bun', args: [FAKE_AGENT], env: {} }));
  let settled = false;
  const all = Promise.all([running, waiting, added]).finally(() => { settled = true; });
  for (let opened = 0; !settled;) {
    if (gates.length > opened) gates[opened++]!();
    await Bun.sleep(20);
  }
  expect(await all).toEqual(['ok', 'ok', `failed ${RpcErrorCode.Internal}`]);
  expect(existsSync(join(harness.dataDir, 'providers', 'queued.json'))).toBe(false);
  settle.mockRestore();
  expect((await client.call('providers.list', {})).loaded.some((entry) => entry.id === 'queued')).toBe(false);
});

test('removing a local ACP command that waits behind a reload is refused when a turn of it started meanwhile', async () => {
  await client.call('providers.addLocal', { name: 'Slow', command: 'bun', args: [FAKE_AGENT], env: { ACP_FAKE_LOG: logFile } });
  const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'slow')!;
  const project = await client.call('projects.add', { path: harness.dataDir, name: 'local' });
  const thread = await client.call('threads.create', { projectId: project.id, providerId: 'slow', accountId: account.id, title: 'slow' });
  // A reload holds the queue on its version reads; the removal waits behind it, idle when asked.
  let open!: () => void;
  spyOn(harness.core.providers, 'settle').mockImplementationOnce(() => new Promise<void>((resolve) => { open = resolve; }));
  const reloaded = client.call('providers.reload', {});
  await waitFor(() => open !== undefined);
  const removed = refusal(client.call('providers.removeLocal', { providerId: 'slow' }));
  await Bun.sleep(50);
  await client.call('turns.start', { threadId: thread.id, prompt: '[slow]' });
  await waitFor(() => readScriptedLog(logFile).includes('waiting for cancel'), 20_000);
  open();
  await reloaded;
  expect(await removed).toMatchObject({ code: RpcErrorCode.Refused, data: { providerId: 'slow' } });
  expect(existsSync(join(harness.dataDir, 'providers', 'slow.json'))).toBe(true);
  await client.call('turns.stop', { threadId: thread.id });
  await waitFor(() => !['queued', 'running', 'waiting'].includes(harness.core.threads.get(thread.id).status));
});

test('an install that ends while a local ACP command is added leaves that add to store its default account itself', async () => {
  // A core whose install sink the test holds: an install's end is played into it.
  await harness.stop();
  const attach = spyOn(InstallManager.prototype, 'attach');
  harness = await startTestCore();
  client = await harness.connect();
  const sink = attach.mock.calls[0]![0] as InstallSink;
  attach.mockRestore();
  const gates: (() => void)[] = [];
  const settle = spyOn(harness.core.providers, 'settle').mockImplementation(() => new Promise<void>((resolve) => { gates.push(resolve); }));
  const ensureDefaults = harness.core.accounts.ensureDefaults.bind(harness.core.accounts);
  let refused = false;
  harness.core.accounts.ensureDefaults = () => {
    if (!refused && harness.core.providers.get('queued') !== undefined) {
      refused = true;
      throw new Error('the journal refused the write');
    }
    return ensureDefaults();
  };
  const added = refusal(client.call('providers.addLocal', { name: 'Queued', command: 'bun', args: [FAKE_AGENT], env: {} }));
  await waitFor(() => gates.length === 1);
  // The add loaded its descriptor and waits on its reads: an install of another agent ends now.
  sink.updated('echo');
  let settled = false;
  const outcome = added.finally(() => { settled = true; });
  for (let opened = 0; !settled;) {
    if (gates.length > opened) gates[opened++]!();
    await Bun.sleep(20);
  }
  expect(await outcome).toMatchObject({ code: RpcErrorCode.Internal });
  expect(existsSync(join(harness.dataDir, 'providers', 'queued.json'))).toBe(false);
  settle.mockRestore();
  expect((await client.call('providers.list', {})).loaded.some((entry) => entry.id === 'queued')).toBe(false);
});

test('a reload whose second new default account the journal refuses stores none of them', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const dir = join(harness.dataDir, 'providers');
  const first = JSON.parse(readFileSync(join(dir, 'first.json'), 'utf8')) as Record<string, unknown>;
  for (const id of ['second', 'third']) writeFileSync(join(dir, `${id}.json`), JSON.stringify({ ...first, id, name: id, shortName: id }));
  const heard: string[] = [];
  client.on('accounts.updated', (account) => { heard.push(account.providerId); });
  const putAccount = harness.core.journal.putAccount.bind(harness.core.journal);
  let writes = 0;
  const refuse = spyOn(harness.core.journal, 'putAccount').mockImplementation((account) => {
    if (++writes === 2) throw new Error('the journal refused the write');
    putAccount(account);
  });
  expect((await refusal(client.call('providers.reload', {}))).code).toBe(RpcErrorCode.Internal);
  refuse.mockRestore();
  const added = async () => (await client.call('accounts.list', {})).map((account) => account.providerId).filter((id) => id === 'second' || id === 'third').sort();
  expect(await added()).toEqual([]);
  expect(harness.core.providers.get('second')).toBeUndefined();
  await Bun.sleep(50);
  expect(heard.filter((id) => id === 'second' || id === 'third')).toEqual([]);
  // Once the journal takes them, the next reload stores both.
  await client.call('providers.reload', {});
  expect(await added()).toEqual(['second', 'third']);
});

test('a reload whose new default account the journal refuses to mark checked stores none of them, and keeps the text a stream had buffered', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const dir = join(harness.dataDir, 'providers');
  const first = JSON.parse(readFileSync(join(dir, 'first.json'), 'utf8')) as Record<string, unknown>;
  for (const id of ['second', 'third']) writeFileSync(join(dir, `${id}.json`), JSON.stringify({ ...first, id, name: id, shortName: id }));
  // A finished message's late text waits in the 16 ms buffer as the default accounts are written.
  const journal = harness.core.journal;
  journal.putMessage({ id: 'msg-late', threadId: 'thr-late', turnId: 'turn-late', role: 'assistant', state: 'complete', createdAt: Date.now(), parts: [{ type: 'text', text: 'kept' }] });
  const ensureDefaults = harness.core.accounts.ensureDefaults.bind(harness.core.accounts);
  const late = spyOn(harness.core.accounts, 'ensureDefaults').mockImplementation((commit) => {
    if (!journal.getMessage('msg-late')?.parts.some((part) => part.type === 'text' && part.text.endsWith('late'))) journal.appendDelta('thr-late', 'msg-late', 0, ' and late');
    ensureDefaults(commit);
  });
  const heard: string[] = [];
  client.on('accounts.updated', (account) => { heard.push(account.providerId); });
  const append = journal.append.bind(journal);
  const refuse = spyOn(journal, 'append').mockImplementation(((event, apply) => {
    if (event.type === 'account.checked' && (event.payload as { providerId?: string }).providerId === 'third') throw new Error('the journal refused the write');
    return append(event, apply);
  }) as typeof journal.append);
  expect((await refusal(client.call('providers.reload', {}))).code).toBe(RpcErrorCode.Internal);
  refuse.mockRestore();
  late.mockRestore();
  const added = async () => (await client.call('accounts.list', {})).map((account) => account.providerId).filter((id) => id === 'second' || id === 'third').sort();
  expect(await added()).toEqual([]);
  expect(harness.core.providers.get('second')).toBeUndefined();
  await Bun.sleep(50);
  expect(heard.filter((id) => id === 'second' || id === 'third')).toEqual([]);
  journal.flushDeltas();
  expect(journal.getMessage('msg-late')?.parts).toEqual([{ type: 'text', text: 'kept and late' }]);
  await client.call('providers.reload', {});
  expect(await added()).toEqual(['second', 'third']);
});

test('a gateway turned on while a reload holds creates no account for a provider that reload has not announced', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const dir = join(harness.dataDir, 'providers');
  const first = JSON.parse(readFileSync(join(dir, 'first.json'), 'utf8')) as Record<string, unknown>;
  writeFileSync(join(dir, 'second.json'), JSON.stringify({ ...first, id: 'second', name: 'second', shortName: 'second' }));
  const providers = harness.core.providers;
  const load = providers.load.bind(providers);
  const settle = providers.settle.bind(providers);
  let armed = false;
  let open: (() => void) | undefined;
  spyOn(providers, 'settle').mockImplementation(() => {
    if (!armed) return settle();
    armed = false;
    return new Promise<void>((resolve) => { open = resolve; });
  });
  spyOn(providers, 'load').mockImplementation(() => { armed = true; return load(); });
  const heard: string[] = [];
  client.on('accounts.updated', (account) => { heard.push(account.providerId); });
  const reloaded = client.call('providers.reload', {});
  await waitFor(() => open !== undefined);
  // A provider the gateway serves, so that turning it on adopts the default accounts.
  const available = providers.available.bind(providers);
  spyOn(providers, 'available').mockImplementationOnce(() => [...available(), { ...available()[0]!, id: 'grok', protocol: 'acp' }]);
  harness.core.settings.set({ subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: 'http://127.0.0.1:9/v1', dashboardUrl: 'http://127.0.0.1:9/admin/' } });
  await Bun.sleep(50);
  expect(harness.core.accounts.list().some((account) => account.providerId === 'second')).toBe(false);
  expect(heard).not.toContain('second');
  open!();
  await reloaded;
  await waitFor(() => heard.includes('second'));
  expect(harness.core.accounts.list().filter((account) => account.providerId === 'second')).toHaveLength(1);
});

test('a removal whose reload passed answers once the provider left, even when its file set aside cannot be deleted', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const file = join(harness.dataDir, 'providers', 'first.json');
  const aside = `${file}.removing`;
  // Something holds what was set aside (an antivirus on Windows): deleting it fails.
  const ensureDefaults = harness.core.accounts.ensureDefaults.bind(harness.core.accounts);
  const locked = spyOn(harness.core.accounts, 'ensureDefaults').mockImplementationOnce((commit) => {
    rmSync(aside, { force: true });
    mkdirSync(join(aside, 'held'), { recursive: true });
    ensureDefaults(commit);
  });
  const list = await client.call('providers.removeLocal', { providerId: 'first' });
  locked.mockRestore();
  expect(list.loaded.some((entry) => entry.id === 'first')).toBe(false);
  expect(existsSync(file)).toBe(false);
  // Recorded removed, so the next start deletes it rather than putting it back.
  expect(harness.core.journal.getSetting('provider-removed:first.json')).toBe(true);
  expect((await client.call('providers.reload', {})).loaded.some((entry) => entry.id === 'first')).toBe(false);
  rmSync(aside, { recursive: true, force: true });
});

test('at the next start, a file set aside by a removal that passed is deleted and one whose removal never finished comes back', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const descriptor = JSON.parse(readFileSync(join(harness.dataDir, 'providers', 'first.json'), 'utf8')) as Record<string, unknown>;
  const dataDir = mkdtempSync(join(tmpdir(), 'boite-local-removing-'));
  const dir = join(dataDir, 'providers');
  mkdirSync(dir, { recursive: true });
  // Removals the journal recorded: one whose file was locked at the time, one it cannot delete yet (a folder here),
  // and a record whose file is gone.
  const before = await startTestCore({ dataDir });
  for (const name of ['gone.json', 'held.json', 'lone.json']) before.core.journal.setSetting(`provider-removed:${name}`, true);
  await before.stop();
  writeFileSync(join(dir, 'gone.json.removing'), '{"env":{"TOKEN":"secret"}}', { mode: 0o600 });
  mkdirSync(join(dir, 'held.json.removing', 'inside'), { recursive: true });
  // Its reload failed and the rename back too: the only copy of a provider the clients still list.
  writeFileSync(join(dir, 'back.json.removing'), JSON.stringify({ ...descriptor, id: 'back', name: 'back', shortName: 'back' }), { mode: 0o600 });
  // A name that is no descriptor's is not the start's to touch.
  writeFileSync(join(dir, 'notes.removing'), 'mine');
  const again = await startTestCore({ dataDir });
  try {
    expect(readdirSync(dir).sort()).toEqual(['back.json', 'held.json.removing', 'notes.removing']);
    expect(again.core.providers.get('back')).toBeDefined();
    expect(['gone.json', 'held.json', 'lone.json'].map((name) => again.core.journal.getSetting(`provider-removed:${name}`))).toEqual([undefined, true, undefined]);
  } finally {
    await again.stop();
    rmSync(dataDir, { recursive: true, force: true });
  }
});

test('a gateway turned on during a reload that fails keeps the refusals of an agent only that reload made it serve', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const providers = harness.core.providers;
  const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'first')!;
  const mark = `account-auth-rejected:${account.id}`;
  harness.core.journal.setSetting(mark, true);
  const load = providers.load.bind(providers);
  const settle = providers.settle.bind(providers);
  let armed = false;
  let fail: ((error: Error) => void) | undefined;
  spyOn(providers, 'settle').mockImplementation(() => {
    if (!armed) return settle();
    armed = false;
    return new Promise<void>((_, reject) => { fail = reject; });
  });
  // The reload reads a descriptor of the agent the gateway would serve, then fails and puts the last one back.
  spyOn(providers, 'load').mockImplementation(() => {
    armed = true;
    const result = load();
    const entries = (providers as unknown as { entries: Map<string, { descriptor: Record<string, unknown> }> }).entries;
    const entry = entries.get('first')!;
    entries.set('first', { ...entry, descriptor: { ...entry.descriptor, protocol: 'claude-sdk' } });
    return result;
  });
  const reloaded = refusal(client.call('providers.reload', {}));
  await waitFor(() => fail !== undefined);
  harness.core.settings.set({ subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: 'http://127.0.0.1:9/v1', dashboardUrl: 'http://127.0.0.1:9/admin/' } });
  fail!(new Error('the version read failed'));
  await reloaded;
  await Bun.sleep(50);
  expect(providers.get('first')?.protocol).toBe('acp');
  expect(harness.core.journal.getSetting(mark)).toBe(true);
});

test('a gateway change clears the sign-in refusals it answers for at once, and a refusal recorded during a reload stays', async () => {
  const providers = harness.core.providers;
  const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'echo')!;
  const mark = `account-auth-rejected:${account.id}`;
  harness.core.journal.setSetting(mark, true);
  // Echo stands for an agent the gateway serves.
  const get = providers.get.bind(providers);
  spyOn(providers, 'get').mockImplementation((id) => {
    const provider = get(id);
    return id === 'echo' && provider !== undefined ? { ...provider, protocol: 'claude-sdk' } : provider;
  });
  const announced = providers.announcedDescriptor.bind(providers);
  spyOn(providers, 'announcedDescriptor').mockImplementation((id) => {
    const provider = announced(id);
    return id === 'echo' && provider !== undefined ? { ...provider, protocol: 'claude-sdk' } : provider;
  });
  const load = providers.load.bind(providers);
  const settle = providers.settle.bind(providers);
  let armed = false;
  let open: (() => void) | undefined;
  spyOn(providers, 'settle').mockImplementation(() => {
    if (!armed) return settle();
    armed = false;
    return new Promise<void>((resolve) => { open = resolve; });
  });
  spyOn(providers, 'load').mockImplementation(() => { armed = true; return load(); });
  const reloaded = client.call('providers.reload', {});
  await waitFor(() => open !== undefined);
  harness.core.settings.set({ subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: 'http://127.0.0.1:9/v1', dashboardUrl: 'http://127.0.0.1:9/admin/' } });
  // The refusal came from the agent's own sign-in, which the gateway now stands in for: it goes at once.
  expect(harness.core.journal.getSetting(mark)).toBeUndefined();
  // The gateway turned off again, the agent's own login refuses the account while the reload still runs.
  harness.core.settings.set({ subscriptionProxy: { enabled: false, kind: 'douane', baseUrl: 'http://127.0.0.1:9/v1', dashboardUrl: 'http://127.0.0.1:9/admin/' } });
  harness.core.journal.setSetting(mark, true);
  open!();
  await reloaded;
  await Bun.sleep(50);
  expect(harness.core.journal.getSetting(mark)).toBe(true);
});

test('a removal whose default accounts\' transaction fails at its commit keeps the descriptor and stores no account', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const file = join(harness.dataDir, 'providers', 'first.json');
  const before = readFileSync(file, 'utf8');
  // The same reload finds a descriptor written by hand meanwhile, so its default account opens the transaction.
  const first = JSON.parse(before) as Record<string, unknown>;
  writeFileSync(join(harness.dataDir, 'providers', 'second.json'), JSON.stringify({ ...first, id: 'second', name: 'second', shortName: 'second' }));
  const heard: string[] = [];
  client.on('accounts.updated', (account) => { heard.push(account.providerId); });
  // Everything the transaction wrote, then the COMMIT fails (a full disk): it all rolls back.
  const db = harness.core.journal.db;
  const transaction = db.transaction.bind(db);
  const failing = spyOn(db, 'transaction').mockImplementationOnce(((work: (...args: unknown[]) => unknown) => transaction((...args: unknown[]) => {
    work(...args);
    throw new Error('database or disk is full');
  })) as typeof db.transaction);
  expect((await refusal(client.call('providers.removeLocal', { providerId: 'first' }))).code).toBe(RpcErrorCode.Internal);
  failing.mockRestore();
  await Bun.sleep(50);
  expect(harness.core.providers.get('first')).toBeDefined();
  expect(readFileSync(file, 'utf8')).toBe(before);
  expect(harness.core.journal.getSetting('provider-removed:first.json')).toBeUndefined();
  expect(harness.core.accounts.list().some((account) => account.providerId === 'second')).toBe(false);
  expect(heard).not.toContain('second');
});

test('an account added for a provider a reload read waits for that reload, and is refused when it fails', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const dir = join(harness.dataDir, 'providers');
  const first = JSON.parse(readFileSync(join(dir, 'first.json'), 'utf8')) as Record<string, unknown>;
  writeFileSync(join(dir, 'second.json'), JSON.stringify({ ...first, id: 'second', name: 'second', shortName: 'second' }));
  const providers = harness.core.providers;
  const load = providers.load.bind(providers);
  const settle = providers.settle.bind(providers);
  let armed = false;
  let fail: ((error: Error) => void) | undefined;
  spyOn(providers, 'settle').mockImplementation(() => {
    if (!armed) return settle();
    armed = false;
    return new Promise<void>((_, reject) => { fail = reject; });
  });
  spyOn(providers, 'load').mockImplementation(() => { armed = true; return load(); });
  const reloaded = refusal(client.call('providers.reload', {}));
  await waitFor(() => fail !== undefined);
  expect(providers.get('second')).toBeDefined();
  const added = refusal(client.call('accounts.add', { providerId: 'second', label: 'Work', useDefaultLocation: true }));
  await Bun.sleep(50);
  expect(harness.core.accounts.list().some((account) => account.providerId === 'second')).toBe(false);
  fail!(new Error('the version read failed'));
  await reloaded;
  expect((await added).code).not.toBe(0);
  expect(harness.core.accounts.list().some((account) => account.providerId === 'second')).toBe(false);
});

test('removing a provider whose only file an earlier failed removal left aside deletes that file', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const file = join(harness.dataDir, 'providers', 'first.json');
  // The earlier removal's reload failed and its rename back too: the provider is listed, its file is aside.
  renameSync(file, `${file}.removing`);
  const list = await client.call('providers.removeLocal', { providerId: 'first' });
  expect(list.loaded.some((entry) => entry.id === 'first')).toBe(false);
  expect(readdirSync(join(harness.dataDir, 'providers')).filter((name) => name.startsWith('first.'))).toEqual([]);
});

test('a gateway turned on during a reload that passes clears the refusals of an agent that reload made it serve, not one recorded since', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  await client.call('providers.addLocal', { name: 'Second', command: 'bun', args: [FAKE_AGENT], env: {} });
  const providers = harness.core.providers;
  const accounts = await client.call('accounts.list', {});
  const first = accounts.find((entry) => entry.providerId === 'first')!;
  const second = accounts.find((entry) => entry.providerId === 'second')!;
  harness.core.journal.setSetting(`account-auth-rejected:${first.id}`, true);
  harness.core.journal.setSetting(`account-auth-rejected:${second.id}`, true);
  const load = providers.load.bind(providers);
  const settle = providers.settle.bind(providers);
  let armed = false;
  let open: (() => void) | undefined;
  spyOn(providers, 'settle').mockImplementation(() => {
    if (!armed) return settle();
    armed = false;
    return new Promise<void>((resolve) => { open = resolve; });
  });
  // The reload reads both agents as ones the gateway serves, and passes.
  spyOn(providers, 'load').mockImplementation(() => {
    armed = true;
    const result = load();
    const entries = (providers as unknown as { entries: Map<string, { descriptor: Record<string, unknown> }> }).entries;
    for (const id of ['first', 'second']) {
      const entry = entries.get(id)!;
      entries.set(id, { ...entry, descriptor: { ...entry.descriptor, protocol: 'claude-sdk' } });
    }
    return result;
  });
  const reloaded = client.call('providers.reload', {});
  await waitFor(() => open !== undefined);
  harness.core.settings.set({ subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: 'http://127.0.0.1:9/v1', dashboardUrl: 'http://127.0.0.1:9/admin/' } });
  // Refused again by its own login after the change.
  harness.core.accounts.authenticationFailed(second.id);
  open!();
  await reloaded;
  await waitFor(() => harness.core.journal.getSetting(`account-auth-rejected:${first.id}`) === undefined);
  expect(harness.core.journal.getSetting(`account-auth-rejected:${second.id}`)).toBe(true);
});

test('a gateway turned on and off again during a reload that then serves an agent keeps that agent\'s refusal', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const providers = harness.core.providers;
  const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'first')!;
  const mark = `account-auth-rejected:${account.id}`;
  harness.core.journal.setSetting(mark, true);
  const load = providers.load.bind(providers);
  const settle = providers.settle.bind(providers);
  let armed = false;
  let open: (() => void) | undefined;
  spyOn(providers, 'settle').mockImplementation(() => {
    if (!armed) return settle();
    armed = false;
    return new Promise<void>((resolve) => { open = resolve; });
  });
  spyOn(providers, 'load').mockImplementation(() => {
    armed = true;
    const result = load();
    const entries = (providers as unknown as { entries: Map<string, { descriptor: Record<string, unknown> }> }).entries;
    const entry = entries.get('first')!;
    entries.set('first', { ...entry, descriptor: { ...entry.descriptor, protocol: 'claude-sdk' } });
    return result;
  });
  const reloaded = client.call('providers.reload', {});
  await waitFor(() => open !== undefined);
  const proxy = { kind: 'douane', baseUrl: 'http://127.0.0.1:9/v1', dashboardUrl: 'http://127.0.0.1:9/admin/' } as const;
  harness.core.settings.set({ subscriptionProxy: { ...proxy, enabled: true } });
  harness.core.settings.set({ subscriptionProxy: { ...proxy, enabled: false } });
  open!();
  await reloaded;
  await Bun.sleep(100);
  // The agent's own login refused it, and no gateway stands in for that login now.
  expect(harness.core.journal.getSetting(mark)).toBe(true);
});

test('a default account whose files cannot be prepared is still stored, so the reload passes', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const dir = join(harness.dataDir, 'providers');
  const first = JSON.parse(readFileSync(join(dir, 'first.json'), 'utf8')) as Record<string, unknown>;
  writeFileSync(join(dir, 'second.json'), JSON.stringify({ ...first, id: 'second', name: 'second', shortName: 'second' }));
  const prepare = harness.core.accounts.prepare.bind(harness.core.accounts);
  const full = spyOn(harness.core.accounts, 'prepare').mockImplementation((account, provider) => {
    if (account.providerId === 'second') throw new Error('no space left on device');
    return prepare(account, provider);
  });
  const list = await client.call('providers.reload', {});
  full.mockRestore();
  expect(list.loaded.some((entry) => entry.id === 'second')).toBe(true);
  expect((await client.call('accounts.list', {})).some((account) => account.providerId === 'second')).toBe(true);
});

test('a removal whose reload fails keeps the descriptor, so the provider it puts back survives the next reload', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const file = join(harness.dataDir, 'providers', 'first.json');
  const before = readFileSync(file, 'utf8');
  // The disk takes no new file meanwhile: a directory sits where a rewrite would stage its copy.
  const staged = `${file}.${process.pid}.part`;
  const refuse = spyOn(harness.core.accounts, 'ensureDefaults').mockImplementationOnce(() => {
    mkdirSync(staged);
    throw new Error('the journal refused the write');
  });
  expect((await refusal(client.call('providers.removeLocal', { providerId: 'first' }))).code).toBe(RpcErrorCode.Internal);
  refuse.mockRestore();
  rmSync(staged, { recursive: true, force: true });
  expect(harness.core.providers.get('first')).toBeDefined();
  expect(existsSync(file) ? readFileSync(file, 'utf8') : null).toBe(before);
  if (process.platform !== 'win32') expect(statSync(file).mode & 0o777).toBe(0o600);
  expect(readdirSync(join(harness.dataDir, 'providers')).filter((name) => name.startsWith('first.'))).toEqual(['first.json']);
  const list = await client.call('providers.reload', {});
  expect(list.loaded.some((entry) => entry.id === 'first')).toBe(true);
});

test('an account checked while a removal of its provider waits on its reload keeps its status when that removal fails', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const providers = harness.core.providers;
  const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'first')!;
  const load = providers.load.bind(providers);
  const settle = providers.settle.bind(providers);
  let armed = false;
  let fail: ((error: Error) => void) | undefined;
  spyOn(providers, 'settle').mockImplementation(() => {
    if (!armed) return settle();
    armed = false;
    return new Promise<void>((_, reject) => { fail = reject; });
  });
  spyOn(providers, 'load').mockImplementation(() => { armed = true; return load(); });
  const removed = refusal(client.call('providers.removeLocal', { providerId: 'first' }));
  await waitFor(() => fail !== undefined);
  expect(providers.get('first')).toBeUndefined();
  const statusOf = (call: Promise<{ status: string }>) => call.then((answer) => answer.status, (error: Error) => error.message);
  const entered = spyOn(providers, 'betweenReloads');
  const checked = statusOf(client.call('accounts.check', { accountId: account.id }));
  const verified = statusOf(client.call('accounts.check', { accountId: account.id, refresh: true }));
  // Both reached the core while the removal holds its reload.
  await waitFor(() => entered.mock.calls.length >= 2);
  fail!(new Error('the version read failed'));
  expect((await removed).code).not.toBe(0);
  expect(providers.get('first')).toBeDefined();
  expect(await checked).toBe(account.status);
  expect(await verified).toBe(account.status);
  expect(harness.core.accounts.list().find((entry) => entry.id === account.id)?.status).toBe(account.status);
});

// Windows keeps no POSIX folder modes: a mode there neither hides a folder's names nor bars crossing it.
test.skipIf(process.platform === 'win32')('a folder of descriptors the core cannot read leaves a provider it already loaded to be turned off', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const dir = join(harness.dataDir, 'providers');
  // A removal that passed and whose file the disk kept: its record must outlive a sweep that cannot see the file.
  writeFileSync(join(dir, 'gone.json.removing'), '{}');
  harness.core.journal.setSetting('provider-removed:gone.json', true);
  chmodSync(dir, 0o000);
  try {
    const list = await client.call('providers.setEnabled', { providerId: 'first', enabled: false });
    expect(list.loaded.find((entry) => entry.id === 'first')?.enabled).toBe(false);
    expect(harness.core.journal.getSetting('provider-removed:gone.json')).toBe(true);
    // Listed but not reachable: the names are read, the files cannot be looked at.
    chmodSync(dir, 0o400);
    await client.call('providers.setEnabled', { providerId: 'first', enabled: true });
    expect(harness.core.journal.getSetting('provider-removed:gone.json')).toBe(true);
  } finally {
    chmodSync(dir, 0o755);
  }
  await client.call('providers.reload', {});
  expect(existsSync(join(dir, 'gone.json'))).toBe(false);
  expect(existsSync(join(dir, 'gone.json.removing'))).toBe(false);
});

test.skipIf(process.platform === 'win32')('a sweep whose folder sits in one it cannot cross keeps the removal records, as for a folder it cannot read', () => {
  const outer = mkdtempSync(join(harness.dataDir, 'outer-'));
  const dir = join(outer, 'providers');
  mkdirSync(dir);
  writeFileSync(join(dir, 'gone.json.removing'), '{}');
  harness.core.journal.setSetting('provider-removed:gone.json', true);
  const logged: string[] = [];
  chmodSync(outer, 0o000);
  try {
    settleRemovals(dir, harness.core.journal, (_level, message) => logged.push(message));
  } finally {
    chmodSync(outer, 0o755);
  }
  expect(harness.core.journal.getSetting('provider-removed:gone.json')).toBe(true);
  expect(logged.some((message) => message.includes('could not be read'))).toBe(true);
  // A folder that is not there holds no file: its records go.
  settleRemovals(join(outer, 'missing'), harness.core.journal, () => {});
  expect(harness.core.journal.getSetting('provider-removed:gone.json')).toBeUndefined();
});

test('a provider whose file a failed removal could not put back stays listed through the next reload', async () => {
  await client.call('providers.addLocal', { name: 'First', command: 'bun', args: [FAKE_AGENT], env: {} });
  const file = join(harness.dataDir, 'providers', 'first.json');
  // The removal's reload failed and so did its rename back: the provider is listed, its only file is aside, unrecorded.
  renameSync(file, `${file}.removing`);
  const list = await client.call('providers.reload', {});
  expect(list.loaded.some((entry) => entry.id === 'first')).toBe(true);
  expect(existsSync(file)).toBe(true);
});
