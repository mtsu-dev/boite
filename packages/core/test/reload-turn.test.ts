import { afterEach, expect, spyOn, test } from 'bun:test';
import { threadActive } from '@boite/contracts';
import { chmodSync, mkdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { delimiter, join } from 'node:path';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnResult } from '../src/drivers/types.ts';
import { forgetWhich } from '../src/providers/which.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';

let harness: TestCore | null = null;
let restoreDriver: (() => void) | null = null;
const saved = process.env['PATH'] ?? '';

afterEach(async () => {
  process.env['PATH'] = saved;
  forgetWhich();
  restoreDriver?.();
  restoreDriver = null;
  await harness?.stop();
  harness = null;
});

/**
 * An echo driver that records the PATH each turn's agent and each warm-up would start under, and the threads whose warm
 * agent was let go. A warm-up holds on `warming`.
 */
function recording(hold: Promise<void> = Promise.resolve(), warming: Promise<void> = Promise.resolve()) {
  const paths: string[] = [];
  const prepared: string[] = [];
  // The program each warm-up's descriptor names.
  const preparedAs: string[] = [];
  // The program each turn's descriptor names.
  const startedAs: string[] = [];
  const released: string[] = [];
  // How many releases each turn's start came after.
  const releasedBefore: number[] = [];
  // Each turn's context.
  const contexts: TurnContext[] = [];
  restoreDriver = setDriver('echo', {
    protocol: 'echo',
    async prepare(ctx) {
      prepared.push(process.env['PATH'] ?? '');
      preparedAs.push(JSON.stringify(ctx.provider.profiles[osKey]?.executable ?? null));
      await warming;
    },
    startTurn(ctx: TurnContext) {
      paths.push(process.env['PATH'] ?? '');
      contexts.push(ctx);
      startedAs.push(JSON.stringify(ctx.provider.profiles[osKey]?.executable ?? null));
      releasedBefore.push(released.length);
      const done = hold.then((): TurnResult => {
        const message = ctx.emit.startMessage('assistant');
        ctx.emit.part(message, 0, { type: 'text', text: 'ok' });
        ctx.emit.complete(message, 'complete');
        return { status: 'done', sessionId: 'session', usage: null };
      });
      return { done, stop() {} };
    },
    releaseThread(threadId) { released.push(threadId); },
  });
  return { paths, prepared, preparedAs, startedAs, released, releasedBefore, contexts };
}

/** A reload held with another folder first on PATH; `end` puts the PATH back and publishes. */
function heldReload(dataDir: string): { end: () => void } {
  let open = false;
  let go!: () => void;
  const gate = new Promise<void>((resolve) => { go = resolve; });
  harness!.core.providers.attachPublished(() => gate, () => open);
  process.env['PATH'] = [join(dataDir, 'other-bin'), saved].join(delimiter);
  forgetWhich();
  return { end: () => { process.env['PATH'] = saved; forgetWhich(); open = true; go(); } };
}

const osKey = process.platform === 'darwin' ? 'macos' : process.platform === 'win32' ? 'windows' : 'linux';

/** Every load from now on names echo's program as `executable`, as a descriptor the user edited would. */
function echoNames(executable: () => { kind: 'file'; value: string }[], id = 'echo'): void {
  const providers = harness!.core.providers;
  const load = providers.load.bind(providers);
  spyOn(providers, 'load').mockImplementation(() => {
    const loaded = load();
    providers.require(id).profiles[osKey]!.executable = executable();
    return loaded;
  });
}

const turnsDone = (threadId: string) => harness!.core.journal.listTurns(threadId).every((turn) => turn.status !== 'running' && turn.status !== 'queued');

test('a turn asked while a reload holds a PATH it then puts back starts its agent under the PATH the clients were told of', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const seen = recording();
  let open = false;
  let go!: () => void;
  const gate = new Promise<void>((resolve) => { go = resolve; });
  harness.core.providers.attachPublished(() => gate, () => open);
  // The reload's PATH: another Node manager's folder first.
  process.env['PATH'] = [join(harness.dataDir, 'other-bin'), saved].join(delimiter);
  forgetWhich();
  setTimeout(() => { process.env['PATH'] = saved; forgetWhich(); open = true; go(); }, 1500);
  await client.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => seen.paths.length === 1, 10000);
  expect(seen.paths[0]).toBe(saved);
}, 30000);

