import { afterEach, expect, spyOn, test } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createAcpDriver } from '../src/drivers/acp.ts';
import { setDriver } from '../src/drivers/index.ts';
import { removeTranscripts } from '../src/threads/transcript-purge.ts';
import { openCodeChildEnv, openCodeServerReachable } from '../src/providers/opencode.ts';
import { echoThread, removeDir, startTestCore, waitFor, type TestCore } from './harness.ts';

let harness: TestCore | undefined;
const dirs: string[] = [];
afterEach(async () => {
  await harness?.stop();
  harness = undefined;
  for (const dir of dirs.splice(0)) removeDir(dir);
});

/** BoiteOS's layout: `agents/bin/opencode2` links to `agents/shim`, the real CLI sits elsewhere. */
function shimLayout(): { root: string; shim: string; linked: string; real: string } {
  const root = mkdtempSync(join(tmpdir(), 'boite-shim-'));
  dirs.push(root);
  mkdirSync(join(root, 'agents', 'bin'), { recursive: true });
  const shim = join(root, 'agents', 'shim');
  writeFileSync(shim, '#!/bin/sh\n', { mode: 0o755 });
  const linked = join(root, 'agents', 'bin', 'opencode2');
  symlinkSync('../shim', linked);
  const real = join(root, 'opencode2');
  writeFileSync(real, '#!/bin/sh\n', { mode: 0o755 });
  return { root, shim, linked, real };
}

// BoiteOS is Linux only, and the fixtures below are shell scripts and symlinks.
const linuxOnly = test.skipIf(process.platform === 'win32');

linuxOnly('only an OpenCode 2 behind the BoiteOS agent shim counts as out of reach', () => {
  const { shim, linked, real } = shimLayout();
  expect(openCodeServerReachable(linked, shim)).toBe(false);
  expect(openCodeServerReachable(shim, shim)).toBe(false);
  expect(openCodeServerReachable(real, shim)).toBe(true);
  // Without BoiteOS there is no shim, and every OpenCode 2 keeps its native server.
  expect(openCodeServerReachable(real, join(shim, 'missing'))).toBe(true);
});

linuxOnly('OpenCode 2 through the BoiteOS shim answers over ACP when its server port is out of reach', async () => {
  const { root, shim, linked } = shimLayout();
  const launches = join(root, 'launches.log');
  const fixture = join(import.meta.dir, 'fixtures/opencode2-server.ts');
  // The shim runs the CLI in a thread's network namespace: a server it starts
  // reports a loopback port the core cannot connect to.
  writeFileSync(shim, [
    '#!/bin/sh',
    `echo "$*" >> ${JSON.stringify(launches)}`,
    'case " $* " in *" serve "*) echo \'{"url":"http://127.0.0.1:9"}\'; exec cat >/dev/null;; esac',
    `exec ${JSON.stringify(process.execPath)} ${JSON.stringify(fixture)} "$@"`,
    '',
  ].join('\n'), { mode: 0o755 });
  const driver = createAcpDriver({ loadSdk: () => import('@agentclientprotocol/sdk/unstable'), agentShim: shim });
  const restore = setDriver('acp', driver);
  try {
    harness = await startTestCore();
    const owner = await harness.connect();
    const profile = { executable: [{ kind: 'file' as const, value: linked }], detect: {}, isolation: {}, launch: { args: ['acp'] } };
    Object.assign(harness.core.providers.require('opencode-v2'), { auth: { kind: 'none' }, env: {}, profiles: { windows: profile, linux: profile, macos: profile } });
    await owner.call('providers.setEnabled', { providerId: 'opencode-v2', enabled: true });
    const account = await owner.call('accounts.add', { providerId: 'opencode-v2', label: 'Fixture' });
    const project = await owner.call('projects.add', { path: harness.dataDir, name: 'Fixture' });
    const thread = await owner.call('threads.create', { projectId: project.id, accountId: account.id, providerId: 'opencode-v2' });
    await owner.call('turns.start', { threadId: thread.id, prompt: 'ping' });
    await waitFor(() => ['done', 'error', 'stopped'].includes(harness!.core.threads.get(thread.id).turns.at(-1)?.status ?? ''), 20_000);
    const current = harness.core.threads.get(thread.id);
    expect(current.turns.at(-1)?.status).toBe('done');
    expect(current.messages.some(message => message.role === 'assistant' && message.parts.some(part => part.type === 'text' && part.text.length > 0))).toBe(true);
    // Over ACP the warm session takes no input mid-turn, so the core must not offer it.
    await owner.call('turns.start', { threadId: thread.id, prompt: 'slow' });
    await waitFor(() => harness!.core.threads.get(thread.id).turns.at(-1)?.status === 'running' && harness!.core.threads.get(thread.id).turns.length === 2, 20_000);
    expect(harness.core.threads.canSteer(thread.id)).toBe(false);
    await owner.call('turns.stop', { threadId: thread.id });
    await waitFor(() => harness!.core.threads.get(thread.id).turns.at(-1)?.status !== 'running', 20_000);
    expect(readFileSync(launches, 'utf8').trim().split('\n').every(line => line.split(' ')[0] === 'acp')).toBe(true);
  } finally {
    driver.shutdown?.();
    restore();
  }
}, 30_000);

