import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, statSync, symlinkSync, unlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, spyOn, test } from 'bun:test';
import type { ModelInfo, ProviderDescriptor } from '@boite/contracts';
import { getDriver, probedModelsOf, setDriver } from '../src/drivers/index.ts';
import { removeDir } from '../src/fs-retry.ts';
import { catalogIdentity, launchFiles, modelSourceFiles } from '../src/providers/catalog-identity.ts';
import { profileFor, resolveCommand } from '../src/providers/resolve.ts';
import { forgetReleaseCatalogs, readSavedCatalog } from '../src/providers/saved-catalogs.ts';
import { versionsSettled } from '../src/providers/versions.ts';
import type { CoreClient } from '../src/client.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

const first: ModelInfo[] = [{ id: 'first', name: 'First', default: true }];
const second: ModelInfo[] = [{ id: 'second', name: 'Second', default: true }];
const windows = process.platform === 'win32';

interface Agent {
  harness: TestCore;
  client: CoreClient;
  dir: string;
  /** The program the descriptor resolves, a real file the test rewrites. */
  program: string;
  /** How many times each account's agent listed its models. */
  reads: Map<string, number>;
  ask(accountId: string): Promise<ModelInfo[]>;
  /** The next list read behind an answer, for this account. */
  fresh(accountId: string): Promise<ModelInfo[]>;
  /** Lets the next read finish: until then it waits. Reads answer at once unless `hold` was called. */
  hold(): () => void;
  /** Makes the next reads fail. */
  fail(on: boolean): void;
  /** Runs inside every read, while the agent answers. */
  during(action: (() => void) | null): void;
  /** Leaves a list with the driver as a sign-in does, read by no probe. */
  seed(accountId: string, models: ModelInfo[]): void;
}

/**
 * Echo resolving a program on disk and reading a configuration file in each
 * account's directory, the way a native agent does, with a driver that counts
 * every read and keeps what it read like the real ones. Each read after the
 * first answers `second`.
 */
async function withAgent(run: (agent: Agent) => Promise<void>): Promise<void> {
  const dir = mkdtempSync(join(tmpdir(), 'boite-catalog-identity-'));
  const program = join(dir, windows ? 'agent.exe' : 'agent');
  writeFileSync(program, '#!/bin/sh\necho 1.0.0\n');
  chmodSync(program, 0o755);
  const reads = new Map<string, number>();
  const kept = new Map<string, ModelInfo[]>();
  // Models whose effort scale was read with the list kept, as ACP's model probe keeps them.
  const efforts = new Set<string>();
  let gate: Promise<void> | null = null;
  let failing = false;
  let action: (() => void) | null = null;
  const restore = setDriver('echo', {
    ...getDriver('echo'),
    probe: async (ctx) => {
      // What the driver keeps answers without starting the agent, as ACP's does.
      // A request for one model not read yet starts the agent, as OpenCode's does.
      const held = kept.get(ctx.accountId);
      const effort = `${ctx.accountId}::${ctx.model ?? ''}`;
      if (held !== undefined && (ctx.model === undefined || efforts.has(effort))) return { models: held, probedAt: Date.now() };
      const count = (reads.get(ctx.accountId) ?? 0) + 1;
      reads.set(ctx.accountId, count);
      action?.();
      if (gate !== null) await gate;
      if (failing) throw new Error('the agent did not start');
      const models = count === 1 ? first : second;
      kept.set(ctx.accountId, models);
      if (ctx.model !== undefined) efforts.add(effort);
      return { models, probedAt: Date.now() };
    },
    probedModels: (_providerId, accountId) => kept.get(accountId) ?? null,
    forgetProbes: (filter) => {
      // Every list here is echo's: another provider's drop leaves them, as in the real drivers.
      if (filter?.providerId !== undefined && filter.providerId !== 'echo') return;
      for (const accountId of [...kept.keys()]) if (filter?.accountId === undefined || filter.accountId === accountId) kept.delete(accountId);
      for (const effort of [...efforts]) if (filter?.accountId === undefined || effort.startsWith(`${filter.accountId}::`)) efforts.delete(effort);
    },
  });
  const harness = await startTestCore();
  const provider = harness.core.providers.require('echo') as ProviderDescriptor;
  const profile = profileFor(provider)!;
  profile.executable = [{ kind: 'file', value: program }];
  profile.isolation = { ...profile.isolation, ECHO_HOME: '{isolationDir}' };
  provider.modelSources = [{ variable: 'ECHO_HOME', path: 'models.toml' }];
  try {
    const client = await harness.connect();
    await run({
      harness, client, dir, program, reads,
      ask: async accountId => (await client.call('providers.probe', { providerId: 'echo', accountId })).models,
      fresh: async accountId => (await client.next('providers.probed', event => event.accountId === accountId, 5000)).models,
      hold: () => {
        const opened = Promise.withResolvers<void>();
        gate = opened.promise;
        return () => { gate = null; opened.resolve(); };
      },
      fail: on => { failing = on; },
      during: next => { action = next; },
      seed: (accountId, models) => { kept.set(accountId, models); },
    });
  } finally {
    restore();
    await harness.stop();
    await removeDir(dir);
  }
}

/** Lets a background read that should not start have the chance to. */
const settle = () => new Promise(resolve => setTimeout(resolve, 50));

/** Moves a file's times forward, so a rewrite of the same length is told apart even on a coarse clock. */
function touchLater(path: string): void {
  const stats = statSync(path);
  utimesSync(path, stats.atime, new Date(stats.mtimeMs + 2000));
}

test('a list read under the same program and configuration answers every look without reading again', () => withAgent(async ({ client, reads, ask }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Unchanged' });
  expect(await ask(account.id)).toEqual(first);
  for (let i = 0; i < 5; i++) expect(await ask(account.id)).toEqual(first);
  await settle();
  expect(reads.get(account.id)).toBe(1);
}));

test.each([
  ['rewritten in place', (program: string) => { writeFileSync(program, '#!/bin/sh\necho 2.0.0 # a longer release\n'); touchLater(program); }],
  ['replaced by a new file of the same size and times', (program: string) => {
    const before = statSync(program);
    const next = `${program}.new`;
    writeFileSync(next, '#!/bin/sh\necho 2.0.0\n');
    chmodSync(next, 0o755);
    utimesSync(next, before.atime, before.mtime);
    unlinkSync(program);
    renameSync(next, program);
  }],
])('an agent %s outside Boite answers its old list at once and is read again once', (_how, update) => withAgent(async ({ client, program, reads, ask, fresh }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Updated in place' });
  expect(await ask(account.id)).toEqual(first);
  update(program);
  const read = fresh(account.id);
  // The picker is not kept waiting on the agent.
  expect(await ask(account.id)).toEqual(first);
  expect(await read).toEqual(second);
  expect(await ask(account.id)).toEqual(second);
  await settle();
  expect(reads.get(account.id)).toBe(2);
}));

test.skipIf(windows)('a link moved to another release is a new program, even with the same bytes and times', () => withAgent(async ({ harness, client, dir, reads, ask, fresh }) => {
  const releases = [join(dir, 'release-1'), join(dir, 'release-2')];
  for (const release of releases) {
    writeFileSync(release, '#!/bin/sh\necho same\n');
    chmodSync(release, 0o755);
    utimesSync(release, 1_700_000_000, 1_700_000_000);
  }
  const link = join(dir, 'linked-agent');
  symlinkSync(releases[0]!, link);
  profileFor(harness.core.providers.require('echo'))!.executable = [{ kind: 'file', value: link }];
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Linked' });
  expect(await ask(account.id)).toEqual(first);
  unlinkSync(link);
  symlinkSync(releases[1]!, link);
  const read = fresh(account.id);
  expect(await ask(account.id)).toEqual(first);
  expect(await read).toEqual(second);
  expect(reads.get(account.id)).toBe(1 + 1);
}));