test('a warm agent started before a reload put its PATH back goes once its turn ends', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  let finish!: () => void;
  const seen = recording(new Promise<void>((resolve) => { finish = resolve; }));
  await client.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => seen.paths.length === 1, 10000);
  // A reload that changed the PATH while the agent started, then failed and put it back.
  const before = harness.core.providers.snapshot();
  process.env['PATH'] = [join(harness.dataDir, 'other-bin'), saved].join(delimiter);
  harness.core.providers.restore(before);
  expect(process.env['PATH']).toBe(saved);
  finish();
  await waitFor(() => harness!.core.journal.listTurns(threadId).every((turn) => turn.status === 'done'), 10000);
  await waitFor(() => seen.released.includes(threadId), 10000);
}, 30000);

test('a turn with no reload put back keeps its warm agent', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const seen = recording();
  await client.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => harness!.core.journal.listTurns(threadId).some((turn) => turn.status === 'done'), 10000);
  await new Promise((resolve) => setTimeout(resolve, 200));
  expect(seen.released).not.toContain(threadId);
}, 30000);

test('a warm-up asked while a reload holds a PATH it then puts back starts the agent under the PATH the clients were told of', async () => {
  harness = await startTestCore();
  harness.core.threads.focus.dwellMs = 0;
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const seen = recording();
  const reload = heldReload(harness.dataDir);
  setTimeout(reload.end, 1500);
  await client.call('threads.focus', { threadId });
  await waitFor(() => seen.prepared.length === 1, 10000);
  expect(seen.prepared[0]).toBe(saved);
}, 30000);

test('a warm-up that ends during a turn after a reload put its PATH back lets the agent go once that turn ends', async () => {
  harness = await startTestCore();
  harness.core.threads.focus.dwellMs = 0;
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  let warmed!: () => void;
  let finish!: () => void;
  const seen = recording(new Promise<void>((resolve) => { finish = resolve; }), new Promise<void>((resolve) => { warmed = resolve; }));
  await client.call('threads.focus', { threadId });
  await waitFor(() => seen.prepared.length === 1, 10000);
  // A reload changed the PATH while the agent warmed, then failed and put it back; a turn then reuses that agent.
  const before = harness.core.providers.snapshot();
  process.env['PATH'] = [join(harness.dataDir, 'other-bin'), saved].join(delimiter);
  harness.core.providers.restore(before);
  await client.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => seen.paths.length === 1, 10000);
  warmed();
  await Bun.sleep(200);
  expect(seen.released).not.toContain(threadId);
  finish();
  await waitFor(() => turnsDone(threadId), 10000);
  await waitFor(() => seen.released.includes(threadId), 10000);
}, 30000);

test('a reload that fails and puts its PATH back lets the idle warm agents go', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const seen = recording();
  await client.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => harness!.core.journal.listTurns(threadId).some((turn) => turn.status === 'done'), 10000);
  const providers = harness.core.providers;
  const load = providers.load.bind(providers);
  spyOn(providers, 'load').mockImplementationOnce(() => {
    const loaded = load();
    process.env['PATH'] = [join(harness!.dataDir, 'other-bin'), saved].join(delimiter);
    return loaded;
  });
  spyOn(providers, 'settle').mockImplementationOnce(() => Promise.reject(new Error('the reads failed')));
  expect(await client.call('providers.reload', {}).then(() => 'reloaded', () => 'failed')).toBe('failed');
  expect(process.env['PATH']).toBe(saved);
  expect(seen.released).toContain(threadId);
}, 30000);

/** A reload that succeeds, its load moving the PATH to `other-bin` first when `moves`. */
async function reloadOk(moves: boolean): Promise<void> {
  const providers = harness!.core.providers;
  const load = providers.load.bind(providers);
  spyOn(providers, 'load').mockImplementationOnce(() => {
    if (moves) process.env['PATH'] = [join(harness!.dataDir, 'other-bin'), saved].join(delimiter);
    return load();
  });
  await client().call('providers.reload', {});
}
let connected: Awaited<ReturnType<TestCore['connect']>> | null = null;
const client = () => connected!;

