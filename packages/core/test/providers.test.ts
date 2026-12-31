import { currentOs, homePath } from '../src/paths.ts';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { ProviderRegistry } from '../src/providers/loader.ts';
import { DSH_GATEWAY_ROUTE, type Account } from '@boite/contracts';
import { assertDriverRunnable } from '../src/drivers/index.ts';
import { resolveCommand } from '../src/providers/resolve.ts';
import { BOITEOS_AGENT_SHIM } from '../src/providers/opencode.ts';
import { globalRoots } from '../src/providers/npm.ts';
import { delimiter, join, sep } from 'node:path';
import { afterEach, beforeEach, describe, expect, spyOn, test } from 'bun:test';
import { startTestCore, waitFor } from './harness.ts';
import type { TestCore } from './harness.ts';

let harness: TestCore;

function writeUserDescriptor(name: string, body: unknown): string {
  const dir = join(harness.dataDir, 'providers');
  mkdirSync(dir, { recursive: true });
  const file = join(dir, name);
  writeFileSync(file, JSON.stringify(body, null, 2), 'utf8');
  return file;
}

function validDescriptor(): Record<string, unknown> {
  return {
    id: 'mine',
    schemaVersion: 1,
    name: 'Mine',
    shortName: 'Mine',
    protocol: 'acp',
    roots: ['{isolationDir}'],
    profiles: {
      windows: {
        detect: {},
        executable: [{ kind: 'path', value: 'mine' }],
        isolation: { MINE_HOME: '{isolationDir}' },
        close: { processes: ['mine.exe'] },
      },
      linux: { detect: {}, executable: [{ kind: 'path', value: 'mine' }], isolation: { MINE_HOME: '{isolationDir}' } },
      macos: { detect: {}, executable: [{ kind: 'path', value: 'mine' }], isolation: { MINE_HOME: '{isolationDir}' } },
    },
    auth: { kind: 'none' },
    models: [{ id: 'mine-1', name: 'Mine 1', default: true }],
    capabilities: {
      approvals: true,
      hooks: false,
      checkpoint: false,
      images: false,
      planMode: false,
      resume: true,
    },
  };
}

beforeEach(async () => {
  harness = await startTestCore();
});

afterEach(async () => {
  await harness.stop();
});