test('an edited configuration reads again for that account only', () => withAgent(async ({ client, reads, ask, fresh }) => {
  const edited = await client.call('accounts.add', { providerId: 'echo', label: 'Edited' });
  const other = await client.call('accounts.add', { providerId: 'echo', label: 'Untouched' });
  expect(await ask(edited.id)).toEqual(first);
  expect(await ask(other.id)).toEqual(first);
  // Created where there was none, then edited: both count.
  const config = join(edited.isolationDir!, 'models.toml');
  writeFileSync(config, 'model = "a"\n');
  let read = fresh(edited.id);
  expect(await ask(edited.id)).toEqual(first);
  expect(await read).toEqual(second);
  writeFileSync(config, 'model = "b"\n');
  touchLater(config);
  read = fresh(edited.id);
  expect(await ask(edited.id)).toEqual(second);
  await read;
  expect(await ask(other.id)).toEqual(first);
  await settle();
  expect(reads.get(edited.id)).toBe(3);
  expect(reads.get(other.id)).toBe(1);
}));

test("an edit to the user's copy of a shared configuration reads an isolated account again once", () => withAgent(async ({ harness, client, dir, reads, ask, fresh }) => {
  const user = join(dir, 'user');
  mkdirSync(user);
  const provider = harness.core.providers.require('echo') as ProviderDescriptor;
  const profile = profileFor(provider)!;
  profile.env = { ...profile.env, ECHO_HOME: user };
  provider.shared = [{ variable: 'ECHO_HOME', paths: ['models.toml'] }];
  // Sharing is what copies the file; a test core shares nothing unless asked to.
  const hostAgents = process.env.BOITE_HOST_AGENTS;
  process.env.BOITE_HOST_AGENTS = '1';
  try {
    const account = await client.call('accounts.add', { providerId: 'echo', label: 'Isolated' });
    expect(await ask(account.id)).toEqual(first);
    writeFileSync(join(user, 'models.toml'), 'model = "shared"\n');
    const read = fresh(account.id);
    expect(await ask(account.id)).toEqual(first);
    expect(await read).toEqual(second);
    // The read copied the file into the account: that copy is what it read, not a new change.
    expect(await ask(account.id)).toEqual(second);
    await settle();
    expect(reads.get(account.id)).toBe(2);
  } finally {
    if (hostAgents === undefined) delete process.env.BOITE_HOST_AGENTS; else process.env.BOITE_HOST_AGENTS = hostAgents;
  }
}));

test('a list read while the agent changed is never published: the agent is read once more', () => withAgent(async ({ client, program, reads, ask, hold }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Changed during the read' });
  const published: ModelInfo[][] = [];
  client.on('providers.probed', event => { if (event.accountId === account.id) published.push(event.models); });
  const open = hold();
  const answer = ask(account.id);
  await settle();
  writeFileSync(program, '#!/bin/sh\necho 2.0.0 # installed while the agent answered\n');
  touchLater(program);
  open();
  expect(await answer).toEqual(second);
  for (let i = 0; i < 3; i++) expect(await ask(account.id)).toEqual(second);
  await settle();
  expect(reads.get(account.id)).toBe(2);
  expect(published).toEqual([second]);
}));

test('an agent that rewrites its own configuration on every run keeps the last good list and is not read again in a loop', () => withAgent(async ({ client, reads, ask, during }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Rewrites itself' });
  const published: ModelInfo[][] = [];
  client.on('providers.probed', event => { if (event.accountId === account.id) published.push(event.models); });
  expect(await ask(account.id)).toEqual(first);
  const config = join(account.isolationDir!, 'models.toml');
  let run = 0;
  // A stamp reads no file: each run's rewrite has its own size, since two of one size in one clock tick look alike.
  during(() => writeFileSync(config, `run = ${++run}\n`.repeat(run)));
  writeFileSync(config, 'model = "edited"\n');
  expect(await ask(account.id)).toEqual(first);
  await settle();
  // Both reads moved under the agent: neither is published.
  expect(reads.get(account.id)).toBe(3);
  for (let i = 0; i < 3; i++) expect(await ask(account.id)).toEqual(first);
  await settle();
  expect(reads.get(account.id)).toBe(3);
  expect(published).toEqual([first]);
}));

test('a list a sign-in left answers the first look, and one read behind it says what the agent runs now', () => withAgent(async ({ client, program, reads, ask, seed }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Signed in' });
  const signedIn: ModelInfo[] = [{ id: 'signed-in', name: 'Signed in', default: true }];
  seed(account.id, signedIn);
  // Updated after the sign-in read its list, before anything looked at it.
  writeFileSync(program, '#!/bin/sh\necho 2.0.0 # updated after the sign-in\n');
  touchLater(program);
  const read = client.next('providers.probed', event => event.accountId === account.id && event.models[0]?.id === 'first', 5000);
  expect(await ask(account.id)).toEqual(signedIn);
  expect((await read).models).toEqual(first);
  for (let i = 0; i < 3; i++) expect(await ask(account.id)).toEqual(first);
  await settle();
  expect(reads.get(account.id)).toBe(1);
}));

test.skipIf(windows)('a list a sign-in leaves while the first look waits on a version answers it, and one read behind it says what the agent runs now', () => withAgent(async ({ harness, client, dir, program, reads, ask, seed }) => {
  profileFor(harness.core.providers.require('echo'))!.executable = [{ kind: 'file', value: program, major: 2 }];
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Signed in during a version read' });
  // The release answers its version only once its gate opens.
  writeFileSync(program, `#!/bin/sh\ntouch '${join(dir, 'gated.asked')}'\nwhile [ ! -f '${join(dir, 'gated.open')}' ]; do sleep 0.02; done\necho 2.0.0\n`);
  touchLater(program);
  const answer = ask(account.id);
  await waitFor(() => existsSync(join(dir, 'gated.asked')));
  const signedIn: ModelInfo[] = [{ id: 'signed-in', name: 'Signed in', default: true }];
  seed(account.id, signedIn);
  const read = client.next('providers.probed', event => event.accountId === account.id && event.models[0]?.id === 'first', 5000);
  writeFileSync(join(dir, 'gated.open'), '');
  expect(await answer).toEqual(signedIn);
  // That list names no program it came from: the agent is read behind it.
  expect((await read).models).toEqual(first);
  expect(await ask(account.id)).toEqual(first);
  await settle();
  expect(reads.get(account.id)).toBe(1);
}));

test.skipIf(windows)('a read whose version wait a reload overlaps answers only once that reload announced', () => withAgent(async ({ harness, client, dir, program, ask }) => {
  profileFor(harness.core.providers.require('echo'))!.executable = [{ kind: 'file', value: program, major: 2 }];
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Read across a reload' });
  writeFileSync(program, `#!/bin/sh\ntouch '${join(dir, 'gated.asked')}'\nwhile [ ! -f '${join(dir, 'gated.open')}' ]; do sleep 0.02; done\necho 2.0.0\n`);
  touchLater(program);
  const order: string[] = [];
  const answer = ask(account.id).then(() => { order.push('probed'); });
  await waitFor(() => existsSync(join(dir, 'gated.asked')));
  // A reload replaces the registry while the read waits on the version, and holds its announce on its own reads.
  let open!: () => void;
  spyOn(harness.core.providers, 'settle').mockImplementationOnce(() => new Promise<void>((resolve) => { open = resolve; }));
  const reloaded = client.call('providers.reload', {}).then(() => { order.push('reloaded'); });
  await waitFor(() => open !== undefined);
  writeFileSync(join(dir, 'gated.open'), '');
  // The read must not start under a setup no client was told of.
  await new Promise(resolve => setTimeout(resolve, 300));
  open();
  await Promise.all([answer, reloaded]);
  expect(order).toEqual(['reloaded', 'probed']);
}));