async function childFixture() {
  harness = await startTestCore();
  const { core } = harness;
  const owner = await harness.connect();
  const { threadId } = await echoThread(harness, owner);
  const provider = core.providers.require('opencode-v2');
  await owner.call('providers.setEnabled', { providerId: provider.id, enabled: true });
  const account = core.accounts.add({ providerId: provider.id, label: 'Fixture' });
  const child = { ...core.threads.require(threadId), id: 'thr_worker', parentThreadId: threadId,
    providerId: provider.id, accountId: account.id, model: 'gateway/model' };
  core.journal.putThread(child);
  const home = account.isolationDir!;
  spyOn(core.accounts, 'accountEnv').mockReturnValue({ XDG_DATA_HOME: home, BOITE_SUBSCRIPTION_PROXY_PREFIX: 'gateway/' });
  return { core, child, account, provider, home, threadId };
}

test('a delegated turn chooses its database from the effective model in both directions', async () => {
  const { core, child, provider, account } = await childFixture();
  const direct = 'opencode-go/model';
  for (const [model, effectiveModel] of [[direct, child.model], [child.model, direct]] as const) {
    const thread = { ...child, model };
    core.journal.putThread(thread);
    const ctx = await core.threads.contexts.makeContext(thread, provider, account, {
      id: 'trn_fixture', threadId: child.id, status: 'running', queuedAt: 1, startedAt: 1, finishedAt: null, usage: null, error: null,
      execution: { ...thread, selectionVersion: 0, sessionGeneration: 0, effectiveModel, operation: 'keepalive' },
    }, {}, { prompt: 'fixture' });
    expect(ctx.accountEnv['OPENCODE_DB']).toBe(effectiveModel === direct ? undefined : 'boite-thr_worker.db');
    const warm = core.threads.contexts.makeSessionContext(thread, provider, account, effectiveModel);
    expect(warm.accountEnv['OPENCODE_DB']).toBe(ctx.accountEnv['OPENCODE_DB']);
    expect(warm.thread.model).toBe(effectiveModel);
    expect(ctx.thread.model).toBe(effectiveModel);
    expect(thread.model).toBe(model);
    ctx.context({ tokens: 100, window: 32_000 });
    expect(core.threads.require(child.id).context).toMatchObject({ tokens: 100, window: 32_000 });
    ctx.context({ tokens: 200, window: 64_000 });
    expect(core.threads.require(child.id).context).toMatchObject({ tokens: 200, window: 64_000 });
    // A real selection change during the turn still invalidates its window.
    core.journal.putThread({ ...thread, model: effectiveModel, context: null });
    ctx.context({ tokens: 300, window: 64_000 });
    expect(core.threads.require(child.id).context).toMatchObject({ tokens: 300, window: null });
  }
});