describe('providers', () => {
  test('common environment expands for every OS and profile values override it', () => {
    const descriptor = validDescriptor();
    descriptor.env = { XDG_DATA_HOME: '{home}/.local/share/mine', MINE_MODE: 'common' };
    (descriptor.profiles as Record<string, Record<string, unknown>>).windows!.env = { MINE_MODE: 'windows' };
    writeUserDescriptor('common-env.json', descriptor);
    expect(harness.core.providers.load().rejected).toEqual([]);
    const profiles = harness.core.providers.require('mine').profiles;
    for (const os of ['windows', 'linux', 'macos'] as const) {
      expect(profiles[os]?.env).toEqual({ XDG_DATA_HOME: `${homePath()}/.local/share/mine`, MINE_MODE: os === 'windows' ? 'windows' : 'common' });
    }
    descriptor.env = { XDG_DATA_HOME: 42 };
    writeUserDescriptor('common-env.json', descriptor);
    expect(harness.core.providers.load().rejected).toMatchObject([{ field: 'env.XDG_DATA_HOME' }]);
  });

  test('toolSearch is an optional boolean capability', () => {
    const descriptor = validDescriptor();
    writeUserDescriptor('tool-search.json', descriptor);
    expect(harness.core.providers.load().rejected).toEqual([]);
    expect(harness.core.providers.require('mine').capabilities.toolSearch).toBeUndefined();
    (descriptor.capabilities as Record<string, unknown>).toolSearch = true;
    writeUserDescriptor('tool-search.json', descriptor);
    expect(harness.core.providers.load().rejected).toEqual([]);
    expect(harness.core.providers.require('mine').capabilities.toolSearch).toBe(true);
    (descriptor.capabilities as Record<string, unknown>).toolSearch = 'yes';
    writeUserDescriptor('tool-search.json', descriptor);
    expect(harness.core.providers.load().rejected).toMatchObject([{ field: 'capabilities.toolSearch' }]);
  });

  test('a directory cannot mask a runnable fallback executable', () => {
    const directory = join(harness.dataDir, 'not-an-executable');
    mkdirSync(directory);
    expect(resolveCommand({ detect: {}, executable: [
      { kind: 'file', value: directory },
      { kind: 'file', value: process.execPath },
    ], isolation: {} })?.executable).toBe(process.execPath);
  });

  test.skipIf(!existsSync(BOITEOS_AGENT_SHIM))('a BoiteOS shim resolves only while it has a real CLI to run', () => {
    const shimDir = join(harness.dataDir, 'shims');
    const installDir = join(harness.dataDir, 'programs');
    mkdirSync(shimDir);
    mkdirSync(installDir);
    const shim = join(shimDir, 'mine');
    symlinkSync(BOITEOS_AGENT_SHIM, shim);
    const profile = { detect: {}, executable: [{ kind: 'path' as const, value: 'mine' }], isolation: {} };
    const path = process.env.PATH;
    try {
      process.env.PATH = [installDir, shimDir].join(delimiter);
      expect(resolveCommand(profile)).toBeNull();
      symlinkSync(process.execPath, join(installDir, 'mine'));
      expect(resolveCommand({ ...profile, executable: [{ kind: 'file', value: shim }] })).toBeNull();
      process.env.PATH = [shimDir, installDir].join(delimiter);
      expect(resolveCommand(profile)?.executable).toBe(shim);
      rmSync(join(installDir, 'mine'));
      expect(resolveCommand(profile)).toBeNull();
    } finally {
      process.env.PATH = path;
    }
  });

  test.skipIf(process.platform === 'win32' || !['x64', 'arm64'].includes(process.arch))('codex on PATH as npm\'s Node launcher runs the binary beside it, a wrapper in front of it still runs', () => {
    const prefix = join(harness.dataDir, 'codex-prefix');
    const pkg = join(prefix, 'lib', 'node_modules', '@openai', 'codex');
    const launcher = join(pkg, 'bin', 'codex.js');
    const platform = `codex-${currentOs() === 'macos' ? 'darwin' : 'linux'}-${process.arch}`;
    const triple = `${process.arch === 'x64' ? 'x86_64' : 'aarch64'}-${currentOs() === 'macos' ? 'apple-darwin' : 'unknown-linux-musl'}`;
    const vendor = join(pkg, 'node_modules', '@openai', platform, 'vendor', triple, 'bin', 'codex');
    const wrappers = join(harness.dataDir, 'codex-wrappers');
    for (const dir of [join(launcher, '..'), join(vendor, '..'), join(prefix, 'bin'), wrappers]) mkdirSync(dir, { recursive: true });
    writeFileSync(launcher, '#!/usr/bin/env node\n');
    writeFileSync(vendor, '#!/bin/sh\n');
    writeFileSync(join(wrappers, 'codex'), '#!/bin/sh\nexec codex "$@"\n');
    for (const file of [launcher, vendor, join(wrappers, 'codex')]) chmodSync(file, 0o755);
    const shim = join(prefix, 'bin', 'codex');
    symlinkSync('../lib/node_modules/@openai/codex/bin/codex.js', shim);
    const profile = { detect: {}, executable: [{ kind: 'path' as const, value: 'codex' }], isolation: {} };
    const saved = process.env['PATH'];
    try {
      process.env['PATH'] = join(prefix, 'bin');
      // Through links, as the launcher finds it: macOS's `/var` is `/private/var`.
      expect(resolveCommand(profile)).toEqual({ executable: realpathSync(vendor), prefix: [], shown: shim, updateEnv: {} });

      process.env['PATH'] = [wrappers, join(prefix, 'bin')].join(delimiter);
      expect(resolveCommand(profile)?.executable).toBe(join(wrappers, 'codex'));

      // A layout with no binary where npm puts it: the launcher finds its own way.
      rmSync(vendor);
      process.env['PATH'] = join(prefix, 'bin');
      expect(resolveCommand(profile)).toEqual({ executable: shim, prefix: [], shown: shim, updateEnv: {} });
    } finally {
      process.env['PATH'] = saved;
    }
  });

  test.skipIf(process.platform !== 'win32')('an npm launcher script on PATH is not an agent to start, but a program behind it is', () => {
    const shims = join(harness.dataDir, 'npm-prefix');
    const programs = join(harness.dataDir, 'programs');
    mkdirSync(shims);
    mkdirSync(programs);
    writeFileSync(join(shims, 'fakeagent.cmd'), '@echo off\r\n');
    const saved = process.env['PATH'];
    try {
      process.env['PATH'] = shims;
      const profile = { detect: {}, executable: [{ kind: 'path' as const, value: 'fakeagent' }], isolation: {} };
      // node's spawn refuses a .cmd with EINVAL: the agent is missing, and its install is offered.
      expect(resolveCommand(profile)).toBeNull();

      writeFileSync(join(programs, 'fakeagent.exe'), 'MZ');
      process.env['PATH'] = [shims, programs].join(delimiter);
      expect(resolveCommand(profile)?.executable.toLowerCase()).toBe(join(programs, 'fakeagent.exe').toLowerCase());

      // A profile that names a launcher script itself maps one to its program, as Muse does.
      process.env['PATH'] = shims;
      const scripted = { ...profile, executable: [{ kind: 'file' as const, value: join(programs, 'missing.cmd') }, ...profile.executable] };
      expect(resolveCommand(scripted)?.executable.toLowerCase()).toBe(join(shims, 'fakeagent.cmd').toLowerCase());
    } finally {
      process.env['PATH'] = saved;
    }
  });

  test.skipIf(process.platform !== 'win32')('a detect.command that finds only a launcher script reads unavailable, and a program later on PATH makes it available', async () => {
    const shims = join(harness.dataDir, 'detect-shims');
    const programs = join(harness.dataDir, 'detect-programs');
    mkdirSync(shims);
    mkdirSync(programs);
    writeFileSync(join(shims, 'fakedetect.cmd'), '@echo off\r\n');
    const descriptor = validDescriptor();
    descriptor['id'] = 'detected';
    (descriptor['profiles'] as Record<string, unknown>)['windows'] = { detect: { command: 'fakedetect' }, executable: [], isolation: {} };
    writeUserDescriptor('detected.json', descriptor);
    const saved = process.env['PATH'];
    try {
      process.env['PATH'] = shims;
      const client = await harness.connect();
      const { loaded, rejected } = await client.call('providers.reload', {});
      expect(rejected).toEqual([]);
      expect(loaded.find((provider) => provider.id === 'detected')?.available).toBe(false);

      writeFileSync(join(programs, 'fakedetect.exe'), 'MZ');
      process.env['PATH'] = [shims, programs].join(delimiter);
      expect(harness.core.providers.summary('detected')?.available).toBe(true);
    } finally {
      process.env['PATH'] = saved;
    }
  });

  test.skipIf(process.platform !== 'win32')('an {npmRoot} candidate finds the program an npm package vendors under the prefix whose shim is on PATH', async () => {
    // A custom prefix, as nvm-windows, fnm or scoop make one: the shim in it, the package under its node_modules.
    const prefix = join(harness.dataDir, 'custom-prefix');
    const vendored = join(prefix, 'node_modules', 'fake-npm-agent', 'bin');
    mkdirSync(vendored, { recursive: true });
    writeFileSync(join(prefix, 'npmagent.cmd'), '@echo off\r\n');
    const exe = join(vendored, 'npmagent.exe');
    writeFileSync(exe, 'MZ');
    const descriptor = validDescriptor();
    descriptor['id'] = 'npm-rooted';
    (descriptor['profiles'] as Record<string, unknown>)['windows'] = {
      detect: {},
      executable: [
        { kind: 'file', value: '{npmRoot}/fake-npm-agent/bin/npmagent.exe' },
        { kind: 'path', value: 'npmagent' },
      ],
      isolation: {},
    };
    writeUserDescriptor('npm-rooted.json', descriptor);
    const saved = process.env['PATH'];
    try {
      process.env['PATH'] = prefix;
      const client = await harness.connect();
      const { loaded, rejected } = await client.call('providers.reload', {});
      expect(rejected).toEqual([]);
      const found = loaded.find((provider) => provider.id === 'npm-rooted');
      expect(found?.available).toBe(true);
      expect(found?.executable?.toLowerCase()).toBe(exe.toLowerCase());
      expect(harness.core.providers.launcherScriptOnly('npm-rooted')).toBeNull();

      // Without the vendored program only the shim is left: missing, and a turn says why.
      rmSync(exe);
      const summary = harness.core.providers.summary('npm-rooted');
      expect(summary?.available).toBe(false);
      const script = harness.core.providers.launcherScriptOnly('npm-rooted');
      expect(script?.toLowerCase()).toBe(join(prefix, 'npmagent.cmd').toLowerCase());
      const account: Account = { id: 'acc_x', providerId: 'npm-rooted', label: 'Default', isolationDir: null, status: 'ok', identity: null, createdAt: 0 };
      expect(() => assertDriverRunnable('acp', summary, account, () => harness.core.providers.launcherScriptOnly('npm-rooted')))
        .toThrow(`PATH has only the launcher script ${script}, which Boite cannot start`);
    } finally {
      process.env['PATH'] = saved;
    }
  });

  test('{npmRoot} is refused anywhere but the start of a file candidate', async () => {
    const client = await harness.connect();
    const placements = [
      { kind: 'path', value: '{npmRoot}/agent' },
      { kind: 'file', value: '{home}/{npmRoot}/agent.exe' },
      { kind: 'file', value: '{npmRoot}agent.exe' },
    ];
    for (const [index, candidate] of placements.entries()) {
      const descriptor = validDescriptor();
      descriptor['id'] = `npm-misplaced-${index}`;
      (descriptor['profiles'] as Record<string, unknown>)['linux'] = { detect: {}, executable: [candidate], isolation: {} };
      writeUserDescriptor(`npm-misplaced-${index}.json`, descriptor);
    }
    const { rejected } = await client.call('providers.reload', {});
    const refused = rejected.filter((entry) => entry.file.includes('npm-misplaced-'));
    expect(refused.length).toBe(3);
    for (const entry of refused) {
      expect(entry.field).toBe('profiles.linux.executable[0].value');
      expect(entry.expected).toContain('{npmRoot} only at the start of a file candidate');
    }
  });

  test('a PATH lookup is remembered: a burst of resolutions walks PATH once, a reload or a vanished program reads again', () => {
    const programs = join(harness.dataDir, 'cached-programs');
    mkdirSync(programs);
    const exe = join(programs, process.platform === 'win32' ? 'cachedagent.exe' : 'cachedagent');
    const write = (): void => {
      writeFileSync(exe, process.platform === 'win32' ? 'MZ' : '#!/bin/sh\n');
      if (process.platform !== 'win32') chmodSync(exe, 0o755);
    };
    write();
    const saved = process.env['PATH'];
    const which = spyOn(Bun, 'which');
    try {
      process.env['PATH'] = programs;
      const profile = { detect: { command: 'cachedagent' }, executable: [{ kind: 'path' as const, value: 'cachedagent' }], isolation: {} };
      expect(resolveCommand(profile)?.executable.toLowerCase()).toBe(exe.toLowerCase());
      const walks = which.mock.calls.length;
      for (let index = 0; index < 20; index += 1) resolveCommand(profile);
      expect(which.mock.calls.length).toBe(walks);

      // A remembered program that is gone is looked up again, never handed to a spawn.
      rmSync(exe);
      expect(resolveCommand(profile)).toBeNull();
      // A miss stays a miss for a while; a reload forgets it.
      write();
      expect(resolveCommand(profile)).toBeNull();
      harness.core.providers.load();
      expect(resolveCommand(profile)?.executable.toLowerCase()).toBe(exe.toLowerCase());
    } finally {
      which.mockRestore();
      process.env['PATH'] = saved;
    }
  });

  test.skipIf(process.platform === 'win32')('a non-executable file cannot mask a runnable fallback on POSIX', () => {
    const file = join(harness.dataDir, 'not-executable');
    writeFileSync(file, '#!/bin/sh\nexit 0\n');
    chmodSync(file, 0o644);
    expect(resolveCommand({ detect: {}, executable: [
      { kind: 'file', value: file },
      { kind: 'file', value: process.execPath },
    ], isolation: {} })?.executable).toBe(process.execPath);
  });

  test('reload discovers a newly installed provider account once and broadcasts it', async () => {
    const body = validDescriptor();
    body.profiles = Object.fromEntries(['windows', 'linux', 'macos'].map((os) => [os, {
      detect: {}, executable: [{ kind: 'file', value: process.execPath }], isolation: {},
    }]));
    writeUserDescriptor('new-agent.json', body);
    const client = await harness.connect();
    const updates: string[] = [];
    client.on('accounts.updated', (account) => { updates.push(account.providerId); });
    await client.call('providers.reload', {});
    await client.call('providers.reload', {});
    const accounts = await client.call('accounts.list', {});
    expect(accounts.filter((account) => account.providerId === 'mine')).toHaveLength(1);
    expect(updates).toContain('mine');
  });

  test('a reload that changes nothing broadcasts nothing, and a changed descriptor still does', async () => {
    const client = await harness.connect();
    const broadcasts: number[] = [];
    client.on('providers.updated', (result) => { broadcasts.push(result.loaded.length); });
    await client.call('providers.reload', {});
    const settled = broadcasts.length;
    for (let index = 0; index < 3; index += 1) {
      expect((await client.call('providers.reload', {})).loaded.length).toBeGreaterThan(0);
    }
    // A later event proves the unchanged reloads had their chance to arrive.
    await client.call('settings.set', { asyncQuestions: false });
    expect(broadcasts.length).toBe(settled);

    const body = validDescriptor();
    body.profiles = Object.fromEntries(['windows', 'linux', 'macos'].map((os) => [os, {
      detect: {}, executable: [{ kind: 'file', value: process.execPath }], isolation: {},
    }]));
    writeUserDescriptor('changed.json', body);
    await client.call('providers.reload', {});
    await waitFor(() => broadcasts.length === settled + 1);
  });

  test('a descriptor change the rest of the summary does not show changes its revision, and a reload of the same file does not', async () => {
    writeUserDescriptor('mine.json', validDescriptor());
    harness.core.providers.load();
    const before = harness.core.providers.summary('mine')!;
    expect(before.descriptorRevision).toEqual(expect.any(String));
    harness.core.providers.load();
    expect(harness.core.providers.summary('mine')!.descriptorRevision).toBe(before.descriptorRevision);
    const body = validDescriptor();
    (body.profiles as Record<string, Record<string, unknown>>)[currentOs()]!.launch = { args: ['--other'] };
    writeUserDescriptor('mine.json', body);
    harness.core.providers.load();
    const after = harness.core.providers.summary('mine')!;
    const { descriptorRevision: _before, ...shown } = before, { descriptorRevision: _after, ...now } = after;
    expect(now).toEqual(shown);
    expect(after.descriptorRevision).not.toBe(before.descriptorRevision);
  });

  test('a list that waits on version reads while a reload changes a descriptor reaches each client after the change is announced', async () => {
    writeUserDescriptor('mine.json', validDescriptor());
    const reloader = await harness.connect();
    await reloader.call('providers.reload', {});
    const lister = await harness.connect();
    const heard: string[] = [];
    lister.on('providers.updated', (result) => { heard.push(`updated ${result.loaded.find((item) => item.id === 'mine')?.descriptorRevision}`); });
    // The first list waits on a read until its gate opens; the reload waits on the reads the new descriptor starts, which end later.
    const gates: (() => void)[] = [];
    spyOn(harness.core.providers, 'settle').mockImplementation(() => new Promise<void>((resolve) => { gates.push(resolve); }));
    const listed = lister.call('providers.list', {}).then((result) => { heard.push(`listed ${result.loaded.find((item) => item.id === 'mine')?.descriptorRevision}`); });
    await waitFor(() => (harness.core.providers.settle as unknown as { mock: { calls: unknown[] } }).mock.calls.length === 1);
    const old = harness.core.providers.summary('mine')!.descriptorRevision;
    const body = validDescriptor();
    (body.profiles as Record<string, Record<string, unknown>>)[currentOs()]!.launch = { args: ['--other'] };
    writeUserDescriptor('mine.json', body);
    const reloaded = reloader.call('providers.reload', {});
    await waitFor(() => (harness.core.providers.settle as unknown as { mock: { calls: unknown[] } }).mock.calls.length === 2);
    const revision = harness.core.providers.summary('mine')!.descriptorRevision;
    gates[0]!();
    await Bun.sleep(50);
    gates[1]!();
    await Promise.all([listed, reloaded]);
    await waitFor(() => heard.includes(`updated ${revision}`));
    // A client that read the new setup before hearing of it would keep model lists the change dropped: the list answers
    // the setup last announced, and the reload announces its own.
    expect(heard).toEqual([`listed ${old}`, `updated ${revision}`]);
  });

  test('a reload whose default accounts cannot be stored fails and announces nothing, and a list overlapping it answers without its provider', async () => {
    const client = await harness.connect();
    const heard: string[] = [];
    client.on('providers.updated', (result) => { if (result.loaded.some((item) => item.id === 'mine')) heard.push('updated mine'); });
    const gates: (() => void)[] = [];
    spyOn(harness.core.providers, 'settle').mockImplementation(() => new Promise<void>((resolve) => { gates.push(resolve); }));
    const listed = client.call('providers.list', {}).then((result) => { heard.push(`listed ${result.loaded.some((item) => item.id === 'mine') ? 'mine' : 'without'}`); });
    await waitFor(() => (harness.core.providers.settle as unknown as { mock: { calls: unknown[] } }).mock.calls.length === 1);
    writeUserDescriptor('mine.json', validDescriptor());
    // The journal refuses the default account's write once.
    const ensureDefaults = harness.core.accounts.ensureDefaults.bind(harness.core.accounts);
    let failed = false;
    harness.core.accounts.ensureDefaults = () => {
      if (failed) return ensureDefaults();
      failed = true;
      throw new Error('the journal refused the write');
    };
    const reloaded = client.call('providers.reload', {}).then(() => { heard.push('reloaded'); }, () => { heard.push('reload failed'); });
    await waitFor(() => (harness.core.providers.settle as unknown as { mock: { calls: unknown[] } }).mock.calls.length === 2);
    // The list's reads end first: it must not publish the new provider while the reload has not stored its account.
    gates[0]!();
    await Bun.sleep(50);
    gates[1]!();
    await Promise.all([listed, reloaded]);
    expect(failed).toBe(true);
    await Bun.sleep(50);
    expect(heard).toEqual(['listed without', 'reload failed']);
  });

  test('a reload that fails keeps the setup last announced, and a switch asked during it waits for it and shows that setup', async () => {
    const client = await harness.connect();
    const heard: string[] = [];
    client.on('providers.updated', (result) => { heard.push(result.loaded.some((item) => item.id === 'mine') ? 'updated mine' : 'updated without'); });
    const gates: (() => void)[] = [];
    spyOn(harness.core.providers, 'settle').mockImplementation(() => new Promise<void>((resolve) => { gates.push(resolve); }));
    writeUserDescriptor('mine.json', validDescriptor());
    const ensureDefaults = harness.core.accounts.ensureDefaults.bind(harness.core.accounts);
    let failed = false;
    harness.core.accounts.ensureDefaults = () => {
      if (failed || harness.core.providers.get('mine') === undefined) return ensureDefaults();
      failed = true;
      throw new Error('the journal refused the write');
    };
    const reloaded = client.call('providers.reload', {}).then(() => { heard.push('reloaded'); }, () => { heard.push('reload failed'); });
    await waitFor(() => gates.length === 1);
    const switched = client.call('providers.setEnabled', { providerId: 'echo', enabled: false }).then((result) => {
      heard.push(result.loaded.some((item) => item.id === 'mine') ? 'switched mine' : 'switched without');
    });
    await Bun.sleep(50);
    gates[0]!();
    await Promise.all([reloaded, switched]);
    // The switch announces after the failed reload: its list, and its answer, hold the setup last announced.
    expect(heard.filter((entry) => entry.includes('mine'))).toEqual([]);
    expect(heard).toEqual(expect.arrayContaining(['reload failed', 'updated without', 'switched without']));
    // A model read finds the setup the clients were told of, not the one the failed reload loaded.
    expect(harness.core.providers.get('mine')).toBeUndefined();
  });

  test('two reloads in a row each store the default accounts of what they loaded, and a list during them answers at once', async () => {
    const client = await harness.connect();
    const gates: (() => void)[] = [];
    spyOn(harness.core.providers, 'settle').mockImplementation(() => new Promise<void>((resolve) => { gates.push(resolve); }));
    // The journal refuses the default account of the second provider, once.
    const ensureDefaults = harness.core.accounts.ensureDefaults.bind(harness.core.accounts);
    let refused = false;
    harness.core.accounts.ensureDefaults = () => {
      if (!refused && harness.core.providers.list().loaded.some((item) => item.id === 'other')) {
        refused = true;
        throw new Error('the journal refused the write');
      }
      return ensureDefaults();
    };
    writeUserDescriptor('mine.json', validDescriptor());
    const order: string[] = [];
    const first = client.call('providers.reload', {}).then(() => { order.push('first ok'); }, () => { order.push('first failed'); });
    await waitFor(() => gates.length === 1);
    writeUserDescriptor('other.json', { ...validDescriptor(), id: 'other', name: 'Other' });
    const second = client.call('providers.reload', {}).then(() => { order.push('second ok'); }, () => { order.push('second failed'); });
    // A list while they run answers with what was last announced, after its own reads only.
    const listed = client.call('providers.list', {}).then(() => { order.push('listed'); });
    await Bun.sleep(50);
    for (let opened = 0; opened < 3; opened++) {
      await waitFor(() => gates.length > opened);
      gates[opened]!();
      await Bun.sleep(20);
    }
    await Promise.all([first, second, listed]);
    expect(order).toEqual(['first ok', 'listed', 'second failed']);
  });

  test('a model read asked while a reload runs answers under the setup that reload announces', async () => {
    const client = await harness.connect();
    const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'echo')!;
    const gates: (() => void)[] = [];
    spyOn(harness.core.providers, 'settle').mockImplementation(() => new Promise<void>((resolve) => { gates.push(resolve); }));
    const order: string[] = [];
    client.on('providers.updated', () => { order.push('updated'); });
    writeUserDescriptor('mine.json', validDescriptor());
    const reloaded = client.call('providers.reload', {}).then(() => { order.push('reloaded'); });
    await waitFor(() => gates.length === 1);
    const probed = client.call('providers.probe', { providerId: 'echo', accountId: account.id }).then(() => { order.push('probed'); });
    await Bun.sleep(200);
    gates[0]!();
    await Promise.all([reloaded, probed]);
    expect(order).toEqual(['updated', 'reloaded', 'probed']);
  });

  test('a model read that waited on one reload while another joined the queue answers after the later one too', async () => {
    const client = await harness.connect();
    const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'echo')!;
    const gates: (() => void)[] = [];
    spyOn(harness.core.providers, 'settle').mockImplementation(() => new Promise<void>((resolve) => { gates.push(resolve); }));
    const order: string[] = [];
    writeUserDescriptor('mine.json', validDescriptor());
    const first = client.call('providers.reload', {}).then(() => { order.push('first reloaded'); });
    await waitFor(() => gates.length === 1);
    const probed = client.call('providers.probe', { providerId: 'echo', accountId: account.id }).then(() => { order.push('probed'); });
    await Bun.sleep(50);
    const second = client.call('providers.reload', {}).then(() => { order.push('second reloaded'); });
    await Bun.sleep(50);
    gates[0]!();
    await waitFor(() => gates.length === 2);
    // The second reload replaced the registry and waits on its reads: a read answered now would show a setup not announced.
    await Bun.sleep(300);
    gates[1]!();
    await Promise.all([first, probed, second]);
    expect(order).toEqual(['first reloaded', 'second reloaded', 'probed']);
  });

  test('a revision is keyed to its installation: it holds over a restart, and the same descriptor elsewhere gives another', () => {
    writeUserDescriptor('mine.json', validDescriptor());
    harness.core.providers.load();
    const revision = harness.core.providers.summary('mine')!.descriptorRevision;
    // A restart reads the same key; another installation, holding the same descriptor, has its own.
    expect(new ProviderRegistry(harness.dataDir).summary('mine')!.descriptorRevision).toBe(revision);
    const other = mkdtempSync(join(tmpdir(), 'boite-revision-'));
    try {
      mkdirSync(join(other, 'providers'));
      writeFileSync(join(other, 'providers', 'mine.json'), JSON.stringify(validDescriptor()), 'utf8');
      const elsewhere = new ProviderRegistry(other).summary('mine')!.descriptorRevision;
      expect(elsewhere).toEqual(expect.any(String));
      expect(elsewhere).not.toBe(revision);
    } finally {
      rmSync(other, { recursive: true, force: true });
    }
  });

  test('a revision key that cannot be saved is told, and still serves the run', () => {
    const other = mkdtempSync(join(tmpdir(), 'boite-revision-'));
    try {
      // A folder where the key goes: nothing can be written there.
      mkdirSync(join(other, 'descriptor-revision.key'));
      const warnings: string[] = [];
      const registry = new ProviderRegistry(other, message => warnings.push(message));
      const revision = registry.list().loaded[0]!.descriptorRevision;
      expect(revision).toEqual(expect.any(String));
      expect(registry.list().loaded[0]!.descriptorRevision).toBe(revision);
      expect(warnings).toEqual([expect.stringContaining('descriptor revision key could not be saved')]);
    } finally {
      rmSync(other, { recursive: true, force: true });
    }
  });

  test('an unsupported executable resolver is rejected at its field', () => {
    const body = validDescriptor();
    body.profiles = { windows: { detect: {}, executable: [{ kind: 'registry', value: 'anything' }], isolation: {} } };
    writeUserDescriptor('unsupported.json', body);
    harness.core.providers.load();
    const rejected = harness.core.providers.list().rejected;
    expect(JSON.stringify(rejected)).toContain('profiles.windows.executable[0].kind');
  });
  test('the shipped descriptors load', async () => {
    const client = await harness.connect();
    const { loaded, rejected } = await client.call('providers.list', {});
    expect(rejected).toEqual([]);
    const ids = loaded.map((provider) => provider.id).sort();
    expect(ids).toEqual(['antigravity', 'claude', 'codex', 'dsh', 'echo', 'grok', 'hermes', 'muse', 'opencode', 'opencode-v2', 'pi', 'vibe']);
    const opencode2 = loaded.find((provider) => provider.id === 'opencode-v2');
    expect(opencode2?.enabled).toBe(true);
    expect(opencode2?.experimental).toBeUndefined();
    expect(loaded.find((provider) => provider.id === 'opencode')).toMatchObject({
      enabled: true,
      deprecated: { replacedBy: 'opencode-v2' },
    });

    const echo = loaded.find((provider) => provider.id === 'echo');
    expect(echo?.source).toBe('shipped');
    expect(echo?.protocol).toBe('echo');
    expect(echo?.available).toBe(true);
    expect(echo?.executable).toBeNull();

    const claude = loaded.find((provider) => provider.id === 'claude');
    expect(claude?.protocol).toBe('claude-sdk');
    expect(claude?.models).toEqual([]);
    expect(claude?.capabilities.planMode).toBe(true);
  });

  test('a test core resolves no installed agents when ordinary E2E fixture options are enabled', async () => {
    const options = ['BOITE_E2E_PREBUILT_UI', 'BOITE_E2E_SKIP_SHELL'];
    const saved = options.map(name => process.env[name]);
    try {
      for (const name of options) process.env[name] = '1';
      await harness.stop();
      harness = await startTestCore();
      expect(process.env.BOITE_HOST_AGENTS).toBe('0');
      const client = await harness.connect();
      const { loaded } = await client.call('providers.list', {});
      for (const provider of loaded.filter((entry) => entry.id !== 'echo')) {
        expect({ id: provider.id, available: provider.available, executable: provider.executable }).toEqual({ id: provider.id, available: false, executable: null });
      }
      expect(await client.call('providers.updates', { refresh: true })).toEqual([]);
    } finally {
      options.forEach((name, index) => {
        if (saved[index] === undefined) delete process.env[name];
        else process.env[name] = saved[index];
      });
    }
  });

  test('the shipped opencode descriptor loads, resolves its executable and offers one model', async () => {
    const client = await harness.connect();
    const { loaded, rejected } = await client.call('providers.list', {});
    expect(rejected).toEqual([]);

    const opencode = loaded.find((provider) => provider.id === 'opencode');
    expect(opencode?.source).toBe('shipped');
    expect(opencode?.protocol).toBe('acp');
    expect(opencode?.name).toBe('OpenCode');
    expect(opencode?.models).toEqual([{ id: 'default', name: 'OpenCode default', default: true }]);
    expect(opencode?.capabilities).toEqual({
      approvals: true,
      hooks: true,
      checkpoint: false,
      images: false,
      planMode: true,
      resume: true,
    });

    // OpenCode is installed on this machine; elsewhere the descriptor still loads,
    // it is just not available, and the test says which of the two it saw.
    if (opencode?.available !== true) {
      console.log('opencode is not installed here, the executable assertion is skipped');
      return;
    }
    expect(opencode.executable?.toLowerCase()).toEndWith(process.platform === 'win32' ? 'opencode.exe' : 'opencode');
  });

  test('the opencode-v2 profile launches acp bare, isolates the state home and signs in without the background service', () => {
    const descriptor = harness.core.providers.require('opencode-v2');
    expect(descriptor.auth).toEqual({ kind: 'oauth-cli', sqlite: { file: 'opencode/opencode.db', tables: ['credential', 'account', 'control_account'] }, optional: true });
    expect(descriptor.login).toEqual({ command: ['opencode2', 'auth', 'login', '--standalone'], terminal: true });
    for (const os of ['windows', 'linux', 'macos'] as const) {
      const profile = descriptor.profiles[os];
      for (const [variable, directory] of Object.entries({ XDG_DATA_HOME: '.local/share', XDG_CONFIG_HOME: '.config', XDG_STATE_HOME: '.local/state', XDG_CACHE_HOME: '.cache' })) {
        expect(profile?.env?.[variable]).toBe(`${homePath()}/${directory}/opencode-v2`);
      }
      // Version 2 refuses `--port`, which version 1's line carries.
      expect(profile?.launch?.args).toEqual(['acp']);
      expect(profile?.isolation).toEqual({ XDG_DATA_HOME: '{isolationDir}', XDG_CONFIG_HOME: '{isolationDir}', XDG_STATE_HOME: '{isolationDir}/state' });
      // A copy no installer owns gets the program of its platform's npm package.
      const platform = { windows: 'windows', linux: 'linux', macos: 'darwin' }[os];
      const binary = os === 'windows' ? 'opencode.exe' : 'opencode';
      expect(profile?.update).toEqual({ args: ['upgrade'], latestNpm: '@opencode/cli', standalone: { npm: `@opencode/cli-${platform}-{arch}`, path: `package/bin/${binary}` } });
      // Delegation goes through Boite: OpenCode 2's own subagent tool is denied, in its own permission syntax.
      expect(JSON.parse(profile?.env?.['OPENCODE_CONFIG_CONTENT'] ?? '{}')).toEqual({ permissions: [{ action: 'subagent', resource: '*', effect: 'deny' }] });
      // The name both versions install under counts only at major 2 here, and only at major 1 for OpenCode 1.
      expect(profile?.executable.filter((candidate) => candidate.kind === 'path' && candidate.value === 'opencode').map((candidate) => candidate.major)).toEqual([2]);
      const first = harness.core.providers.require('opencode').profiles[os];
      expect(first?.executable.filter((candidate) => candidate.kind === 'path' && candidate.value === 'opencode').map((candidate) => candidate.major)).toEqual([1]);
    }
    expect(harness.core.accounts.defaultLocation(descriptor)).toBe(descriptor.profiles[currentOs()]?.env?.['XDG_DATA_HOME'] ?? null);
  });

  test('the opencode profile carries the acp launch arguments and the xdg isolation', async () => {
    const descriptor = harness.core.providers.require('opencode');
    const profile = descriptor.profiles[currentOs()];
    expect(profile?.launch?.args).toEqual(['acp', '--port', '0']);
    expect(profile?.isolation).toEqual({ XDG_DATA_HOME: '{isolationDir}', XDG_CONFIG_HOME: '{isolationDir}' });
    expect(descriptor.auth).toEqual({ kind: 'oauth-cli', session: ['opencode/auth.json'], optional: true });
    expect(descriptor.login?.command).toEqual(['opencode', 'auth', 'login']);
  });

  test('the windows npm copy is looked for under every global npm root, the default %APPDATA% one included', () => {
    const windows = harness.core.providers.require('opencode').profiles.windows;
    // Boite's own release is named first, the npm copy right behind it.
    const candidate = windows?.executable[1];
    expect(candidate?.kind).toBe('file');
    expect(candidate?.value).toStartWith('{npmRoot}');
    if (process.platform === 'win32') {
      expect(globalRoots(null)).toContain(join(process.env['APPDATA'] ?? '', 'npm', 'node_modules'));
    }
    expect(candidate?.value).toContain(`opencode-ai${sep}bin`);
    expect(candidate?.value.toLowerCase()).toEndWith('opencode.exe');
  });

  test('a windows claude installed by npm is found under the npm root, after the managed and native copies', () => {
    // npm leaves only a `.cmd` and a `.ps1` shim on PATH, which Bun cannot start; the real exe sits in the package.
    const executable = harness.core.providers.require('claude').profiles.windows?.executable ?? [];
    expect(executable.map((candidate) => candidate.kind)).toEqual(['file', 'file', 'file', 'path']);
    expect(executable[0]?.value).toContain(join('agents', 'claude'));
    expect(executable[2]?.value).toStartWith('{npmRoot}');
    expect(executable[2]?.value).toContain(join('@anthropic-ai', 'claude-code', 'bin'));
    expect(executable[2]?.value.toLowerCase()).toEndWith('claude.exe');
    expect(executable[3]).toEqual({ kind: 'path', value: 'claude' });
  });

  test('the shipped antigravity descriptor carries its release, its environment and its acp login', async () => {
    const client = await harness.connect();
    const { loaded, rejected } = await client.call('providers.list', {});
    expect(rejected).toEqual([]);

    const antigravity = loaded.find((provider) => provider.id === 'antigravity');
    expect(antigravity?.source).toBe('shipped');
    expect(antigravity?.protocol).toBe('acp');
    expect(antigravity?.name).toBe('Antigravity');
    // `default` is Boite's own spelling for "the agent keeps its own model": the
    // real list comes from the agent, through the probe.
    expect(antigravity?.models).toEqual([{ id: 'default', name: 'Antigravity default', default: true }]);
    // Unsupported native architectures must show a reason instead of offering
    // an archive that cannot run on this machine.
    const requiredArch = currentOs() === 'macos' ? 'arm64' : 'x64';
    if (process.arch === requiredArch) {
      expect(antigravity?.install?.state).toBe('absent');
    } else {
      expect(antigravity?.install).toEqual({ state: 'failed', version: 'agy_acp_server_1.5.2',
        message: `antigravity requires ${requiredArch}; this machine is ${process.arch}` });
    }
    expect(antigravity?.install?.version).toBe('agy_acp_server_1.5.2');
    expect(antigravity?.available).toBe(false);

    const descriptor = harness.core.providers.require('antigravity');
    expect(descriptor.auth).toEqual({ kind: 'oauth-cli', session: ['antigravity-acp/acp_token.json'] });
    // The login is an ACP call, not a command: `authenticate` with this method.
    expect(descriptor.login).toEqual({ acp: { methodId: 'oauth-personal' } });
    // T3 Code never uses the user's own IDE login, and neither does Boite.
    expect(descriptor.isolation).toEqual({ alwaysIsolated: true });
    expect(descriptor.seedFiles).toEqual({ 'antigravity-acp/settings.json': '{"auth":{"type":"oauth-personal"}}' });
    expect(descriptor.quirks).toEqual(['antigravity']);

    const windows = descriptor.profiles['windows'];
    expect(windows?.install?.url).toContain('dl.google.com');
    expect(windows?.install?.sha256).toHaveLength(64);
    expect(windows?.install?.archiveBytes).toBe(105407645);
    expect(windows?.install?.files.map((file) => file.path)).toEqual([
      'agy_acp_server.exe',
      'localharness_external.exe',
    ]);
    expect(windows?.isolation).toEqual({ GEMINI_HOME: '{isolationDir}' });

    const profile = descriptor.profiles[currentOs()];
    // Every process of this provider carries these, the default account's too.
    const env = profile?.env ?? {};
    expect(env['AGY_ACP_FORCE_FILE_STORAGE']).toBe('1');
    expect(env['PYTHONUNBUFFERED']).toBe('1');
    expect(env['ELECTRON_RUN_AS_NODE']).toBe('1');
    // Both are load-time tokens, so they are real paths by the time a spawn reads them.
    expect(env['ANTIGRAVITY_HARNESS_PATH']).toContain('localharness_external');
    expect(env['ANTIGRAVITY_HARNESS_PATH']).not.toContain('{agentsDir}');
    expect(env['BROWSER']).not.toContain('{browserNoop}');
    // Windows names cmd.exe itself: a `.cmd` file split the sign-in link at its `&`.
    expect(env['BROWSER']).toContain(process.platform === 'win32' ? "\\System32\\cmd.exe' /d /c exit 0" : 'browser-noop.sh');
    // A variable the user set for their own Gemini or Cloud login cannot redirect this agent.
    expect(profile?.unsetEnv).toContain('GEMINI_API_KEY');
    expect(profile?.unsetEnv).toContain('GOOGLE_APPLICATION_CREDENTIALS');
    expect(profile?.unsetEnv).toContain('GEMINI_HOME');

    const executable = profile?.executable[0];
    expect(executable?.kind).toBe('file');
    // `{agentsDir}` resolves under the data directory, so nothing outside it is ever launched.
    expect(executable?.value.startsWith(join(harness.dataDir, 'agents', 'antigravity'))).toBe(true);
    if (process.platform === 'linux') {
      expect(profile?.launch?.args).toEqual(['--uid=']);
    } else {
      expect(profile?.launch?.args).toEqual([]);
    }
  });

  test('the shipped codex descriptor loads and is launched as the app-server', async () => {
    const client = await harness.connect();
    const { loaded, rejected } = await client.call('providers.list', {});
    expect(rejected).toEqual([]);

    const codex = loaded.find((provider) => provider.id === 'codex');
    expect(codex?.source).toBe('shipped');
    expect(codex?.protocol).toBe('codex-appserver');
    expect(codex?.name).toBe('Codex');
    // One model, "the agent keeps its own"; the rest comes from `model/list`.
    expect(codex?.models).toEqual([{ id: 'default', name: 'Codex default', default: true }]);
    expect(codex?.capabilities).toEqual({
      approvals: true,
      hooks: true,
      checkpoint: false,
      images: true,
      planMode: true,
      resume: true,
      toolSearch: true,
    });

    const descriptor = harness.core.providers.require('codex');
    // `CODEX_HOME` is the whole home Codex works from, `auth.json` right under it.
    expect(descriptor.auth).toEqual({ kind: 'oauth-cli', session: ['auth.json'] });
    // The device-code login prints a link and a code instead of opening a browser.
    expect(descriptor.login?.command).toEqual(['codex', 'login', '--device-auth']);

    const profile = descriptor.profiles[currentOs()];
    expect(profile?.launch?.args).toEqual(['app-server']);
    expect(profile?.isolation).toEqual({ CODEX_HOME: '{isolationDir}' });

    if (process.platform !== 'win32') {
      // A Mac has Boite's own release too, named before the one of the person.
      const own = join(harness.dataDir, 'agents', 'codex', 'current', 'bin', 'codex');
      const installed = process.platform === 'darwin' ? [{ kind: 'file' as const, value: own }] : [];
      expect(profile?.executable).toEqual([...installed, { kind: 'path', value: 'codex' }]);
      return;
    }
    // Boite's own release is named first. npm installs a `.cmd` shim Bun cannot
    // spawn, so the real vendored exe is named next, under whichever global npm
    // root holds the package.
    const candidate = profile?.executable[1];
    expect(candidate?.kind).toBe('file');
    expect(candidate?.value).toStartWith('{npmRoot}');
    expect(candidate?.value.toLowerCase()).toEndWith('codex.exe');
    expect(profile?.executable.at(-1)).toEqual({ kind: 'path', value: 'codex' });
    expect(profile?.close?.processes).toEqual(['codex.exe', 'codex-x86_64-pc-windows-msvc.exe']);

    if (codex?.available !== true) {
      console.log('codex is not installed here, the executable assertion is skipped');
      return;
    }
    expect(codex.executable?.toLowerCase()).toEndWith('codex.exe');
  });

  test('the shipped muse descriptor loads and is launched as a session host', async () => {
    const client = await harness.connect();
    const { loaded, rejected } = await client.call('providers.list', {});
    expect(rejected).toEqual([]);

    const muse = loaded.find((provider) => provider.id === 'muse');
    expect(muse?.source).toBe('shipped');
    expect(muse?.protocol).toBe('muse');
    expect(muse?.name).toBe('Muse Code');
    expect(muse?.models).toEqual([{ id: 'default', name: 'Muse default', default: true }]);
    expect(muse?.capabilities.planMode).toBe(true);

    const descriptor = harness.core.providers.require('muse');
    // The three XDG homes are Muse's whole state, its login under `muse/`.
    expect(descriptor.auth).toEqual({ kind: 'oauth-cli', session: ['muse/auth.json'] });
    expect(descriptor.login?.command).toEqual(['muse', 'login']);
    const profile = descriptor.profiles[currentOs()];
    expect(profile?.launch?.args).toEqual(['serve', '--trust-workspace']);
    expect(Object.keys(profile?.isolation ?? {})).toEqual(['XDG_CONFIG_HOME', 'XDG_DATA_HOME', 'XDG_STATE_HOME']);
    // Boite pins the version it installs, and an API key never overrides the account.
    expect(profile?.env).toEqual({ MUSE_NO_AUTO_UPDATE: '1' });
    expect(profile?.unsetEnv).toEqual(['META_API_KEY']);

    if (process.platform !== 'win32') return;
    expect(profile?.install?.url).toContain('muse-x86-windows.exe');
    expect(profile?.install?.sha256).toHaveLength(64);
    expect(profile?.install?.files.map((file) => file.path)).toEqual(['muse.exe']);
    // Boite's own download first, then the official installer's launcher, which
    // the driver swaps for the versioned binary beside it.
    expect(profile?.executable[1]?.value.toLowerCase().replaceAll('\\', '/')).toEndWith(
      '/appdata/local/programs/muse/muse.cmd',
    );
  });

  test('the shipped pi descriptor loads and finds the npm package wherever it was installed', async () => {
    const client = await harness.connect();
    const { loaded, rejected } = await client.call('providers.list', {});
    expect(rejected).toEqual([]);

    const pi = loaded.find((provider) => provider.id === 'pi');
    expect(pi?.source).toBe('shipped');
    expect(pi?.protocol).toBe('pi');
    expect(pi?.name).toBe('pi');
    expect(pi?.models).toEqual([{ id: 'default', name: 'pi default', default: true }]);
    // pi has no approval gate in rpc mode, so the descriptor says so.
    expect(pi?.capabilities.approvals).toBe(false);

    const descriptor = harness.core.providers.require('pi');
    // One variable moves pi's whole config directory, `auth.json` included.
    expect(descriptor.auth).toEqual({ kind: 'oauth-cli', session: ['auth.json'] });
    // The provider picker is a slash command inside pi's interactive UI.
    expect(descriptor.login).toEqual({ command: ['pi', '--no-session'], terminal: true });
    expect(pi?.login).toEqual({ kind: 'terminal' });

    const profile = descriptor.profiles[currentOs()];
    expect(profile?.isolation).toEqual({ PI_CODING_AGENT_DIR: '{isolationDir}' });
    expect(profile?.launch?.args).toEqual(['--mode', 'rpc']);
    // npm installs a `.ps1` and a `.cmd` shim Bun cannot spawn, so the package
    // is named rather than a shim, under both scopes pi has shipped from.
    const packages = profile?.executable.filter((candidate) => candidate.kind === 'npm').map((candidate) => candidate.value);
    expect(packages).toEqual(['@earendil-works/pi-coding-agent#pi', '@mariozechner/pi-coding-agent#pi']);
    if (process.platform === 'win32') expect(profile?.executable.some((candidate) => candidate.kind === 'path')).toBe(false);

    if (pi?.available !== true) {
      console.log('pi is not installed here, the executable assertion is skipped');
      return;
    }
    // The summary shows the script a person recognises, not the Node running it.
    expect(pi.executable).toMatch(/pi-coding-agent/);
  });

  test('an npm candidate is refused on a protocol that cannot take a script argument', async () => {
    const body = validDescriptor();
    body.protocol = 'codex-appserver';
    (body.profiles as Record<string, { executable: unknown }>)['windows']!.executable = [{ kind: 'npm', value: '@scope/tool#tool' }];
    writeUserDescriptor('npm-codex.json', body);
    const client = await harness.connect();
    const { rejected } = await client.call('providers.reload', {});
    expect(rejected).toHaveLength(1);
    expect(rejected[0]?.field).toBe('profiles.windows.executable[0].kind');
    expect(rejected[0]?.message).toContain('pi, dsh or acp');
  });

  test('an npm candidate that is not a package name is refused', async () => {
    const body = validDescriptor();
    (body.profiles as Record<string, { executable: unknown }>)['linux']!.executable = [{ kind: 'npm', value: '../../escape' }];
    writeUserDescriptor('npm-bad.json', body);
    const client = await harness.connect();
    const { rejected } = await client.call('providers.reload', {});
    expect(rejected).toHaveLength(1);
    expect(rejected[0]?.field).toBe('profiles.linux.executable[0].value');
  });

  test('native providers ship no named model catalog and echo retains its static effort scale', async () => {
    const client = await harness.connect();
    const { loaded } = await client.call('providers.list', {});
    // DeepSeek Harness names the one choice it offers before the gateway's list is read.
    for (const provider of loaded.filter(provider => provider.protocol !== 'echo' && provider.protocol !== 'dsh')) {
      expect(provider.models.every(model => model.id === 'default')).toBe(true);
    }
    expect(loaded.find(provider => provider.id === 'dsh')?.models.map(model => model.id)).toEqual([DSH_GATEWAY_ROUTE]);

    const echo = loaded.find((provider) => provider.id === 'echo')?.models[0];
    expect(echo?.effort).toEqual({
      levels: [
        { id: 'low', label: 'Low' },
        { id: 'high', label: 'High' },
      ],
      default: 'high',
    });
  });

  test('an empty static catalog is refused, while native descriptors can discover theirs', async () => {
    const client = await harness.connect();
    writeUserDescriptor('empty.json', { ...validDescriptor(), protocol: 'echo', models: [] });
    const refused = await client.call('providers.reload', {});
    expect(refused.rejected.map((entry) => entry.field)).toEqual(['models']);
    writeUserDescriptor('empty.json', { ...validDescriptor(), protocol: 'acp', models: [] });
    const native = await client.call('providers.reload', {});
    expect(native.rejected).toEqual([]);
    expect(native.loaded.find((provider) => provider.id === 'mine')?.models).toEqual([]);
  });

  test('a user descriptor with a well formed effort scale loads', async () => {
    const models = [
      {
        id: 'mine-1',
        name: 'Mine 1',
        default: true,
        effort: {
          levels: [
            { id: 'low', label: 'Low' },
            { id: 'high', label: 'High', description: 'The slow one' },
          ],
          default: 'low',
        },
      },
    ];
    writeUserDescriptor('effort-ok.json', { ...validDescriptor(), models });
    const client = await harness.connect();
    const { loaded, rejected } = await client.call('providers.reload', {});
    expect(rejected).toEqual([]);
    expect(loaded.find((provider) => provider.id === 'mine')?.models[0]?.effort).toEqual(models[0]!.effort);
  });

  test('an empty effort level list is refused', async () => {
    const model = { id: 'mine-1', name: 'Mine 1', default: true, effort: { levels: [], default: 'low' } };
    writeUserDescriptor('effort-empty.json', { ...validDescriptor(), models: [model] });
    const client = await harness.connect();
    const { rejected } = await client.call('providers.reload', {});
    expect(rejected).toHaveLength(1);
    expect(rejected[0]?.field).toBe('models[0].effort.levels');
    expect(rejected[0]?.expected).toBe('at least one level');
  });

  test('two effort levels with the same id are refused', async () => {
    const model = {
      id: 'mine-1',
      name: 'Mine 1',
      default: true,
      effort: {
        levels: [
          { id: 'low', label: 'Low' },
          { id: 'low', label: 'Low again' },
        ],
        default: 'low',
      },
    };
    writeUserDescriptor('effort-dup.json', { ...validDescriptor(), models: [model] });
    const client = await harness.connect();
    const { rejected } = await client.call('providers.reload', {});
    expect(rejected).toHaveLength(1);
    expect(rejected[0]?.field).toBe('models[0].effort.levels[1].id');
    expect(rejected[0]?.message).toContain('twice');
  });

  test('an effort level with an empty label is refused', async () => {
    const model = { id: 'mine-1', name: 'Mine 1', default: true, effort: { levels: [{ id: 'low', label: '' }], default: 'low' } };
    writeUserDescriptor('effort-label.json', { ...validDescriptor(), models: [model] });
    const client = await harness.connect();
    const { rejected } = await client.call('providers.reload', {});
    expect(rejected).toHaveLength(1);
    expect(rejected[0]?.field).toBe('models[0].effort.levels[0].label');
    expect(rejected[0]?.expected).toBe('a non-empty string');
  });

  test('an effort default that names no level is refused with the level ids', async () => {
    const model = {
      id: 'mine-1',
      name: 'Mine 1',
      default: true,
      effort: { levels: [{ id: 'low', label: 'Low' }], default: 'turbo' },
    };
    writeUserDescriptor('effort-default.json', { ...validDescriptor(), models: [model] });
    const client = await harness.connect();
    const { rejected } = await client.call('providers.reload', {});
    expect(rejected).toHaveLength(1);
    expect(rejected[0]?.field).toBe('models[0].effort.default');
    expect(rejected[0]?.expected).toBe('one of: low');
    expect(rejected[0]?.message).toContain('turbo');
  });

  test('an unknown field inside an effort level is refused with its name', async () => {
    const model = {
      id: 'mine-1',
      name: 'Mine 1',
      default: true,
      effort: { levels: [{ id: 'low', label: 'Low', colour: 'green' }], default: 'low' },
    };
    writeUserDescriptor('effort-field.json', { ...validDescriptor(), models: [model] });
    const client = await harness.connect();
    const { rejected } = await client.call('providers.reload', {});
    expect(rejected).toHaveLength(1);
    expect(rejected[0]?.field).toBe('models[0].effort.levels[0].colour');
  });

  test('an unknown field is refused with its name', async () => {
    writeUserDescriptor('bad-field.json', { ...validDescriptor(), mysteryField: 'nope' });
    const client = await harness.connect();
    const { rejected } = await client.call('providers.reload', {});
    expect(rejected).toHaveLength(1);
    expect(rejected[0]?.field).toBe('mysteryField');
    expect(rejected[0]?.message).toContain('mysteryField');
  });

  test('a root with a .. segment is refused', async () => {
    writeUserDescriptor('bad-root.json', { ...validDescriptor(), roots: ['{isolationDir}/../elsewhere'] });
    const client = await harness.connect();
    const { rejected } = await client.call('providers.reload', {});
    expect(rejected).toHaveLength(1);
    expect(rejected[0]?.field).toBe('roots[0]');
    expect(rejected[0]?.expected).toContain('..');
  });

  test('a user file cannot take a shipped id', async () => {
    writeUserDescriptor('steal.json', { ...validDescriptor(), id: 'claude' });
    const client = await harness.connect();
    const { loaded, rejected } = await client.call('providers.reload', {});
    expect(rejected).toHaveLength(1);
    expect(rejected[0]?.field).toBe('id');
    const claude = loaded.find((provider) => provider.id === 'claude');
    expect(claude?.source).toBe('shipped');
  });

  test('a refused descriptor is reported with file, field and expected', async () => {
    const file = writeUserDescriptor('dry-bad.json', { ...validDescriptor(), protocol: 'smoke-signals' });
    const client = await harness.connect();
    const { rejected } = await client.call('providers.reload', {});
    expect(rejected).toHaveLength(1);
    expect(rejected[0]?.file).toBe(file);
    expect(rejected[0]?.field).toBe('protocol');
    expect(rejected[0]?.expected).toContain('claude-sdk');
  });
});