test('a reload that succeeds and moves the PATH lets the idle warm agents go, and one that changes nothing keeps them', async () => {
  harness = await startTestCore();
  connected = await harness.connect();
  const { threadId } = await echoThread(harness, connected);
  const seen = recording();
  await connected.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => harness!.core.journal.listTurns(threadId).some((turn) => turn.status === 'done'), 10000);
  await reloadOk(false);
  expect(seen.released).not.toContain(threadId);
  await reloadOk(true);
  expect(seen.released).toContain(threadId);
}, 30000);

test('a reload that succeeds and names another program for an agent lets its idle warm agents go, under the same PATH', async () => {
  harness = await startTestCore();
  connected = await harness.connect();
  const { threadId } = await echoThread(harness, connected);
  const seen = recording();
  await connected.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => harness!.core.journal.listTurns(threadId).some((turn) => turn.status === 'done'), 10000);
  const providers = harness.core.providers;
  const load = providers.load.bind(providers);
  spyOn(providers, 'load').mockImplementationOnce(() => {
    const loaded = load();
    const profile = providers.require('echo').profiles[process.platform === 'darwin' ? 'macos' : process.platform === 'win32' ? 'windows' : 'linux'];
    profile!.executable = [{ kind: 'file', value: process.execPath }];
    return loaded;
  });
  await connected.call('providers.reload', {});
  expect(process.env['PATH']).toBe(saved);
  expect(seen.released).toContain(threadId);
}, 30000);

test('a reload that succeeds lets go of the warm agent whose program\'s link the user repointed before that reload began', async () => {
  harness = await startTestCore();
  connected = await harness.connect();
  const { threadId } = await echoThread(harness, connected);
  const copy = (name: string): string => { const at = join(harness!.dataDir, name); writeFileSync(at, '#!/bin/sh\n'); chmodSync(at, 0o755); return at; };
  const [first, second] = [copy('first'), copy('second')];
  const alias = join(harness.dataDir, 'alias');
  symlinkSync(first, alias);
  echoNames(() => [{ kind: 'file', value: alias }]);
  await connected.call('providers.reload', {});
  const seen = recording();
  await connected.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => harness!.core.journal.listTurns(threadId).some((turn) => turn.status === 'done'), 10000);
  // The same path, the same PATH, another copy behind it.
  rmSync(alias);
  symlinkSync(second, alias);
  await connected.call('providers.reload', {});
  expect(seen.released).toContain(threadId);
}, 30000);

test.skipIf(process.platform === 'win32')('a reload that succeeds lets go of the warm agent whose link the user moved to another Node version sharing its packages', async () => {
  harness = await startTestCore();
  connected = await harness.connect();
  const { threadId } = await echoThread(harness, connected);
  // v20's `lib/node_modules` is v22's, so both `bin/agent` links reach one file: only the prefix tells them apart.
  const version = (name: string): string => join(harness!.dataDir, 'nvm', name);
  const pkg = join(version('v22'), 'lib', 'node_modules', 'agent');
  mkdirSync(pkg, { recursive: true });
  writeFileSync(join(pkg, 'cli.js'), '#!/bin/sh\n');
  chmodSync(join(pkg, 'cli.js'), 0o755);
  mkdirSync(join(version('v20'), 'lib'), { recursive: true });
  symlinkSync(join(version('v22'), 'lib', 'node_modules'), join(version('v20'), 'lib', 'node_modules'));
  for (const name of ['v20', 'v22']) {
    mkdirSync(join(version(name), 'bin'), { recursive: true });
    symlinkSync('../lib/node_modules/agent/cli.js', join(version(name), 'bin', 'agent'));
  }
  const alias = join(harness.dataDir, 'alias');
  symlinkSync(join(version('v20'), 'bin', 'agent'), alias);
  echoNames(() => [{ kind: 'file', value: alias }]);
  await connected.call('providers.reload', {});
  const seen = recording();
  await connected.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => harness!.core.journal.listTurns(threadId).some((turn) => turn.status === 'done'), 10000);
  rmSync(alias);
  symlinkSync(join(version('v22'), 'bin', 'agent'), alias);
  await connected.call('providers.reload', {});
  expect(seen.released).toContain(threadId);
}, 30000);