test('a read already running when a reload loads another setup is not published under it before that reload announced', () => withAgent(async ({ harness, client, program, reads, ask, hold }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Read across a reload' });
  // The reload finds the same program and model sources, launched with other arguments: the identity stays, the setup moves.
  const load = harness.core.providers.load.bind(harness.core.providers);
  const settle = harness.core.providers.settle.bind(harness.core.providers);
  // The reload holds its announce on its own reads, and only those.
  let armed = false;
  let open: (() => void) | undefined;
  spyOn(harness.core.providers, 'settle').mockImplementation(() => {
    if (!armed) return settle();
    armed = false;
    return new Promise<void>((resolve) => { open = resolve; });
  });
  spyOn(harness.core.providers, 'load').mockImplementation(() => {
    armed = true;
    load();
    const provider = harness.core.providers.require('echo') as ProviderDescriptor;
    const profile = profileFor(provider)!;
    profile.executable = [{ kind: 'file', value: program }];
    profile.isolation = { ...profile.isolation, ECHO_HOME: '{isolationDir}' };
    profile.launch = { args: ['--edited'] };
    provider.modelSources = [{ variable: 'ECHO_HOME', path: 'models.toml' }];
    return harness.core.providers.list();
  });
  const published: string[] = [];
  client.on('providers.probed', event => { if (event.accountId === account.id) published.push(event.models[0]!.id); });
  const release = hold();
  const answer = ask(account.id).then(models => models[0]?.id, (error: Error) => error.message);
  await waitFor(() => reads.get(account.id) === 1);
  const reloaded = client.call('providers.reload', {});
  await waitFor(() => open !== undefined);
  // The read answers under the old launch while the reload has loaded the new one and not announced it yet.
  release();
  await new Promise(resolve => setTimeout(resolve, 300));
  open!();
  await reloaded;
  // Refused, or read again once the reload announced: never the old launch's list, published or kept under the new one.
  expect(await answer).not.toBe('first');
  expect(published).not.toContain('first');
  expect(readSavedCatalog(harness.core, 'echo', account.id)?.models[0]?.id).not.toBe('first');
  expect(await ask(account.id)).toEqual(second);
}));

test('a read queued in its account behind another waits for the registry to be announced, so a reload that hid its provider and failed does not refuse it', () => withAgent(async ({ harness, client, reads, ask, hold }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Queued across a failed reload' });
  const load = harness.core.providers.load.bind(harness.core.providers);
  const settle = harness.core.providers.settle.bind(harness.core.providers);
  let armed = false;
  let fail: ((error: Error) => void) | undefined;
  spyOn(harness.core.providers, 'settle').mockImplementation(() => {
    if (!armed) return settle();
    armed = false;
    return new Promise<void>((_resolve, reject) => { fail = reject; });
  });
  // The reload loads a setup without echo, which it never announces: it fails and puts the last one back.
  spyOn(harness.core.providers, 'load').mockImplementation(() => {
    armed = true;
    load();
    const loaded = harness.core.providers.snapshot();
    const entries = new Map(loaded.entries);
    entries.delete('echo');
    harness.core.providers.restore({ entries, rejected: loaded.rejected });
    return harness.core.providers.list();
  });
  const release = hold();
  const ahead = ask(account.id).catch(() => undefined);
  await waitFor(() => reads.get(account.id) === 1);
  const queued = client.call('providers.probe', { providerId: 'echo', accountId: account.id, refresh: true })
    .then(answer => answer.models.length > 0, (error: Error) => error.message);
  const reloaded = client.call('providers.reload', {}).then(() => 'reloaded', (error: Error) => error.message);
  await waitFor(() => fail !== undefined);
  // The lane opens while the registry holds the unannounced setup.
  release();
  await ahead;
  await new Promise(resolve => setTimeout(resolve, 100));
  fail!(new Error('the reload could not read the agents'));
  expect(await reloaded).not.toBe('reloaded');
  expect(harness.core.providers.get('echo')).toBeDefined();
  expect(await queued).toBe(true);
}));

test.skipIf(windows)('a refresh that waits on a version reads the agent, not a list a sign-in left meanwhile', () => withAgent(async ({ harness, client, dir, program, reads, ask, seed }) => {
  writeFileSync(program, '#!/bin/sh\necho 2.0.0\n');
  profileFor(harness.core.providers.require('echo'))!.executable = [{ kind: 'file', value: program, major: 2 }];
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Signed in during a refresh' });
  expect(await ask(account.id)).toEqual(first);
  writeFileSync(program, `#!/bin/sh\ntouch '${join(dir, 'gated.asked')}'\nwhile [ ! -f '${join(dir, 'gated.open')}' ]; do sleep 0.02; done\necho 2.0.1\n`);
  touchLater(program);
  const answer = client.call('providers.probe', { providerId: 'echo', accountId: account.id, refresh: true });
  await waitFor(() => existsSync(join(dir, 'gated.asked')));
  // A sign-in to the release still running leaves its list after the refresh dropped the driver's.
  seed(account.id, [{ id: 'old-release', name: 'Old release', default: true }]);
  writeFileSync(join(dir, 'gated.open'), '');
  expect((await answer).models).toEqual(second);
  expect(await ask(account.id)).toEqual(second);
  expect(reads.get(account.id)).toBe(2);
}));

test.skipIf(windows)('a release that becomes the agent while a read waits for its version is read and published', () => withAgent(async ({ harness, client, dir, program, reads, ask, fresh }) => {
  // The first candidate needs a major release the installed one is not yet: the fallback runs.
  const fallback = join(dir, 'fallback');
  writeFileSync(fallback, '#!/bin/sh\necho 2.0.0\n');
  chmodSync(fallback, 0o755);
  profileFor(harness.core.providers.require('echo'))!.executable = [{ kind: 'file', value: program, major: 2 }, { kind: 'file', value: fallback }];
  await client.call('providers.list', {});
  await versionsSettled();
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'New major' });
  expect(await ask(account.id)).toEqual(first);
  // Updated in place: its version is read again before the read behind this look starts it.
  writeFileSync(program, '#!/bin/sh\necho 2.0.0 # now the first candidate qualifies\n');
  touchLater(program);
  const read = fresh(account.id);
  expect(await ask(account.id)).toEqual(first);
  expect(await read).toEqual(second);
  expect(reads.get(account.id)).toBe(2);
}));

test.skipIf(windows)('a release that becomes the agent while the fallback answers is read once more and published', () => withAgent(async ({ harness, client, dir, program, reads, ask, hold }) => {
  const fallback = join(dir, 'fallback');
  writeFileSync(fallback, '#!/bin/sh\necho 2.0.0\n');
  chmodSync(fallback, 0o755);
  profileFor(harness.core.providers.require('echo'))!.executable = [{ kind: 'file', value: program, major: 2 }, { kind: 'file', value: fallback }];
  await client.call('providers.list', {});
  await versionsSettled();
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'New major mid-read' });
  const published: ModelInfo[][] = [];
  client.on('providers.probed', event => { if (event.accountId === account.id) published.push(event.models); });
  const open = hold();
  const answer = client.call('providers.probe', { providerId: 'echo', accountId: account.id, refresh: true });
  await settle();
  // Installed with npm's fixed date while the fallback answers: its version is read before the read again, which announces the providers.
  writeFileSync(`${program}.new`, '#!/bin/sh\necho 2.0.0\n', { mode: 0o755 });
  utimesSync(`${program}.new`, 1670000000, 1670000000);
  renameSync(`${program}.new`, program);
  open();
  expect((await answer).models).toEqual(second);
  expect(reads.get(account.id)).toBe(2);
  expect(published).toEqual([second]);
  expect(await ask(account.id)).toEqual(second);
}));

test('a request for one model after the agent changed reads the agent, not what the driver kept from before', () => withAgent(async ({ client, program, reads, ask }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Effort after a change' });
  expect(await ask(account.id)).toEqual(first);
  writeFileSync(program, '#!/bin/sh\necho 2.0.0 # updated outside Boite\n');
  touchLater(program);
  const answer = await client.call('providers.probe', { providerId: 'echo', accountId: account.id, model: first[0]!.id });
  expect(answer.models).toEqual(second);
  expect(reads.get(account.id)).toBe(2);
  // That read named what the agent runs now: the next looks read nothing more.
  for (let i = 0; i < 3; i++) expect(await ask(account.id)).toEqual(second);
  await settle();
  expect(reads.get(account.id)).toBe(2);
}));