for (const mode of ['incognito', 'expiry', 'classic', 'delete'] as const) test(`OpenCode child database cleanup on ${mode} without a session id`, async () => {
  const { core, child, provider, account, home, threadId } = await childFixture();
  const env = core.threads.contexts.makeSessionContext(child, provider, account).accountEnv;
  const dir = join(home, 'opencode');
  mkdirSync(dir, { recursive: true });
  const db = join(dir, env['OPENCODE_DB']!);
  const files = [db, db + '-wal', db + '-shm', db + '-journal'];
  const kept = [join(dir, 'opencode.db'), join(dir, 'boite-thr_other.db'), join(dir, 'custom.db')];
  for (const file of [...files, ...kept]) writeFileSync(file, 'fixture');
  if (mode === 'incognito') {
    core.journal.putThread({ ...core.threads.require(threadId), incognito: true });
    core.journal.purgeIncognitoThreads();
    await removeTranscripts(core, core.journal.takeIncognitoSessions());
  } else {
    core.settings.set({ threadDeletionRetentionDays: 1 });
    core.journal.stageThreadDeletion(threadId, [core.threads.require(threadId), child]);
    core.threads.purgeDeleted();
    expect(files.every(file => existsSync(file))).toBe(true);
    core.journal.db.query('UPDATE thread_deletions SET deleted_at = 1 WHERE root_id = ?').run(threadId);
    if (mode === 'expiry') {
      core.threads.purgeDeleted();
      await core.threads.transcriptPurge;
    } else {
      core.settings.set({ transcriptStorage: { mode } });
      await core.transcripts.run();
    }
  }
  expect(core.journal.db.query('SELECT id FROM threads WHERE id = ?').get(child.id)).toBeNull();
  expect(files.filter(file => existsSync(file))).toEqual([]);
  expect(kept.every(file => existsSync(file))).toBe(true);
});

test('a configured OpenCode database stays even when its name matches the child', async () => {
  const { core, child, provider, account, home } = await childFixture();
  const dir = join(home, 'opencode');
  mkdirSync(dir, { recursive: true });
  const name = `boite-${child.id}.db`;
  writeFileSync(join(dir, name), 'configured');
  spyOn(core.accounts, 'accountEnv').mockReturnValue({ XDG_DATA_HOME: home, BOITE_SUBSCRIPTION_PROXY_PREFIX: 'gateway/', OPENCODE_DB: name });
  core.threads.contexts.makeSessionContext(child, provider, account);
  core.journal.putThread({ ...child, incognito: true });
  core.journal.purgeIncognitoThreads();
  await removeTranscripts(core, core.journal.takeIncognitoSessions());
  expect(readFileSync(join(dir, name), 'utf8')).toBe('configured');
});

test('gateway workers use independent OpenCode databases and resume in the original one', () => {
  const home = mkdtempSync(join(tmpdir(), 'boite-opencode-data-'));
  dirs.push(home);
  const env = { XDG_DATA_HOME: home, BOITE_SUBSCRIPTION_PROXY_PREFIX: 'gateway/' };
  const worker = { id: 'thr_first', parentThreadId: 'thr_root', model: 'gateway/model' };
  const first = openCodeChildEnv(env, worker, null)['OPENCODE_DB'];
  const second = openCodeChildEnv(env, { ...worker, id: 'thr_second' }, null)['OPENCODE_DB'];
  expect(first).toBeDefined();
  expect(second).toBeDefined();
  expect(second).not.toEqual(first);
  expect(openCodeChildEnv(env, worker, 'old-session')).toBe(env);
  mkdirSync(join(home, 'opencode'));
  writeFileSync(join(home, 'opencode', first!), '');
  expect(openCodeChildEnv(env, worker, 'resumed')['OPENCODE_DB']).toBe(first);
  expect(openCodeChildEnv(env, { id: 'thr_root', model: worker.model }, null)).toBe(env);
  expect(openCodeChildEnv(env, { ...worker, model: 'opencode-go/model' }, null)).toBe(env);
  expect(openCodeChildEnv(env, { ...worker, model: null }, null)).toBe(env);
  const remote = { id: 'thr_remote', model: worker.model };
  expect(openCodeChildEnv(env, remote, null, true)['OPENCODE_DB']).toBe('boite-thr_remote.db');
  const direct = { XDG_DATA_HOME: home };
  expect(openCodeChildEnv(direct, worker, null)).toBe(direct);
  const configured = { ...env, OPENCODE_DB: 'custom.db' };
  expect(openCodeChildEnv(configured, worker, null)).toBe(configured);
});