test('a warm-up that waited through a reload naming another program starts from the descriptor that reload published', async () => {
  harness = await startTestCore();
  harness.core.threads.focus.dwellMs = 0;
  connected = await harness.connect();
  const { threadId } = await echoThread(harness, connected);
  const seen = recording();
  let open!: () => void;
  spyOn(harness.core.sharedAccess.execution, 'prepare').mockImplementationOnce(() => new Promise<void>((resolve) => { open = resolve; }));
  await connected.call('threads.focus', { threadId });
  await waitFor(() => open !== undefined, 10000);
  echoNames(() => [{ kind: 'file', value: process.execPath }]);
  await connected.call('providers.reload', {});
  const releases = seen.released.length;
  open();
  await waitFor(() => seen.preparedAs.length === 1, 10000);
  expect(JSON.parse(seen.preparedAs[0]!)).toEqual([{ kind: 'file', value: process.execPath }]);
  // Warmed on the copy published, so it stays warm.
  await new Promise((resolve) => setTimeout(resolve, 200));
  expect(seen.released.length).toBe(releases);
}, 30000);

test('a turn that waited for its protection through a reload naming another program starts from the descriptor that reload published', async () => {
  harness = await startTestCore();
  connected = await harness.connect();
  const { threadId } = await echoThread(harness, connected);
  const seen = recording();
  let open!: () => void;
  spyOn(harness.core.sharedAccess.execution, 'prepare').mockImplementationOnce(() => new Promise<void>((resolve) => { open = resolve; }));
  await connected.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => open !== undefined, 10000);
  echoNames(() => [{ kind: 'file', value: process.execPath }]);
  await connected.call('providers.reload', {});
  open();
  await waitFor(() => turnsDone(threadId) && seen.startedAs.length === 1, 10000);
  expect(JSON.parse(seen.startedAs[0]!)).toEqual([{ kind: 'file', value: process.execPath }]);
}, 30000);

test('a turn in a project folder that waited for its protection through a reload naming another program warms its agent from the descriptor that reload published', async () => {
  harness = await startTestCore();
  connected = await harness.connect();
  const { threadId } = await echoThread(harness, connected);
  const seen = recording();
  let open!: () => void;
  spyOn(harness.core.sharedAccess.execution, 'prepare').mockImplementationOnce(() => new Promise<void>((resolve) => { open = resolve; }));
  // A folder with files to protect: the turn warms its agent while its code checkpoint is taken.
  spyOn(harness.core.threads.codeCheckpoints, 'begin').mockImplementationOnce(() => Promise.resolve());
  await connected.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => open !== undefined, 10000);
  echoNames(() => [{ kind: 'file', value: process.execPath }]);
  await connected.call('providers.reload', {});
  open();
  await waitFor(() => turnsDone(threadId) && seen.startedAs.length === 1, 10000);
  expect(seen.preparedAs.map((each) => JSON.parse(each))).toEqual([[{ kind: 'file', value: process.execPath }]]);
  expect(JSON.parse(seen.startedAs[0]!)).toEqual([{ kind: 'file', value: process.execPath }]);
}, 30000);

test('a reload that names the same programs while a turn waits for its protection lets no warm agent go', async () => {
  harness = await startTestCore();
  connected = await harness.connect();
  const { threadId } = await echoThread(harness, connected);
  const seen = recording();
  let open!: () => void;
  spyOn(harness.core.sharedAccess.execution, 'prepare').mockImplementationOnce(() => new Promise<void>((resolve) => { open = resolve; }));
  await connected.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => open !== undefined, 10000);
  await connected.call('providers.reload', {});
  open();
  await waitFor(() => turnsDone(threadId) && seen.startedAs.length === 1, 10000);
  expect(seen.releasedBefore).toEqual([0]);
}, 30000);

test('a turn\'s agent session, once it has waited on something, finds its agent only after a reload under way settles', async () => {
  harness = await startTestCore();
  connected = await harness.connect();
  const { threadId } = await echoThread(harness, connected);
  const seen = recording();
  await connected.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => turnsDone(threadId) && seen.contexts.length === 1, 10000);
  let open = false;
  let go!: () => void;
  const gate = new Promise<void>((resolve) => { go = resolve; });
  harness.core.providers.attachPublished(() => gate, () => open);
  let settled = false;
  void seen.contexts[0]!.published!().then(() => { settled = true; });
  await new Promise((resolve) => setTimeout(resolve, 200));
  expect(settled).toBe(false);
  open = true;
  go();
  await waitFor(() => settled, 5000);
}, 30000);