test('a request for one model whose read the agent changed under reads it again and stands for the read the change calls for', () => withAgent(async ({ client, program, reads, ask, during }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Changed during an effort read' });
  expect(await ask(account.id)).toEqual(first);
  during(() => {
    during(null);
    writeFileSync(program, '#!/bin/sh\necho 2.0.0 # updated while the agent answered\n');
    touchLater(program);
  });
  const answer = await client.call('providers.probe', { providerId: 'echo', accountId: account.id, model: first[0]!.id });
  expect(answer.models).toEqual(second);
  expect(reads.get(account.id)).toBe(3);
  for (let i = 0; i < 3; i++) expect(await ask(account.id)).toEqual(second);
  await settle();
  expect(reads.get(account.id)).toBe(3);
}));

test('the list read before a change during a request for one model answers model checks once its second read fails', () => withAgent(async ({ client, program, ask, during, fail }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Retry fails after a change' });
  expect(await ask(account.id)).toEqual(first);
  during(() => {
    during(null);
    writeFileSync(program, '#!/bin/sh\necho 2.0.0 # updated while the agent answered\n');
    touchLater(program);
    fail(true);
  });
  expect(await thrown(client.call('providers.probe', { providerId: 'echo', accountId: account.id, model: first[0]!.id }))).toThrow();
  expect(probedModelsOf('echo', 'echo', account.id)).toEqual(first);
}));

test('a refresh asked while the read a look started after a change runs joins that read',() => withAgent(async ({ client, program, reads, ask, hold }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Refresh during a look' });
  expect(await ask(account.id)).toEqual(first);
  writeFileSync(program, '#!/bin/sh\necho 2.0.0 # updated outside Boite\n');
  touchLater(program);
  const release = hold();
  expect(await ask(account.id)).toEqual(first);
  await settle();
  // The picker's refresh button while that read runs.
  const refreshed = client.call('providers.probe', { providerId: 'echo', accountId: account.id, refresh: true });
  await settle();
  release();
  expect((await refreshed).models).toEqual(second);
  await settle();
  expect(reads.get(account.id)).toBe(2);
}));

test('the list read before a change answers model checks while, and after, a request for one model reads the agent', () => withAgent(async ({ client, program, reads, ask, hold, fail }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Checks during an effort read' });
  expect(await ask(account.id)).toEqual(first);
  writeFileSync(program, '#!/bin/sh\necho 2.0.0 # updated outside Boite\n');
  touchLater(program);
  const release = hold();
  fail(true);
  const answer = client.call('providers.probe', { providerId: 'echo', accountId: account.id, model: first[0]!.id }).catch(() => undefined);
  await settle();
  // The read is still running: checks answer from the list it replaces, and so does a look, which queues no read behind it.
  try {
    expect(probedModelsOf('echo', 'echo', account.id)).toEqual(first);
    expect(await ask(account.id)).toEqual(first);
  } finally { release(); }
  await answer;
  // It failed: that list stays until a read succeeds.
  expect(probedModelsOf('echo', 'echo', account.id)).toEqual(first);
  // It was the read this change starts: looks answer that list and read nothing until the retry delay.
  for (let i = 0; i < 3; i++) expect(await ask(account.id)).toEqual(first);
  await settle();
  expect(reads.get(account.id)).toBe(2);
}));

test.skipIf(windows)('a read that waits on two versions in turn records the program that answers, and the next look reads nothing', () => withAgent(async ({ harness, client, dir, program, reads, ask }) => {
  // Neither release is read yet: the first is too old, so the second is asked next.
  const next = join(dir, 'next');
  writeFileSync(next, '#!/bin/sh\necho 2.0.0\n');
  chmodSync(next, 0o755);
  profileFor(harness.core.providers.require('echo'))!.executable = [{ kind: 'file', value: program, major: 2 }, { kind: 'file', value: next, major: 2 }];
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Two versions' });
  await client.call('providers.probe', { providerId: 'echo', accountId: account.id, refresh: true });
  await versionsSettled();
  await settle();
  const before = reads.get(account.id) ?? 0;
  await ask(account.id);
  await settle();
  expect(reads.get(account.id) ?? 0).toBe(before);
}));

test.skipIf(windows)('a program replaced while its version is read is waited for again, and the read starts the agent', () => withAgent(async ({ harness, client, dir, program, reads, ask, during }) => {
  // Each release answers its version only once its gate opens, and marks that it was asked.
  const release = (name: string) => `#!/bin/sh\ntouch '${join(dir, `${name}.asked`)}'\nwhile [ ! -f '${join(dir, `${name}.open`)}' ]; do sleep 0.02; done\necho 2.0.0\n`;
  writeFileSync(program, release('old'));
  profileFor(harness.core.providers.require('echo'))!.executable = [{ kind: 'file', value: program, major: 2 }];
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Replaced while read' });
  // What a real driver spawns: the program the profile resolves when the agent starts.
  let started: unknown;
  during(() => { started = resolveCommand(profileFor(harness.core.providers.require('echo'))!, false)?.executable ?? null; });
  const answer = ask(account.id).catch(error => String(error));
  await waitFor(() => existsSync(join(dir, 'old.asked')));
  // An installer swaps the file in one rename while the old release still answers.
  const swapped = join(dir, 'swapped');
  writeFileSync(swapped, release('new'), { mode: 0o755 });
  renameSync(swapped, program);
  writeFileSync(join(dir, 'old.open'), '');
  await waitFor(() => existsSync(join(dir, 'new.asked')));
  await settle();
  writeFileSync(join(dir, 'new.open'), '');
  expect(await answer).toEqual(first);
  expect(started).toBe(program);
  expect(reads.get(account.id)).toBe(1);
}));

test.skipIf(windows).each(['an update from Boite', 'a sign-in'] as const)('a list dropped by %s while a read waits on a version is not brought back by a move during that read', (how) => withAgent(async ({ harness, client, dir, program, ask, during, fail }) => {
  writeFileSync(program, '#!/bin/sh\necho 2.0.0\n');
  profileFor(harness.core.providers.require('echo'))!.executable = [{ kind: 'file', value: program, major: 2 }];
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Dropped while its version is read' });
  expect(await ask(account.id)).toEqual(first);
  // A new release answers its version only once its gate opens.
  writeFileSync(program, `#!/bin/sh\ntouch '${join(dir, 'gated.asked')}'\nwhile [ ! -f '${join(dir, 'gated.open')}' ]; do sleep 0.02; done\necho 2.0.1\n`);
  touchLater(program);
  const answer = client.call('providers.probe', { providerId: 'echo', accountId: account.id, refresh: true }).catch(error => String(error));
  await waitFor(() => existsSync(join(dir, 'gated.asked')));
  if (how === 'a sign-in') harness.core.bus.emit('accounts.updated', account);
  else forgetReleaseCatalogs(harness.core, 'echo');
  expect(probedModelsOf('echo', 'echo', account.id)).toBeNull();
  // The agent moves again while it answers, and the read after it fails.
  during(() => {
    during(null);
    writeFileSync(program, '#!/bin/sh\necho 2.1.0\n');
    touchLater(program);
    fail(true);
  });
  writeFileSync(join(dir, 'gated.open'), '');
  expect(await answer).toMatch(/Error/);
  // The list the drop took stays gone: nothing read before it answers again.
  expect(probedModelsOf('echo', 'echo', account.id)).toBeNull();
}));

test.skipIf(windows)('a read that waits on the versions of one candidate found in two npm roots records the program that answers', () => withAgent(async ({ harness, client, dir, reads, ask }) => {
  // `{npmRoot}` stands for every global root: the first holds a release too old, the second the right one.
  const roots = [join(dir, 'npm-prefix', 'lib', 'node_modules'), join(dir, 'pnpm', 'global', '5', 'node_modules')];
  roots.forEach((root, at) => {
    mkdirSync(join(root, 'agent-cli'), { recursive: true });
    writeFileSync(join(root, 'agent-cli', 'agent'), `#!/bin/sh\necho ${at + 1}.0.0\n`, { mode: 0o755 });
  });
  const saved = { prefix: process.env['npm_config_prefix'], pnpm: process.env['PNPM_HOME'] };
  process.env['npm_config_prefix'] = join(dir, 'npm-prefix');
  process.env['PNPM_HOME'] = join(dir, 'pnpm');
  try {
    profileFor(harness.core.providers.require('echo'))!.executable = [{ kind: 'file', value: '{npmRoot}/agent-cli/agent', major: 2 }];
    const account = await client.call('accounts.add', { providerId: 'echo', label: 'Two roots' });
    await client.call('providers.probe', { providerId: 'echo', accountId: account.id, refresh: true });
    await versionsSettled();
    await settle();
    const before = reads.get(account.id) ?? 0;
    await ask(account.id);
    await settle();
    expect(reads.get(account.id) ?? 0).toBe(before);
  } finally {
    for (const [name, value] of [['npm_config_prefix', saved.prefix], ['PNPM_HOME', saved.pnpm]] as const) {
      if (value === undefined) delete process.env[name];
      else process.env[name] = value;
    }
  }
}));

test.skipIf(windows || !['x64', 'arm64'].includes(process.arch))("codex linked to another install while the old one stays starts the new install's binary", async () => {
  const dir = mkdtempSync(join(tmpdir(), 'boite-relinked-codex-'));
  const path = process.env.PATH;
  try {
    const npmBin = join(dir, 'bin');
    const [pkg, triple] = process.platform === 'darwin'
      ? [`codex-darwin-${process.arch}`, process.arch === 'x64' ? 'x86_64-apple-darwin' : 'aarch64-apple-darwin']
      : [`codex-linux-${process.arch}`, process.arch === 'x64' ? 'x86_64-unknown-linux-musl' : 'aarch64-unknown-linux-musl'];
    const install = (name: string) => {
      const codexPackage = join(dir, name, 'lib', 'node_modules', '@openai', 'codex');
      const nativeDir = join(codexPackage, 'node_modules', '@openai', pkg, 'vendor', triple, 'bin');
      for (const folder of [join(codexPackage, 'bin'), nativeDir]) mkdirSync(folder, { recursive: true });
      writeFileSync(join(nativeDir, 'codex'), `#!/bin/sh\necho ${name}\n`, { mode: 0o755 });
      writeFileSync(join(codexPackage, 'bin', 'codex.js'), '#!/usr/bin/env node\n', { mode: 0o755 });
      return { launcher: join(codexPackage, 'bin', 'codex.js'), native: realpathSync(join(nativeDir, 'codex')) };
    };
    const [old, next] = [install('old'), install('next')];
    mkdirSync(npmBin);
    symlinkSync(old.launcher, join(npmBin, 'codex'));
    process.env.PATH = npmBin;
    const profile = { detect: {}, executable: [{ kind: 'path' as const, value: 'codex' }], isolation: {} };
    expect(resolveCommand(profile)?.executable).toBe(old.native);
    // A version manager switches the link; the old install is still on disk.
    unlinkSync(join(npmBin, 'codex'));
    symlinkSync(next.launcher, join(npmBin, 'codex'));
    expect(resolveCommand(profile)?.executable).toBe(next.native);
  } finally {
    process.env.PATH = path;
    await removeDir(dir);
  }
});

test('a read that fails after a change is not tried again until something changes again',() => withAgent(async ({ client, program, reads, ask, fail }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Broken update' });
  expect(await ask(account.id)).toEqual(first);
  fail(true);
  writeFileSync(program, '#!/bin/sh\nexit 1 # a broken release\n');
  touchLater(program);
  expect(await ask(account.id)).toEqual(first);
  await settle();
  for (let i = 0; i < 3; i++) expect(await ask(account.id)).toEqual(first);
  await settle();
  expect(reads.get(account.id)).toBe(2);
  fail(false);
  writeFileSync(program, '#!/bin/sh\necho 2.0.1 # the fixed release\n');
  touchLater(program);
  await ask(account.id);
  await settle();
  expect(reads.get(account.id)).toBe(3);
  expect(await ask(account.id)).toEqual(second);
}));

test('a Windows launcher script counts with the folder it starts its program from', () => {
  const command = { shown: 'C:\\Programs\\muse\\muse.cmd', executable: 'C:\\Programs\\muse\\muse.cmd', prefix: [] };
  expect(launchFiles(command, 'win32')).toEqual(['C:\\Programs\\muse\\muse.cmd', 'C:\\Programs\\muse']);
  expect(launchFiles({ shown: 'C:\\npm\\pi.js', executable: 'C:\\node\\node.exe', prefix: ['C:\\npm\\pi.js'] }, 'win32'))
    .toEqual(['C:\\npm\\pi.js', 'C:\\node\\node.exe']);
  expect(launchFiles({ shown: '/usr/bin/agent', executable: '/usr/bin/agent', prefix: [] }, 'linux')).toEqual(['/usr/bin/agent']);
});

test("an isolated account's model sources include the user's own copy of a shared file, not of one it keeps alone", async () => {
  const home = mkdtempSync(join(tmpdir(), 'boite-model-sources-'));
  try {
    const account = join(home, 'account');
    mkdirSync(account);
    const profile = { detect: {}, executable: [], env: { MINE_HOME: join(home, 'user') }, isolation: { MINE_HOME: '{isolationDir}' } };
    const provider = {
      id: 'mine', profiles: { windows: profile, linux: profile, macos: profile },
      shared: [{ variable: 'MINE_HOME', paths: ['settings.json'] }],
      modelSources: [{ variable: 'MINE_HOME', path: 'settings.json' }, { variable: 'MINE_HOME', path: 'own.toml' }],
    } as unknown as ProviderDescriptor;
    expect(modelSourceFiles(provider, { MINE_HOME: account }, true))
      .toEqual([join(account, 'settings.json'), join(home, 'user', 'settings.json'), join(account, 'own.toml')]);
    expect(modelSourceFiles(provider, profile.env, false)).toEqual([join(home, 'user', 'settings.json'), join(home, 'user', 'own.toml')]);
    // A relative folder follows the agent's working directory, which the core does not know.
    expect(modelSourceFiles(provider, { MINE_HOME: 'relative' }, false)).toEqual([]);
    const before = catalogIdentity(provider, { MINE_HOME: account }, true);
    mkdirSync(join(home, 'user'));
    writeFileSync(join(home, 'user', 'settings.json'), '{}');
    expect(catalogIdentity(provider, { MINE_HOME: account }, true)).not.toBe(before);
  } finally {
    await removeDir(home);
  }
});

test.skipIf(windows)('the program a wrapper first on PATH runs counts, not only the wrapper', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'boite-wrapped-agent-'));
  const path = process.env.PATH;
  try {
    const shims = join(dir, 'shims');
    const programs = join(dir, 'programs');
    mkdirSync(shims);
    mkdirSync(programs);
    // A launcher that caps agents runs the next program of its name on PATH.
    writeFileSync(join(shims, 'wrapped-agent'), '#!/bin/sh\nexec next-on-path "$@"\n', { mode: 0o755 });
    // A native build, so no wrapper of its own: the copies after it on PATH still count.
    writeFileSync(join(programs, 'wrapped-agent'), '\x7fELF agent 1.0.0\n', { mode: 0o755 });
    // A second install further down PATH, which the wrapper may pick instead.
    const others = join(dir, 'others');
    mkdirSync(others);
    writeFileSync(join(others, 'wrapped-agent'), '#!/bin/sh\necho 1.0.0 # another install\n', { mode: 0o755 });
    process.env.PATH = [shims, programs, others, path].join(':');
    const profile = { detect: {}, executable: [{ kind: 'path', value: 'wrapped-agent' }], env: {} };
    const provider = { id: 'wrapped', protocol: 'acp', profiles: { linux: profile, macos: profile, windows: profile } } as unknown as ProviderDescriptor;
    const before = catalogIdentity(provider, {}, false);
    writeFileSync(join(programs, 'wrapped-agent'), '\x7fELF agent 2.0.0 updated\n');
    touchLater(join(programs, 'wrapped-agent'));
    const updated = catalogIdentity(provider, {}, false);
    expect(updated).not.toBe(before);
    writeFileSync(join(others, 'wrapped-agent'), '#!/bin/sh\necho 2.0.0 # the other install updated\n');
    touchLater(join(others, 'wrapped-agent'));
    expect(catalogIdentity(provider, {}, false)).not.toBe(updated);
  } finally {
    process.env.PATH = path;
    await removeDir(dir);
  }
});