test('a warm-up that waited while its agent was turned off starts nothing', async () => {
  harness = await startTestCore();
  harness.core.threads.focus.dwellMs = 0;
  connected = await harness.connect();
  const { threadId } = await echoThread(harness, connected);
  const seen = recording();
  let open!: () => void;
  spyOn(harness.core.sharedAccess.execution, 'prepare').mockImplementationOnce(() => new Promise<void>((resolve) => { open = resolve; }));
  await connected.call('threads.focus', { threadId });
  await waitFor(() => open !== undefined, 10000);
  await connected.call('providers.setEnabled', { providerId: 'echo', enabled: false });
  open();
  await new Promise((resolve) => setTimeout(resolve, 300));
  expect(seen.prepared).toEqual([]);
}, 30000);

test('a turn under way when a reload succeeds and moves the PATH lets its warm agent go once it ends', async () => {
  harness = await startTestCore();
  connected = await harness.connect();
  const { threadId } = await echoThread(harness, connected);
  let finish!: () => void;
  const seen = recording(new Promise<void>((resolve) => { finish = resolve; }));
  await connected.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => seen.paths.length === 1, 10000);
  await reloadOk(true);
  expect(seen.released).not.toContain(threadId);
  finish();
  await waitFor(() => turnsDone(threadId), 10000);
  await waitFor(() => seen.released.includes(threadId), 10000);
}, 30000);

test('a turn under way keeps its warm agent when a reload moves only another agent', async () => {
  harness = await startTestCore();
  connected = await harness.connect();
  const { threadId } = await echoThread(harness, connected);
  const other = [...harness.core.providers.snapshot().entries.keys()].find((id) => id !== 'echo' && harness!.core.providers.get(id)?.profiles[osKey] !== undefined)!;
  let finish!: () => void;
  const seen = recording(new Promise<void>((resolve) => { finish = resolve; }));
  await connected.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => seen.paths.length === 1, 10000);
  echoNames(() => [{ kind: 'file', value: process.execPath }], other);
  await connected.call('providers.reload', {});
  finish();
  await waitFor(() => turnsDone(threadId), 10000);
  await new Promise((resolve) => setTimeout(resolve, 200));
  expect(seen.released).not.toContain(threadId);
}, 30000);

test('a turn stopped while it waits for a reload ends without starting its agent', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const seen = recording();
  const reload = heldReload(harness.dataDir);
  try {
    await client.call('turns.start', { threadId, prompt: 'hello' });
    await waitFor(() => harness!.core.threads.get(threadId).status === 'running', 10000);
    await client.call('turns.stop', { threadId });
    await waitFor(() => !threadActive(harness!.core.threads.get(threadId).status), 5000);
    expect(seen.paths).toEqual([]);
  } finally {
    reload.end();
  }
}, 30000);

test('a turn sent while a reload runs lets a warm agent go before it starts one when that reload fails and puts its PATH back', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const seen = recording();
  const providers = harness.core.providers;
  // A reload whose load puts another folder first, held on its reads, then failing: a warm-up may have run meanwhile.
  const load = providers.load.bind(providers);
  spyOn(providers, 'load').mockImplementationOnce(() => {
    const loaded = load();
    process.env['PATH'] = [join(harness!.dataDir, 'other-bin'), saved].join(delimiter);
    return loaded;
  });
  let fail!: (error: Error) => void;
  spyOn(providers, 'settle').mockImplementationOnce(() => new Promise<void>((_resolve, reject) => { fail = reject; }));
  const reloaded = client.call('providers.reload', {}).then(() => 'reloaded', () => 'failed');
  await waitFor(() => fail !== undefined);
  await client.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => harness!.core.threads.get(threadId).status === 'running', 10000);
  await Bun.sleep(100);
  expect(seen.paths).toEqual([]);
  fail(new Error('the reads failed'));
  expect(await reloaded).toBe('failed');
  await waitFor(() => seen.paths.length === 1, 10000);
  expect(seen.paths[0]).toBe(saved);
  expect(seen.releasedBefore[0]).toBe(1);
  expect(seen.released).toEqual([threadId]);
}, 30000);