test.skipIf(windows || !['x64', 'arm64'].includes(process.arch))("behind a wrapper, the native binary npm's Codex launcher starts counts", async () => {
  const dir = mkdtempSync(join(tmpdir(), 'boite-wrapped-codex-'));
  const path = process.env.PATH;
  try {
    const shims = join(dir, 'shims');
    const [pkg, triple] = process.platform === 'darwin'
      ? [`codex-darwin-${process.arch}`, process.arch === 'x64' ? 'x86_64-apple-darwin' : 'aarch64-apple-darwin']
      : [`codex-linux-${process.arch}`, process.arch === 'x64' ? 'x86_64-unknown-linux-musl' : 'aarch64-unknown-linux-musl'];
    // One npm install of Codex under a prefix: its bin link, its launcher and the native binary that launcher starts.
    const install = (prefix: string) => {
      const npmBin = join(dir, prefix, 'bin');
      const codexPackage = join(dir, prefix, 'lib', 'node_modules', '@openai', 'codex');
      const nativeDir = join(codexPackage, 'node_modules', '@openai', pkg, 'vendor', triple, 'bin');
      const native = join(nativeDir, 'codex');
      for (const folder of [npmBin, join(codexPackage, 'bin'), nativeDir]) mkdirSync(folder, { recursive: true });
      writeFileSync(native, '#!/bin/sh\necho 1.0.0\n', { mode: 0o755 });
      writeFileSync(join(codexPackage, 'bin', 'codex.js'), `#!/bin/sh\nexec "${native}" "$@"\n`, { mode: 0o755 });
      symlinkSync(join(codexPackage, 'bin', 'codex.js'), join(npmBin, 'codex'));
      return { npmBin, native };
    };
    mkdirSync(shims);
    const first = install('npm');
    // A second install further down PATH, which the wrapper may pick instead.
    const second = install('npm-other');
    writeFileSync(join(shims, 'codex'), '#!/bin/sh\nexec next-on-path "$@"\n', { mode: 0o755 });
    process.env.PATH = [shims, first.npmBin, second.npmBin, path].join(':');
    const profile = { detect: {}, executable: [{ kind: 'path', value: 'codex' }], env: {} };
    const provider = { id: 'codex', protocol: 'codex-appserver', profiles: { linux: profile, macos: profile, windows: profile } } as unknown as ProviderDescriptor;
    const before = catalogIdentity(provider, {}, false);
    // An update that replaces only the native binary.
    writeFileSync(first.native, '#!/bin/sh\necho 2.0.0 # updated\n');
    touchLater(first.native);
    const updated = catalogIdentity(provider, {}, false);
    expect(updated).not.toBe(before);
    // The same for the second install's native binary.
    writeFileSync(second.native, '#!/bin/sh\necho 2.0.0 # the other install updated\n');
    touchLater(second.native);
    expect(catalogIdentity(provider, {}, false)).not.toBe(updated);
  } finally {
    process.env.PATH = path;
    await removeDir(dir);
  }
});

test("Muse's release record and the binary it names count, not only its launcher", async () => {
  const dir = mkdtempSync(join(tmpdir(), 'boite-muse-launcher-'));
  try {
    const launcher = join(dir, windows ? 'muse.cmd' : 'muse');
    const binary = (version: string) => join(dir, `muse-bin-${version}${windows ? '.exe' : ''}`);
    writeFileSync(launcher, 'launcher', { mode: 0o755 });
    writeFileSync(join(dir, '.muse-version'), '1.4.1');
    writeFileSync(binary('1.4.1'), 'first');
    writeFileSync(binary('1.4.2'), 'second');
    const profile = { detect: {}, executable: [{ kind: 'file', value: launcher }], env: {} };
    const provider = { id: 'muse', protocol: 'muse', profiles: { linux: profile, macos: profile, windows: profile } } as unknown as ProviderDescriptor;
    const stamps = [catalogIdentity(provider, {}, false)];
    // The launcher's own update writes the record in place, beside a binary already there.
    writeFileSync(join(dir, '.muse-version'), '1.4.2');
    touchLater(join(dir, '.muse-version'));
    stamps.push(catalogIdentity(provider, {}, false));
    // A build copied over the binary the record names.
    writeFileSync(binary('1.4.2'), 'second, rebuilt');
    touchLater(binary('1.4.2'));
    stamps.push(catalogIdentity(provider, {}, false));
    expect(new Set(stamps).size).toBe(3);
  } finally {
    await removeDir(dir);
  }
});

/**
 * The real pi driver started through a launcher on disk that can rewrite its
 * own `models.json` as it starts, the way an edit lands while pi answers.
 */
async function withPi(run: (pi: { client: CoreClient; config: string; reads: () => number; editDuringNextRead: () => void; breakReads: () => void; accountId: string }) => Promise<void>): Promise<void> {
  const harness = await startTestCore();
  const dir = harness.dataDir;
  const home = join(dir, 'pi-agent');
  const config = join(home, 'models.json');
  const transcript = join(dir, 'pi-reads');
  const marker = join(dir, 'pi-edit-during-read');
  const broken = join(dir, 'pi-broken');
  const fixture = join(import.meta.dir, 'fixtures', 'pi-agent.ts');
  mkdirSync(home);
  writeFileSync(config, '{}');
  const program = join(dir, 'pi.sh');
  writeFileSync(program, [
    '#!/bin/sh',
    `printf 'read\\n' >> "${transcript}"`,
    `if test -f "${marker}"; then rm "${marker}"; printf '{"edited":true}' > "${config}"; fi`,
    `if test -f "${broken}"; then exit 3; fi`,
    `exec "${process.execPath}" "${fixture}" "$@"`,
  ].join('\n') + '\n', { mode: 0o755 });
  const profile = profileFor(harness.core.providers.require('pi'))!;
  profile.executable = [{ kind: 'file', value: program }];
  profile.env = { ...profile.env, PI_CODING_AGENT_DIR: home };
  try {
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'pi', label: 'Fixture pi', useDefaultLocation: true });
    await run({
      client, config, accountId: account.id,
      reads: () => readFileSync(transcript, 'utf8').trim().split('\n').length,
      editDuringNextRead: () => writeFileSync(marker, ''),
      breakReads: () => writeFileSync(broken, ''),
    });
  } finally {
    delete process.env['PI_FAKE_CASE'];
    await harness.stop();
  }
}

test.skipIf(windows)("pi's models.json edited while pi answers is read once more, not refused", () => withPi(async ({ client, reads, editDuringNextRead, accountId }) => {
  const published: number[] = [];
  client.on('providers.probed', event => { if (event.accountId === accountId) published.push(event.probedAt); });
  const first = await client.call('providers.probe', { providerId: 'pi', accountId });
  editDuringNextRead();
  const again = await client.call('providers.probe', { providerId: 'pi', accountId, refresh: true });
  expect(again.models).toEqual(first.models);
  expect(reads()).toBe(3);
  expect(published).toHaveLength(2);
}));

test.skipIf(windows)("an edit to pi's models.json shows the last list at once and publishes the new one behind it", () => withPi(async ({ client, config, reads, accountId }) => {
  const before = await client.call('providers.probe', { providerId: 'pi', accountId });
  process.env['PI_FAKE_CASE'] = 'only';
  writeFileSync(config, '{"after":true}');
  const read = client.next('providers.probed', event => event.accountId === accountId, 5000);
  const look = await client.call('providers.probe', { providerId: 'pi', accountId });
  expect(look.models).toEqual(before.models);
  const after = (await read).models.map(model => model.id);
  expect(after).toContain('fake-b/Plain');
  expect(after).not.toEqual(before.models.map(model => model.id));
  expect(reads()).toBe(2);
}));

test.skipIf(windows)("after an edit to pi's models.json, a read that fails leaves the last list answering until the retry delay", () => withPi(async ({ client, config, reads, breakReads, accountId }) => {
  const before = await client.call('providers.probe', { providerId: 'pi', accountId });
  breakReads();
  writeFileSync(config, '{"after":true}');
  expect((await client.call('providers.probe', { providerId: 'pi', accountId })).models).toEqual(before.models);
  // The read behind that look fails.
  await waitFor(() => reads() === 2);
  await settle();
  for (let i = 0; i < 3; i++) expect((await client.call('providers.probe', { providerId: 'pi', accountId })).models).toEqual(before.models);
  await settle();
  expect(reads()).toBe(2);
}));

test('a read the account outdated while it ran is not read again over what replaced it', () => withAgent(async ({ client, program, reads, ask, hold }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Renamed during the read' });
  expect(await ask(account.id)).toEqual(first);
  const open = hold();
  const refresh = client.call('providers.probe', { providerId: 'echo', accountId: account.id, refresh: true }).catch(error => String(error));
  await waitFor(() => reads.get(account.id) === 2);
  writeFileSync(program, '#!/bin/sh\necho 2.0.0 # installed while the agent answered\n');
  touchLater(program);
  await client.call('accounts.rename', { accountId: account.id, label: 'Renamed' });
  open();
  expect(await refresh).toContain('the provider or account changed during discovery');
  await settle();
  expect(reads.get(account.id)).toBe(2);
}));

test("another agent's list announced while this one answers, or after, leaves its read published and kept", () => withAgent(async ({ harness, client, program, reads, ask, hold, fail }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Read beside an update' });
  const published: ModelInfo[][] = [];
  client.on('providers.probed', event => { if (event.accountId === account.id) published.push(event.models); });
  const dropped: string[][] = [];
  client.on('providers.catalogsDropped', event => dropped.push(event.providerIds));
  const open = hold();
  const answer = ask(account.id).catch(error => String(error));
  await waitFor(() => reads.get(account.id) === 1);
  // A version read of another agent, updated meanwhile, announces the providers: this one's descriptor and program stay.
  harness.core.bus.emit('providers.updated', harness.core.providers.list());
  open();
  expect(await answer).toEqual(first);
  expect(published).toEqual([first]);
  expect(await ask(account.id)).toEqual(first);
  await settle();
  expect(reads.get(account.id)).toBe(1);
  // Announced after the read, it leaves what the driver kept: model checks accept the list just published.
  const announce = () => harness.core.bus.emit('providers.updated', harness.core.providers.list());
  announce();
  expect(probedModelsOf('echo', 'echo', account.id)).toEqual(first);
  expect(await ask(account.id)).toEqual(first);
  // Nothing dropped, so a client keeps every list too.
  await settle();
  expect(dropped).toEqual([]);
  // Another agent switched off drops its lists only, here and in every client.
  await client.call('providers.setEnabled', { providerId: 'claude', enabled: false });
  await waitFor(() => dropped.length === 1);
  expect(dropped).toEqual([['claude']]);
  expect(await ask(account.id)).toEqual(first);
  await settle();
  expect(reads.get(account.id)).toBe(1);
  // This agent updated: its version read announces the providers, the read behind the look fails, and the last list stays without another read.
  fail(true);
  writeFileSync(program, '#!/bin/sh\necho 2.0.0 # a broken release\n');
  touchLater(program);
  announce();
  for (let i = 0; i < 3; i++) expect(await ask(account.id)).toEqual(first);
  await settle();
  expect(reads.get(account.id)).toBe(2);
}));

test('a read under way when an update from Boite drops its lists is neither published nor saved', () => withAgent(async ({ harness, client, reads, ask, hold }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Read across an update' });
  const published: ModelInfo[][] = [];
  client.on('providers.probed', event => { if (event.accountId === account.id) published.push(event.models); });
  const open = hold();
  const answer = ask(account.id).catch(error => String(error));
  await waitFor(() => reads.get(account.id) === 1);
  // What updates.ts does once the updater ran: the program keeps its path and its stamp.
  forgetReleaseCatalogs(harness.core, 'echo');
  harness.core.bus.emit('providers.updated', harness.core.providers.list());
  open();
  expect(await answer).toMatch(/changed during discovery/);
  await settle();
  expect(published).toEqual([]);
  expect(readSavedCatalog(harness.core, 'echo', account.id)).toBeNull();
}));

test('a read the account outdated and that fails leaves the list a sign-in left meanwhile', () => withAgent(async ({ harness, client, reads, ask, hold, fail, seed }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Signed in again while read' });
  const open = hold();
  const answer = ask(account.id).then(() => 'answered', () => 'refused');
  await waitFor(() => reads.get(account.id) === 1);
  // A sign-in changes the account and leaves its own list with the driver, as ACP's login does.
  await client.call('accounts.rename', { accountId: account.id, label: 'Signed in again' });
  seed(account.id, second);
  fail(true);
  open();
  expect(await answer).toBe('refused');
  expect(probedModelsOf(harness.core.providers.require('echo').protocol, 'echo', account.id)).toEqual(second);
}));

test('a read under way when its agent is switched off and on again is neither published nor saved', () => withAgent(async ({ harness, client, reads, ask, hold }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Read across a switch' });
  const published: ModelInfo[][] = [];
  client.on('providers.probed', event => { if (event.accountId === account.id) published.push(event.models); });
  const open = hold();
  const answer = ask(account.id).catch(error => String(error));
  await waitFor(() => reads.get(account.id) === 1);
  // The setup comes back as it was: the lists dropped meanwhile stay dropped.
  await client.call('providers.setEnabled', { providerId: 'echo', enabled: false });
  await client.call('providers.setEnabled', { providerId: 'echo', enabled: true });
  open();
  expect(await answer).toMatch(/changed during discovery/);
  await settle();
  expect(published).toEqual([]);
  expect(readSavedCatalog(harness.core, 'echo', account.id)).toBeNull();
  // The next look starts the agent again.
  expect(await ask(account.id)).toEqual(second);
}));

test.each([['an update from Boite dropped the lists', 'update', second, 2], ['the account was renamed', 'rename', first, 2]] as const)('a look asked once %s is not joined to the read it outdated', (_how, change, listed, read) => withAgent(async ({ harness, client, reads, ask, hold }) => {
  const account = await client.call('accounts.add', { providerId: 'echo', label: 'Look after an update' });
  const open = hold();
  const outdated = ask(account.id).catch(error => String(error));
  await waitFor(() => reads.get(account.id) === 1);
  if (change === 'rename') await client.call('accounts.rename', { accountId: account.id, label: 'Renamed meanwhile' });
  else {
    forgetReleaseCatalogs(harness.core, 'echo');
    harness.core.bus.emit('providers.updated', harness.core.providers.list());
  }
  // A second client asks once it heard the change, while the old read still runs.
  const after = ask(account.id).catch(error => String(error));
  await settle();
  open();
  expect(await outdated).toMatch(/changed during discovery/);
  // Not joined to the old read. A drop also forgets what that read left with the
  // driver, so the agent starts again; a renamed account is answered from its
  // agent's list, and one read behind that answer says what the agent runs now.
  expect(await after).toEqual(listed);
  await waitFor(() => reads.get(account.id) === read);
  await settle();
  expect(reads.get(account.id)).toBe(read);
}));

test('a local agent added re-reads every descriptor: only its own lists drop, and a read under way is published', async () => {
  let reads = 0;
  let gate: Promise<void> | null = null;
  const kept = new Map<string, ModelInfo[]>();
  const restore = setDriver('echo', {
    ...getDriver('echo'),
    probe: async (ctx) => {
      const held = kept.get(ctx.accountId);
      if (held !== undefined) return { models: held, probedAt: Date.now() };
      reads++;
      if (gate !== null) await gate;
      kept.set(ctx.accountId, first);
      return { models: first, probedAt: Date.now() };
    },
    probedModels: (_providerId, accountId) => kept.get(accountId) ?? null,
    forgetProbes: (filter) => {
      if (filter?.providerId !== undefined && filter.providerId !== 'echo') return;
      for (const accountId of [...kept.keys()]) if (filter?.accountId === undefined || filter.accountId === accountId) kept.delete(accountId);
    },
  });
  const harness = await startTestCore();
  try {
    const client = await harness.connect();
    const dropped: string[][] = [];
    const heard: string[] = [];
    client.on('providers.catalogsDropped', event => { dropped.push(event.providerIds); heard.push('dropped'); });
    client.on('providers.updated', () => heard.push('updated'));
    const ask = async (accountId: string) => (await client.call('providers.probe', { providerId: 'echo', accountId })).models;
    const read = await client.call('accounts.add', { providerId: 'echo', label: 'Read before' });
    const reading = await client.call('accounts.add', { providerId: 'echo', label: 'Reading meanwhile' });
    expect(await ask(read.id)).toEqual(first);
    const opened = Promise.withResolvers<void>();
    gate = opened.promise;
    const answer = ask(reading.id).catch(error => String(error));
    await waitFor(() => reads === 2);
    const added = await client.call('providers.addLocal', { name: 'Mine', command: 'bun', args: [], env: {} });
    await waitFor(() => dropped.length > 0);
    gate = null;
    opened.resolve();
    expect(dropped).toEqual([[added.providerId]]);
    // A client hears the list first, then which of its lists to drop.
    expect(heard).toEqual(['updated', 'dropped']);
    expect(await answer).toEqual(first);
    expect(await ask(read.id)).toEqual(first);
    await settle();
    expect(reads).toBe(2);
  } finally {
    restore();
    await harness.stop();
  }
});

test.skipIf(windows)("pi's model sources are where pi reads them: its home shorthand, a file URL, the core's own variable and its default folder", async () => {
  const harness = await startTestCore();
  const inherited = process.env['PI_CODING_AGENT_DIR'];
  delete process.env['PI_CODING_AGENT_DIR'];
  try {
    const pi = harness.core.providers.require('pi');
    const home = join(harness.dataDir, 'home');
    const sources = (dir?: string) => modelSourceFiles(pi, { HOME: home, ...(dir === undefined ? {} : { PI_CODING_AGENT_DIR: dir }) }, false);
    // Only models.json: pi rewrites its settings.json at every model pick, and that file decides the model it starts on, not its list.
    const inside = (dir: string) => [join(dir, 'models.json')];
    expect(sources('~/external')).toEqual(inside(join(home, 'external')));
    expect(sources(`file://${join(home, 'url')}`)).toEqual(inside(join(home, 'url')));
    expect(sources()).toEqual(inside(join(home, '.pi', 'agent')));
    // pi starts with the core's environment under the account's.
    process.env['PI_CODING_AGENT_DIR'] = '~/inherited';
    expect(sources()).toEqual(inside(join(home, 'inherited')));
    delete process.env['PI_CODING_AGENT_DIR'];
    // A relative folder follows the folder pi starts in, which the core cannot know here.
    expect(sources('relative/agent')).toEqual([]);
  } finally {
    if (inherited === undefined) delete process.env['PI_CODING_AGENT_DIR'];
    else process.env['PI_CODING_AGENT_DIR'] = inherited;
    await harness.stop();
  }
});

test.skipIf(windows)('behind the subscription gateway, a native read that fails while the agent changes is read again before anything is published', async () => {
  const gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => Response.json({ data: [{ id: 'codex/routed', name: 'Routed', supported_endpoint_types: ['openai-response'] }] }) });
  const base = `http://127.0.0.1:${gateway.port}`;
  const harness = await startTestCore({ settings: { subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: `${base}/v1`, dashboardUrl: `${base}/admin/#quotas` } } });
  const program = join(harness.dataDir, 'codex');
  let reads = 0;
  const restore = setDriver('codex-appserver', {
    ...getDriver('codex-appserver'),
    probe: async () => {
      reads++;
      if (reads === 2) {
        writeFileSync(program, '#!/bin/sh\necho 2.0.0 # replaced while it started\n');
        touchLater(program);
        throw new Error('the agent did not start while it was replaced');
      }
      const id = reads === 1 ? 'native-old' : 'native-new';
      return { models: [{ id, name: id }], probedAt: Date.now() };
    },
  });
  try {
    writeFileSync(program, '#!/bin/sh\necho 1.0.0\n', { mode: 0o755 });
    profileFor(harness.core.providers.require('codex'))!.executable = [{ kind: 'file', value: program }];
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'codex', label: 'Behind the gateway' });
    const params = { providerId: 'codex', accountId: account.id };
    expect((await client.call('providers.probe', params)).models.map(model => model.id)).toEqual(['native-old', 'codex/routed']);
    const published: string[][] = [];
    client.on('providers.probed', event => { if (event.accountId === account.id) published.push(event.models.map(model => model.id)); });
    expect((await client.call('providers.probe', { ...params, refresh: true })).models.map(model => model.id)).toEqual(['native-new', 'codex/routed']);
    expect(reads).toBe(3);
    expect(published).toEqual([['native-new', 'codex/routed']]);
  } finally {
    restore();
    await harness.stop();
    gateway.stop(true);
  }
});

test.skipIf(windows)('behind the subscription gateway, a request for one model after a change keeps what it read for when the agent fails next', async () => {
  const gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => Response.json({ data: [{ id: 'codex/routed', name: 'Routed', supported_endpoint_types: ['openai-response'] }] }) });
  const base = `http://127.0.0.1:${gateway.port}`;
  const harness = await startTestCore({ settings: { subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: `${base}/v1`, dashboardUrl: `${base}/admin/#quotas` } } });
  const program = join(harness.dataDir, 'codex');
  let reads = 0;
  const restore = setDriver('codex-appserver', {
    ...getDriver('codex-appserver'),
    probe: async () => {
      reads++;
      if (reads === 3) throw new Error('the agent did not start');
      const id = reads === 1 ? 'native-old' : 'native-new';
      return { models: [{ id, name: id }], probedAt: Date.now() };
    },
  });
  try {
    writeFileSync(program, '#!/bin/sh\necho 1.0.0\n', { mode: 0o755 });
    profileFor(harness.core.providers.require('codex'))!.executable = [{ kind: 'file', value: program }];
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'codex', label: 'Model read behind the gateway' });
    const params = { providerId: 'codex', accountId: account.id };
    expect((await client.call('providers.probe', params)).models.map(model => model.id)).toEqual(['native-old', 'codex/routed']);
    writeFileSync(program, '#!/bin/sh\necho 2.0.0 # updated outside Boite\n');
    touchLater(program);
    expect((await client.call('providers.probe', { ...params, model: 'native-old' })).models.map(model => model.id)).toEqual(['native-new', 'codex/routed']);
    // The next read fails: the agent's list falls back on the one read last, not the one before the update.
    expect((await client.call('providers.probe', { ...params, refresh: true })).models.map(model => model.id)).toEqual(['native-new', 'codex/routed']);
    expect(reads).toBe(3);
  } finally {
    restore();
    await harness.stop();
    gateway.stop(true);
  }
});
