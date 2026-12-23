import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, test } from 'bun:test';
import type { HarnessUpdate } from '@boite/contracts';
import { DEFAULT_DELEGATION_CONFIG } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { Core } from '../src/core.ts';
import { newToken } from '../src/ids.ts';
import { npmInstallOf } from '../src/providers/npm.ts';
import { profileFor, resolveCommand, resolveLaunch } from '../src/providers/resolve.ts';
import { AptPackages } from '../src/providers/termux.ts';
import { inside, readVersion } from '../src/providers/updates.ts';
import { readSavedCatalog, saveCatalog } from '../src/providers/saved-catalogs.ts';
import { compareVersions } from '../src/providers/install-latest.ts';
import { forgetVersions, versionsSettled } from '../src/providers/versions.ts';
import type { ServerUpdatePlatform } from '../src/server-update/types.ts';
import { HANDOFF_SHUTDOWN_PATH, startServer } from '../src/server.ts';
import { HANDOFF } from '../src/threads/handoff.ts';
import { holdAccountTurns, echoThread, removeDir, startTestCore, waitFor } from './harness.ts';
import type { TestCore } from './harness.ts';
import { thrown } from './settle.ts';

const FAKE = fileURLToPath(new URL('./fixtures/update-agent.ts', import.meta.url));

let harness: TestCore | null = null;
const HANDOFF_DEFAULTS = { ...HANDOFF };

afterEach(async () => {
  Object.assign(HANDOFF, HANDOFF_DEFAULTS);
  await harness?.stop();
  harness = null;
});

interface Program { kind: 'path' | 'file'; value: string; major?: number }

/** A user descriptor whose updater is the fixture, reading its newest version the way `source` says. */
function writeDescriptor(
  dataDir: string,
  source: 'command' | 'npm' | 'none',
  updater: string,
  updateEnv?: Record<string, string>,
  program: Program | Program[] = { kind: 'path', value: 'bun' },
): string {
  const dir = join(dataDir, 'providers');
  mkdirSync(dir, { recursive: true });
  const state = join(dataDir, 'fake-version.txt');
  writeFileSync(state, '1.0.0');
  const profile = {
    detect: {},
    executable: [program].flat().map((candidate) => ({ ...candidate, ...(updateEnv === undefined ? {} : { updateEnv }) })),
    update: {
      versionArgs: [FAKE, state, '--version'],
      ...(source === 'command' ? { latestArgs: [FAKE, state, 'check'] } : source === 'npm' ? { latestNpm: '@boite-test/fake-agent' } : {}),
      args: [FAKE, state, updater],
    },
    isolation: {},
  };
  writeFileSync(
    join(dir, 'update-fake.json'),
    JSON.stringify({
      id: 'update-fake',
      schemaVersion: 1,
      name: 'Fake updating agent',
      shortName: 'UpFake',
      // Turns run on the deterministic echo driver; the updater is the fixture's own.
      protocol: 'echo',
      roots: ['{isolationDir}'],
      profiles: { windows: profile, linux: profile, macos: profile },
      auth: { kind: 'none' },
      models: [{ id: 'default', name: 'Agent default', default: true }],
      capabilities: { approvals: true, hooks: false, checkpoint: false, images: false, planMode: false, resume: true },
    }),
    'utf8',
  );
  return state;
}

/**
 * A global npm install of the fixture under `<dataDir>/npm`, the Unix layout:
 * the package in `lib/node_modules/@boite-test/fake-agent`, its link in `bin`.
 * Returns the link, the program PATH would find, and the directories as the
 * core reads them: through their links, `/private/var` for macOS's `/var`.
 */
function npmLayout(dataDir: string): { prefix: string; scope: string; link: string } {
  const prefix = join(dataDir, 'npm');
  const scope = join(prefix, 'lib', 'node_modules', '@boite-test');
  const bin = join(scope, 'fake-agent', 'bin');
  mkdirSync(bin, { recursive: true });
  mkdirSync(join(prefix, 'bin'), { recursive: true });
  const script = join(bin, 'agent');
  writeFileSync(script, `#!/bin/sh\nexec '${process.execPath}' "$@"\n`);
  chmodSync(script, 0o755);
  const link = join(prefix, 'bin', 'fake-agent');
  symlinkSync(script, link);
  return { prefix: realpathSync(prefix), scope: realpathSync(scope), link };
}

/** Unix permissions decide the writability tests; root writes through them. */
const unixUser = process.platform !== 'win32' && process.getuid?.() !== 0;

/**
 * Termux's layout under `<dataDir>/termux/usr`: the fixture installed by the
 * package `fake-agent`, as dpkg lists it, and an apt whose repository holds
 * 1.4.0. Each apt run is written to `log`; `apt-get install` installs 1.4.0.
 */
function termuxLayout(dataDir: string): { program: string; log: string; offline: string } {
  const prefix = join(dataDir, 'termux', 'usr');
  const bin = join(prefix, 'bin');
  const info = join(prefix, 'var', 'lib', 'dpkg', 'info');
  mkdirSync(bin, { recursive: true });
  mkdirSync(info, { recursive: true });
  const log = join(dataDir, 'apt.log');
  const state = join(dataDir, 'fake-version.txt');
  const offline = join(dataDir, 'offline');
  const script = (name: string, body: string): string => {
    const path = join(bin, name);
    writeFileSync(path, `#!/bin/sh\n${body}\n`);
    chmodSync(path, 0o755);
    return path;
  };
  const program = script('fake-agent', `exec '${process.execPath}' "$@"`);
  // Offline, apt-get update warns, keeps the old index and still exits with zero.
  script('apt-get', [
    `if [ "$1" = install ]; then echo "apt-get $* $DEBIAN_FRONTEND" >> '${log}'; printf 1.4.0 > '${state}'; exit 0; fi`,
    `echo "apt-get $*" >> '${log}'`,
    `if [ -e '${offline}' ]; then echo "W: Failed to fetch https://packages-cf.termux.dev/apt/termux-main/dists/stable/InRelease  Something wicked happened resolving 'packages-cf.termux.dev:https' (7 - No address associated with hostname)" >&2; echo 'W: Some index files failed to download. They have been ignored, or old ones used instead.' >&2; fi`,
  ].join('\n'));
  script('apt-cache', `echo "apt-cache $*" >> '${log}'\nprintf 'fake-agent:\\n  Installed: 1.0.0\\n  Candidate: 1:1.4.0-2\\n  Version table:\\n'`);
  writeFileSync(join(info, 'other.list'), `/.\n${prefix}\n${bin}\n${join(bin, 'other')}\n`);
  writeFileSync(join(info, 'fake-agent.list'), `/.\n${prefix}\n${bin}\n${realpathSync(program)}\n`);
  return { program, log, offline };
}

async function start(
  source: 'command' | 'npm' | 'none',
  updater = 'update',
  updateEnv?: Record<string, string>,
  program?: (dataDir: string) => Program | Program[],
  coreOptions?: Parameters<typeof startTestCore>[0],
): Promise<{ client: CoreClient; state: string }> {
  harness = await startTestCore(coreOptions);
  // Only the fixture: a check must never run the agents of the machine the tests run on.
  harness.core.updates.only = new Set(['update-fake']);
  harness.core.updates.npmLatest = async (name) => {
    expect(name).toBe('@boite-test/fake-agent');
    return '1.1.0';
  };
  const state = writeDescriptor(harness.dataDir, source, updater, updateEnv, program?.(harness.dataDir));
  const client = await harness.connect();
  const loaded = await client.call('providers.reload', {});
  expect(loaded.rejected).toEqual([]);
  return { client, state };
}

/** Resolves when a tool card of that thread starts running, whether or not a client watches the thread. */
function toolRunning(threadId: string): Promise<void> {
  return new Promise((resolve) => {
    const off = harness!.core.bus.onAny((name, payload) => {
      const event = payload as { threadId?: string; part?: { type: string; status?: string } };
      if (name !== 'message.part' || event.threadId !== threadId || event.part?.type !== 'tool' || event.part.status !== 'running') return;
      off();
      resolve();
    });
  });
}

/** Stops the harness core the way `main` does after a handoff, then runs the next core on the same data directory. */
async function restarted(run: (next: Core) => Promise<void>, beforeListen?: (next: Core) => void, between?: (dataDir: string) => void): Promise<void> {
  const h = harness!;
  harness = null;
  await h.core.drain();
  await h.server.stop();
  await h.core.close();
  between?.(h.dataDir);
  const next = new Core({ dataDir: h.dataDir, token: h.token });
  next.updates.only = new Set(['update-fake']);
  beforeListen?.(next);
  const server = startServer({ core: next, host: '127.0.0.1', port: 0 });
  try { await run(next); }
  finally {
    await server.stop();
    await next.close();
    delete process.env['BOITE_DATA_DIR'];
    await removeDir(h.dataDir);
  }
}

function only(list: HarnessUpdate[]): HarnessUpdate {
  expect(list.map((update) => update.providerId)).toEqual(['update-fake']);
  return list[0]!;
}

describe('harness updates', () => {
  test('versions compare by their numbers, a pre-release older than its release', () => {
    expect(compareVersions('1.10.0', '1.9.9')).toBe(1);
    expect(compareVersions('2.1.278', '2.1.278')).toBe(0);
    expect(compareVersions('1.0.0-beta.1', '1.0.0')).toBe(-1);
    expect(compareVersions('0.85.1', '0.86.1')).toBe(-1);
    expect(compareVersions('1.0.0-beta.10', '1.0.0-beta.2')).toBe(1);
    expect(readVersion('codex-cli 0.155.1')).toBe('0.155.1');
    expect(readVersion('grok 1.0.34 (3736acbc8658) [stable]')).toBe('1.0.34');
    expect(readVersion('nothing here')).toBeNull();
    expect(inside(join('a', 'codex'), join('a', 'codex', 'bin', 'agent'))).toBe(true);
    expect(inside(join('a', 'codex'), join('a', 'codex-other', 'agent'))).toBe(false);
  });

  test.skipIf(process.platform === 'win32')('a global npm install is found through its link, scoped or not', () => {
    const dir = mkdtempSync(join(tmpdir(), 'boite-npm-'));
    try {
      const { prefix, link } = npmLayout(dir);
      expect(npmInstallOf(link)).toEqual({ prefix, packageDir: join(prefix, 'lib', 'node_modules', '@boite-test', 'fake-agent'), name: '@boite-test/fake-agent' });
      expect(npmInstallOf('/usr/lib/node_modules/opencode-ai/bin/opencode.exe')).toEqual({ prefix: '/usr', packageDir: '/usr/lib/node_modules/opencode-ai', name: 'opencode-ai' });
      // pnpm and Bun keep their globals elsewhere, and a native install is no npm install.
      expect(npmInstallOf('/home/u/.bun/install/global/node_modules/x/bin/x')).toBeNull();
      expect(npmInstallOf('/home/u/.local/share/claude/versions/2.1.285')).toBeNull();
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test.skipIf(process.platform !== 'win32')('a Windows npm install is known by its shim in the prefix, a bare node_modules is not', () => {
    const dir = mkdtempSync(join(tmpdir(), 'boite-npm-'));
    try {
      const prefix = join(realpathSync(dir), 'npm');
      const packageDir = join(prefix, 'node_modules', '@boite-test', 'fake-agent');
      const program = join(packageDir, 'bin', 'fake-agent.exe');
      mkdirSync(dirname(program), { recursive: true });
      writeFileSync(program, '');
      writeFileSync(join(packageDir, 'package.json'), JSON.stringify({ name: '@boite-test/fake-agent', bin: { 'fake-agent': 'bin/fake-agent.exe' } }));
      // pnpm's global store has the same shape and keeps its shims elsewhere.
      expect(npmInstallOf(program)).toBeNull();
      writeFileSync(join(prefix, 'fake-agent.cmd'), '@echo off');
      expect(npmInstallOf(program)).toEqual({ prefix, packageDir, name: '@boite-test/fake-agent' });
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test.skipIf(process.platform === 'win32')('an npm install of the package the registry names is installed by npm at that version, not by the agent\'s updater', async () => {
    let layout!: ReturnType<typeof npmLayout>;
    // The agent's own updater fails, as `claude update` did when its five-second `npm view` ran out.
    const { client, state } = await start('npm', 'update-broken', undefined, (dataDir) => {
      layout = npmLayout(dataDir);
      return { kind: 'file', value: layout.link };
    });
    const calls = join(harness!.dataDir, 'npm-calls.txt');
    const cli = join(harness!.dataDir, 'npm-cli.js');
    writeFileSync(cli, [
      "const { appendFileSync, writeFileSync } = require('node:fs');",
      `appendFileSync(${JSON.stringify(calls)}, JSON.stringify({ args: process.argv.slice(2), prefix: process.env.npm_config_prefix }) + '\\n');`,
      `writeFileSync(${JSON.stringify(state)}, process.argv.at(-1).split('@').at(-1));`,
    ].join('\n'));
    harness!.core.updates.npmCli = () => ({ executable: process.execPath, script: cli });
    expect(only(await client.call('providers.updates', { refresh: true })).latest).toBe('1.1.0');
    const changed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.1.0', 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    await changed;
    const ran = readFileSync(calls, 'utf8').trim().split('\n').map((line) => JSON.parse(line) as { args: string[]; prefix: string });
    expect(ran).toEqual([{ args: ['install', '-g', '--allow-scripts=@boite-test/fake-agent', '@boite-test/fake-agent@1.1.0'], prefix: layout.prefix }]);
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  });

  test.skipIf(process.platform === 'win32')('an npm install cut by the time limit puts back the copy npm had moved aside', async () => {
    let layout!: ReturnType<typeof npmLayout>;
    const { client } = await start('npm', 'update', undefined, (dataDir) => {
      layout = npmLayout(dataDir);
      return { kind: 'file', value: layout.link };
    });
    const packageDir = join(layout.scope, 'fake-agent');
    writeFileSync(join(packageDir, 'package.json'), JSON.stringify({ name: '@boite-test/fake-agent', bin: { 'fake-agent': 'bin/agent' } }));
    const script = readFileSync(join(packageDir, 'bin', 'agent'), 'utf8');
    // npm as it stood when the limit cut OpenCode 2's install on 2026-11-13: the package and its link
    // parked under arborist's names, the new release unpacked with the stub its postinstall replaces.
    // npm leaves on SIGTERM, but a child of its group ignores it and still writes the stub until the SIGKILL.
    const cli = join(harness!.dataDir, 'npm-cli.js');
    writeFileSync(cli, [
      "const { chmodSync, mkdirSync, renameSync, symlinkSync, writeFileSync } = require('node:fs');",
      "const { createHash } = require('node:crypto');",
      "const { basename, dirname, join, resolve } = require('node:path');",
      "const park = (path) => resolve(dirname(path), '.' + basename(path) + '-' + createHash('sha1').update(path).digest('base64').replace(/[^a-zA-Z0-9]+/g, '').slice(0, 8));",
      "const prefix = process.env.npm_config_prefix;",
      "const pkg = join(prefix, 'lib', 'node_modules', '@boite-test', 'fake-agent');",
      "const link = join(prefix, 'bin', 'fake-agent');",
      'renameSync(pkg, park(pkg));',
      'renameSync(link, park(link));',
      "mkdirSync(join(pkg, 'bin'), { recursive: true });",
      "writeFileSync(join(pkg, 'bin', 'agent'), '#!/bin/sh\\necho \"postinstall script was not run\" >&2\\nexit 1\\n');",
      "chmodSync(join(pkg, 'bin', 'agent'), 0o755);",
      "symlinkSync(join(pkg, 'bin', 'agent'), link);",
      "const stub = join(pkg, 'bin', 'agent');",
      "const child = `process.on('SIGTERM', () => {}); setInterval(() => require('node:fs').writeFileSync(${JSON.stringify(stub)}, 'stub'), 20);`;",
      "require('node:child_process').spawn(process.execPath, ['-e', child], { stdio: 'ignore' });",
      'setInterval(() => {}, 1000);',
    ].join('\n'));
    harness!.core.updates.npmCli = () => ({ executable: process.execPath, script: cli });
    harness!.core.updates.updateTimeoutMs = 1000;
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', latest: '1.1.0' });

    const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    const update = only(await failed);
    expect(update.current).toBe('1.0.0');
    expect(update.message).toMatch(/did not answer `npm install -g @boite-test\/fake-agent@1\.1\.0` within 1 s; npm stopped halfway, and the copy that ran before was put back/);
    // The copy that ran before is back under its names, and nothing npm parked is left beside it.
    // Its child writes every 20 ms until the SIGKILL: a restore before that loses the script again.
    await Bun.sleep(300);
    expect(readFileSync(layout.link, 'utf8')).toBe(script);
    expect(readdirSync(layout.scope)).toEqual(['fake-agent']);
    expect(readdirSync(join(layout.prefix, 'bin'))).toEqual(['fake-agent']);
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', latest: '1.1.0', state: 'idle', pending: true });
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  });

  test.skipIf(process.platform === 'win32')('an npm release that installs without its program puts back the version that ran, and stops offering the broken one', async () => {
    let layout!: ReturnType<typeof npmLayout>;
    const { client, state } = await start('npm', 'update', undefined, (dataDir) => {
      layout = npmLayout(dataDir);
      return { kind: 'file', value: layout.link };
    });
    const program = join(layout.scope, 'fake-agent', 'bin', 'agent');
    const script = readFileSync(program, 'utf8');
    const calls = join(harness!.dataDir, 'npm-calls.txt');
    const cli = join(harness!.dataDir, 'npm-cli.js');
    // Codex 0.169.1 on 2026-11-17: npm exits with zero, but the release lacks the optional package
    // holding its Windows program, so nothing is left to start. Installing 1.0.0 again brings it back.
    writeFileSync(cli, [
      "const { appendFileSync, chmodSync, rmSync, writeFileSync } = require('node:fs');",
      `appendFileSync(${JSON.stringify(calls)}, process.argv.at(-1) + '\\n');`,
      "const version = process.argv.at(-1).split('@').at(-1);",
      // The copy put back prints another version than the one asked for: the row shows what it prints.
      `writeFileSync(${JSON.stringify(state)}, version === '1.0.5' ? '1.0.4' : version);`,
      // npm holds the new release a moment with the program gone, long enough for a check to run meanwhile.
      `if (version === '1.1.0') { rmSync(${JSON.stringify(program)}); Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 1500); }`,
      `else { writeFileSync(${JSON.stringify(program)}, ${JSON.stringify(script)}); chmodSync(${JSON.stringify(program)}, 0o755); }`,
    ].join('\n'));
    harness!.core.updates.npmCli = () => ({ executable: process.execPath, script: cli });
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', latest: '1.1.0', pending: true });
    // Something else updated the package since that reading: the version to put back is the one on disk.
    writeFileSync(join(layout.scope, 'fake-agent', 'package.json'), JSON.stringify({ name: '@boite-test/fake-agent', version: '1.0.5' }));
    writeFileSync(state, '1.0.5');

    const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 30000);
    await client.call('providers.update', { providerId: 'update-fake' });
    await waitFor(() => !existsSync(program));
    await client.call('providers.updates', { refresh: true });
    const update = only(await failed);
    expect(update).toMatchObject({ current: '1.0.4', latest: '1.1.0', skipped: '1.1.0', pending: false });
    expect(update.message).toMatch(/`npm install -g @boite-test\/fake-agent@1\.1\.0` left Fake updating agent unable to start .*; Boite put back 1\.0\.5, which reports 1\.0\.4; Boite skips 1\.1\.0/);
    expect(readFileSync(calls, 'utf8').trim().split('\n')).toEqual(['@boite-test/fake-agent@1.1.0', '@boite-test/fake-agent@1.0.5']);
    expect(readFileSync(layout.link, 'utf8')).toBe(script);
    // The agent starts again, and a check no longer offers the release that broke it.
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.4', latest: '1.1.0', state: 'idle', pending: false, skipped: '1.1.0' });
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  }, 60000);

  test.skipIf(process.platform === 'win32')('an npm release that moves its program within the package and starts is kept', async () => {
    let layout!: ReturnType<typeof npmLayout>;
    const { client, state } = await start('npm', 'update', undefined, (dataDir) => {
      layout = npmLayout(dataDir);
      return { kind: 'file', value: layout.link };
    });
    const program = join(layout.scope, 'fake-agent', 'bin', 'agent');
    const moved = join(layout.scope, 'fake-agent', 'dist', 'agent');
    const cli = join(harness!.dataDir, 'npm-cli.js');
    writeFileSync(cli, [
      "const { mkdirSync, renameSync, rmSync, symlinkSync, writeFileSync } = require('node:fs');",
      `mkdirSync(${JSON.stringify(dirname(moved))}); renameSync(${JSON.stringify(program)}, ${JSON.stringify(moved)});`,
      `rmSync(${JSON.stringify(layout.link)}); symlinkSync(${JSON.stringify(moved)}, ${JSON.stringify(layout.link)});`,
      `writeFileSync(${JSON.stringify(state)}, '1.1.0');`,
    ].join('\n'));
    harness!.core.updates.npmCli = () => ({ executable: process.execPath, script: cli });
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', latest: '1.1.0', pending: true });

    const done = client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.1.0', 30000);
    await client.call('providers.update', { providerId: 'update-fake' });
    expect(only(await done)).toMatchObject({ current: '1.1.0', skipped: null, pending: false });
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  }, 60000);

  test.skipIf(process.platform === 'win32')('an npm release that installs without its program stays skipped when the version before cannot be put back', async () => {
    let layout!: ReturnType<typeof npmLayout>;
    const { client } = await start('npm', 'update', undefined, (dataDir) => {
      layout = npmLayout(dataDir);
      return { kind: 'file', value: layout.link };
    });
    const program = join(layout.scope, 'fake-agent', 'bin', 'agent');
    const cli = join(harness!.dataDir, 'npm-cli.js');
    // The registry is gone by the time Boite puts 1.0.0 back.
    writeFileSync(cli, [
      "if (process.argv.at(-1).endsWith('@1.0.0')) { console.error('npm error code ETIMEDOUT'); process.exit(1); }",
      `require('node:fs').rmSync(${JSON.stringify(program)});`,
    ].join('\n'));
    harness!.core.updates.npmCli = () => ({ executable: process.execPath, script: cli });
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', latest: '1.1.0', pending: true });

    const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 30000);
    await client.call('providers.update', { providerId: 'update-fake' });
    const update = only(await failed);
    expect(update).toMatchObject({ current: null, skipped: '1.1.0', pending: false });
    expect(update.message).toMatch(/left Fake updating agent unable to start .*, and putting back 1\.0\.0 failed: .*ETIMEDOUT.*; Boite skips 1\.1\.0 until a newer release/);
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  }, 60000);

  test('an update whose updater ran drops the old release\'s lists before it checks the registry, even when that check fails', async () => {
    const { client, state } = await start('npm');
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', latest: '1.1.0', pending: true });
    let failCheck!: () => void;
    const checking = new Promise<void>(resolve => { failCheck = resolve; });
    let asked!: () => void;
    const askedRegistry = new Promise<void>(resolve => { asked = resolve; });
    harness!.core.updates.npmLatest = async () => { asked(); await checking; throw new Error('registry.npmjs.org is unreachable'); };
    const heard: string[] = [];
    client.on('providers.catalogsDropped', (event) => heard.push(event.providerIds.join(' ')));
    const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 30000);
    await client.call('providers.update', { providerId: 'update-fake' });
    await askedRegistry;
    // The new release is on disk while the registry answers: no look may take the old list meanwhile.
    expect(readFileSync(state, 'utf8')).not.toBe('1.0.0');
    await waitFor(() => heard.length > 0);
    expect(heard).toEqual(['update-fake']);
    failCheck();
    expect(only(await failed).message).toMatch(/unreachable/);
    expect(heard).toEqual(['update-fake']);
  });

  test('an agent that checks by itself is read, updated by its own updater, and traced', async () => {
    const { client, state } = await start('command');

    const before = only(await client.call('providers.updates', { refresh: true }));
    expect(before).toMatchObject({ route: 'self', current: '1.0.0', latest: '1.2.0', pending: true, state: 'idle', skipped: null });

    // A list saved under this program: the path stays the same across the update.
    const account = harness!.core.journal.listAccounts().find(entry => entry.providerId === 'update-fake')!;
    saveCatalog(harness!.core, 'update-fake', account.id, { models: [{ id: 'model-removed', name: 'Removed', default: true }], probedAt: Date.now() });
    expect(readSavedCatalog(harness!.core, 'update-fake', account.id)?.models.map(model => model.id)).toEqual(['model-removed']);
    const echo = harness!.core.journal.listAccounts().find(entry => entry.providerId === 'echo')!;
    saveCatalog(harness!.core, 'echo', echo.id, { models: [{ id: 'echo-kept', name: 'Kept', default: true }], probedAt: Date.now() });
    const heard: string[] = [];
    client.on('providers.updated', () => heard.push('updated'));
    client.on('providers.catalogsDropped', (event) => heard.push(`dropped ${event.providerIds.join(' ')}`));
    const changed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.2.0', 20000);
    const started = await client.call('providers.update', { providerId: 'update-fake' });
    expect(started.state).toBe('updating');
    expect(only(await changed)).toMatchObject({ current: '1.2.0', latest: '1.2.0', pending: false, message: null });
    expect(readFileSync(state, 'utf8')).toBe('1.2.0');
    // The update dropped the agent's model lists: every client drops them too, as
    // soon as the core does, so no look answers the old list while the new release is read.
    await waitFor(() => heard.includes('updated'));
    expect(heard).toEqual(['dropped update-fake', 'updated']);
    // The list the old release saved goes with the others: no look or model check takes it back while the new one is read.
    expect(readSavedCatalog(harness!.core, 'update-fake', account.id)).toBeNull();
    expect(readSavedCatalog(harness!.core, 'echo', echo.id)?.models.map(model => model.id)).toEqual(['echo-kept']);

    // Nothing newer is left, and the refusal says so.
    expect(await thrown(client.call('providers.update', { providerId: 'update-fake' }))).toThrow(/already on its newest known version/);

    // Every run of the agent went through the process registry.
    const trace = await client.call('trace.get', { threadId: 'update:update-fake' });
    expect(trace.length).toBeGreaterThanOrEqual(4);
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  });

  test('an agent that cannot name its newest version announces nothing and still runs its updater when asked', async () => {
    const { client, state } = await start('none');

    const before = only(await client.call('providers.updates', { refresh: true }));
    expect(before).toMatchObject({ route: 'self', current: '1.0.0', latest: null, pending: false, state: 'idle' });

    const changed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.2.0', 20000);
    expect((await client.call('providers.update', { providerId: 'update-fake' })).state).toBe('updating');
    // What the updater installed is its newest release until the next check reads again.
    expect(only(await changed)).toMatchObject({ current: '1.2.0', latest: '1.2.0', pending: false, message: null });
    expect(readFileSync(state, 'utf8')).toBe('1.2.0');
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.2.0', latest: null });
  });

  test.skipIf(process.platform === 'win32')('an updater that rewrites a program told apart by its major is read again, not reported gone', async () => {
    harness = await startTestCore();
    harness.core.updates.only = new Set(['gated-fake']);
    // A program that names its version and whose updater replaces its own file, as `opencode upgrade` does.
    const program = join(harness.dataDir, 'gated-agent');
    const script = (version: string): string => `#!/bin/sh\n# ${version} padded so the file changes size: ${'x'.repeat(version.length * 7)}\ncase "$1" in\n  --version) echo "gated-agent ${version}";;\n  update) cp "$0.next" "$0.tmp" && mv "$0.tmp" "$0"; echo "updated";;\nesac\n`;
    writeFileSync(program, script('1.0.0'));
    writeFileSync(`${program}.next`, script('1.12.0'));
    chmodSync(program, 0o755);
    chmodSync(`${program}.next`, 0o755);
    const profile = { detect: {}, executable: [{ kind: 'file', value: program, major: 1 }], update: { args: ['update'] }, isolation: {} };
    mkdirSync(join(harness.dataDir, 'providers'), { recursive: true });
    writeFileSync(join(harness.dataDir, 'providers', 'gated-fake.json'), JSON.stringify({
      id: 'gated-fake', schemaVersion: 1, name: 'Gated agent', shortName: 'Gated', protocol: 'acp', roots: ['{isolationDir}'],
      profiles: { linux: profile, macos: profile }, auth: { kind: 'none' },
      models: [{ id: 'default', name: 'Agent default', default: true }],
      capabilities: { approvals: true, hooks: false, checkpoint: false, images: false, planMode: false, resume: false },
    }));
    const client = await harness.connect();
    expect((await client.call('providers.reload', {})).loaded.find((provider) => provider.id === 'gated-fake')).toMatchObject({ available: true, executable: program });
    expect((await client.call('providers.updates', { refresh: true }))[0]).toMatchObject({ providerId: 'gated-fake', current: '1.0.0', state: 'idle' });

    // The file changed under the kept reading: the read that follows the updater waits for the new one.
    const changed = client.next('providers.updatesChanged', (list) => list[0]?.state !== 'updating' && list[0]?.state !== 'checking' && list[0]?.current !== '1.0.0', 20000);
    expect((await client.call('providers.update', { providerId: 'gated-fake' })).state).toBe('updating');
    expect((await changed)[0]).toMatchObject({ current: '1.12.0', state: 'idle', message: null });
    expect(harness.core.providers.summary('gated-fake')).toMatchObject({ available: true, executable: program });
    await waitFor(() => harness?.core.procs.liveCount('update:gated-fake') === 0);
  });

  test('an updater that finds nothing newer leaves the agent reading as current, not failed', async () => {
    const { client } = await start('none', 'update-current');

    only(await client.call('providers.updates', { refresh: true }));
    const changed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.latest !== null, 20000);
    expect((await client.call('providers.update', { providerId: 'update-fake' })).state).toBe('updating');
    expect(only(await changed)).toMatchObject({ current: '1.0.0', latest: '1.0.0', pending: false, state: 'idle', message: null });
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  });

  test('the npm registry names the newest version, and a skipped one stays quiet until the next', async () => {
    const { client } = await start('npm');

    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', latest: '1.1.0', pending: true });

    const skipped = await client.call('providers.updateSkip', { providerId: 'update-fake', version: '1.1.0' });
    expect(skipped).toMatchObject({ pending: false, skipped: '1.1.0' });
    expect(only(await client.call('providers.updates', { refresh: true })).pending).toBe(false);
    expect(JSON.parse(readFileSync(join(harness!.dataDir, 'harness-updates.json'), 'utf8'))).toEqual({ skipped: { 'update-fake': '1.1.0' } });

    harness!.core.updates.npmLatest = async () => '1.3.0';
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ latest: '1.3.0', pending: true, skipped: '1.1.0' });

    const forgotten = await client.call('providers.updateSkip', { providerId: 'update-fake', version: null });
    expect(forgotten.skipped).toBeNull();
  });

  test('an updater that fails says why, and the version stays what it was', async () => {
    const { client } = await start('command', 'update-broken');
    await client.call('providers.updates', { refresh: true });

    const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    const update = only(await failed);
    expect(update.current).toBe('1.0.0');
    expect(update.message).toContain('exited with 3');
    expect(update.message).toContain('the release server refused the download');
  });

  test('an updater that cannot detect its install method reports the reason before its closing Failed line', async () => {
    const { client } = await start('npm', 'update-unknown-method');
    await client.call('providers.updates', { refresh: true });
    const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    const update = only(await failed);
    expect(update.current).toBe('1.0.0');
    expect(update.message).toContain('exited with 1');
    expect(update.message).toContain('Could not detect the installation method. Pass --method');
    expect(update.message).not.toEndWith('Failed');
  });

  test('a failed update whose agent has reached the newest release since calms down on Retry, and at the next check', async () => {
    const { client, state } = await start('npm', 'update-unknown-method');
    await client.call('providers.updates', { refresh: true });
    const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    expect(only(await failed)).toMatchObject({ current: '1.0.0', latest: '1.1.0', pending: true });
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);

    // Updated by hand meanwhile: Retry reads the program again rather than run an updater that fails whatever it finds.
    writeFileSync(state, '1.1.0');
    expect(await client.call('providers.update', { providerId: 'update-fake' })).toMatchObject({ state: 'idle', current: '1.1.0', latest: '1.1.0', pending: false, message: null });
    expect(harness!.core.updates.updating('update-fake')).toBe(false);
    expect(only(await client.call('providers.updates', {}))).toMatchObject({ state: 'idle', current: '1.1.0', pending: false });

    // The same row failed again, and the next check finds the program on its newest release.
    writeFileSync(state, '1.0.0');
    await client.call('providers.updates', { refresh: true });
    const again = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    await again;
    writeFileSync(state, '1.1.0');
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ state: 'idle', current: '1.1.0', latest: '1.1.0', pending: false, message: null });
  });

  test('an updater that fails and exits with zero is failed with its own reason, not its closing line', async () => {
    const { client } = await start('npm', 'update-stuck');
    await client.call('providers.updates', { refresh: true });
    const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    const update = only(await failed);
    expect(update.current).toBe('1.0.0');
    expect(update).toMatchObject({ failedPhase: 'install', message: 'Fake updating agent ran its updater and still reports 1.0.0: Upgrade failed for npm (exit code 1).' });
  });

  test('npm permission failures report the denied path rather than progress or the log location', async () => {
    const { client } = await start('command', 'update-permission');
    await client.call('providers.updates', { refresh: true });
    const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    const update = only(await failed);
    expect(update.current).toBe('1.0.0');
    expect(update.message).toContain('exited with 1');
    expect(update.message).toContain('EACCES: permission denied');
    expect(update.message).toContain('/usr/lib/node_modules/@boite-test');
    expect(update.message).not.toContain('/tmp/npm-debug.log');
  });

  test('an updater that reads how it was installed gets the environment its skipped launcher sets', async () => {
    const bare = await start('command', 'update-launched');
    await bare.client.call('providers.updates', { refresh: true });
    const failed = bare.client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 20000);
    await bare.client.call('providers.update', { providerId: 'update-fake' });
    expect(only(await failed).message).toContain('Could not detect the installation method');
    await harness!.stop();

    const { client, state } = await start('command', 'update-launched', { FAKE_MANAGED_BY_NPM: '1' });
    await client.call('providers.updates', { refresh: true });
    const changed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.2.0', 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    expect(only(await changed)).toMatchObject({ current: '1.2.0', message: null });
    expect(readFileSync(state, 'utf8')).toBe('1.2.0');
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  });

  test.skipIf(process.platform === 'win32' || !['x64', 'arm64'].includes(process.arch))('codex installed by Bun updates through the launcher that names its install, while its sessions skip that launcher', async () => {
    // `bun install -g @openai/codex`: the platform package hoisted beside the launcher, no `lib/node_modules`.
    const root = join(tmpdir(), `boite-bun-codex-${newToken().slice(0, 8)}`);
    const global = join(root, '.bun', 'install', 'global', 'node_modules', '@openai');
    const os = process.platform === 'darwin' ? 'darwin' : 'linux';
    const triple = `${process.arch === 'x64' ? 'x86_64' : 'aarch64'}-${os === 'darwin' ? 'apple-darwin' : 'unknown-linux-musl'}`;
    const launcher = join(global, 'codex', 'bin', 'codex.js');
    const binary = join(global, `codex-${os}-${process.arch}`, 'vendor', triple, 'bin', 'codex');
    const bin = join(root, '.bun', 'bin');
    for (const dir of [dirname(launcher), dirname(binary), bin]) mkdirSync(dir, { recursive: true });
    // The launcher tells the binary how it was installed; the binary alone cannot tell.
    writeFileSync(launcher, `#!/bin/sh\nFAKE_MANAGED_BY_NPM=1 exec '${process.execPath}' "$@"\n`);
    writeFileSync(binary, `#!/bin/sh\nexec '${process.execPath}' "$@"\n`);
    chmodSync(launcher, 0o755);
    chmodSync(binary, 0o755);
    symlinkSync('../install/global/node_modules/@openai/codex/bin/codex.js', join(bin, 'codex'));
    const saved = process.env['PATH'];
    process.env['PATH'] = [bin, saved].join(delimiter);
    try {
      const { client, state } = await start('command', 'update-launched', undefined, () => ({ kind: 'path', value: 'codex' }));
      expect(resolveCommand({ detect: {}, executable: [{ kind: 'path', value: 'codex' }], isolation: {} })?.executable).toBe(realpathSync(binary));
      await client.call('providers.updates', { refresh: true });
      const changed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed' || (list[0]?.state === 'idle' && list[0]?.current === '1.2.0'), 20000);
      await client.call('providers.update', { providerId: 'update-fake' });
      expect(only(await changed)).toMatchObject({ state: 'idle', current: '1.2.0', message: null });
      expect(readFileSync(state, 'utf8')).toBe('1.2.0');
      await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
    } finally {
      process.env['PATH'] = saved;
      rmSync(root, { recursive: true, force: true });
    }
  });

  test('two agents of one Termux prefix run apt one at a time, and one check fetches its index once', async () => {
    const apt = new AptPackages();
    const pkg = (name: string) => ({ prefix: '/termux/usr', name, aptGet: '/termux/usr/bin/apt-get', aptCache: '/termux/usr/bin/apt-cache' });
    let active = 0, most = 0;
    const calls: string[] = [];
    const run = async (args: string[]): Promise<string> => {
      most = Math.max(most, ++active);
      calls.push(args.join(' '));
      await Bun.sleep(5);
      active -= 1;
      return args[0] === 'policy' ? 'x:\n  Installed: 1.0.0\n  Candidate: 1.4.0-1\n' : '';
    };
    // A check reads two agents at once; apt refuses a second command while its lock is held.
    const read = await Promise.all([apt.latest(pkg('one'), '/termux/usr/bin/one', 0, 1000, run), apt.latest(pkg('two'), '/termux/usr/bin/two', 0, 1000, run)]);
    expect(read).toEqual(['1.4.0', '1.4.0']);
    expect(most).toBe(1);
    expect(calls).toEqual(['update', 'policy one', 'policy two']);
    calls.length = 0;
    await Promise.all([apt.upgrade(pkg('one'), '/termux/usr/bin/one', 1000, 1000, run), apt.upgrade(pkg('two'), '/termux/usr/bin/two', 1000, 1000, run)]);
    expect(most).toBe(1);
    expect(calls.filter((call) => call.startsWith('install')).length).toBe(2);
  });

  test.skipIf(process.platform === 'win32')('a copy Termux packaged is read and updated through its apt, not its own updater', async () => {
    let layout!: ReturnType<typeof termuxLayout>;
    // `update-launched` fails as `codex update` does on Termux's own package.
    const { client, state } = await start('npm', 'update-launched', undefined, (dataDir) => {
      layout = termuxLayout(dataDir);
      return { kind: 'file', value: layout.program };
    });
    // The repository trails npm: its release is the one offered.
    harness!.core.updates.npmLatest = async () => {
      throw new Error('the npm registry is not what installed this copy');
    };
    // An index apt could not fetch is no answer: the old one would say nothing is newer.
    writeFileSync(layout.offline, '');
    const offline = only(await client.call('providers.updates', { refresh: true }));
    expect(offline).toMatchObject({ state: 'failed', failedPhase: 'check' });
    expect(offline.message).toContain("could not read the package index: W: Failed to fetch");
    rmSync(layout.offline);
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ route: 'self', current: '1.0.0', latest: '1.4.0', pending: true, state: 'idle' });

    const changed = client.next('providers.updatesChanged', (list) => list[0]?.state !== 'updating' && list[0]?.state !== 'checking' && list[0]?.checkedAt !== null, 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    expect(only(await changed)).toMatchObject({ state: 'idle', current: '1.4.0', latest: '1.4.0', pending: false, message: null });
    expect(readFileSync(state, 'utf8')).toBe('1.4.0');
    const calls = readFileSync(layout.log, 'utf8').trim().split('\n');
    expect(calls).toEqual([
      'apt-get update',
      'apt-get update',
      'apt-cache policy fake-agent',
      'apt-get update',
      'apt-cache policy fake-agent',
      'apt-get install --only-upgrade -y -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold fake-agent noninteractive',
      'apt-cache policy fake-agent',
    ]);
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  });

  test.skipIf(!unixUser)('an npm install is updated into its own prefix, and one this user cannot write is refused before its updater runs', async () => {
    let layout!: ReturnType<typeof npmLayout>;
    const { client, state } = await start('command', 'update-npm', undefined, (dataDir) => {
      layout = npmLayout(dataDir);
      return { kind: 'file', value: layout.link };
    });
    const { prefix, scope } = layout;
    await client.call('providers.updates', { refresh: true });
    const changed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.2.0', 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    await changed;
    // npm's own configuration named another prefix, or none: the updater still targets this copy.
    expect(readFileSync(`${state}.prefix`, 'utf8')).toBe(prefix);

    writeFileSync(state, '1.0.0');
    rmSync(`${state}.prefix`);
    await client.call('providers.updates', { refresh: true });
    chmodSync(scope, 0o555);
    try {
      const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 20000);
      await client.call('providers.update', { providerId: 'update-fake' });
      const update = only(await failed);
      expect(update.message).toContain(`installed under ${prefix}`);
      expect(update.message).toContain(`cannot write ${scope}`);
      expect(readFileSync(state, 'utf8')).toBe('1.0.0');
      expect(existsSync(`${state}.prefix`)).toBe(false);
    } finally {
      chmodSync(scope, 0o755);
    }
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  });

  test.skipIf(!unixUser)('an npm install behind a wrapper first on PATH is updated into its own prefix, through the wrapper', async () => {
    // BoiteOS links each agent name to one shim at the head of the core's PATH; the shim runs the next
    // program of that name after its own directory, here an npm install under its own prefix.
    let layout!: ReturnType<typeof npmLayout>;
    let shimLog = '';
    const saved = { PATH: process.env['PATH'], NPM_CONFIG_PREFIX: process.env['NPM_CONFIG_PREFIX'] };
    try {
      const { client, state } = await start('command', 'update-npm', undefined, (dataDir) => {
        layout = npmLayout(dataDir);
        const wrappers = join(dataDir, 'agents-bin');
        const shim = join(dataDir, 'shim');
        shimLog = join(dataDir, 'shim.log');
        mkdirSync(wrappers, { recursive: true });
        writeFileSync(shim, [
          '#!/bin/sh',
          'self=$(dirname "$0"); name=$(basename "$0"); seen=',
          `echo "$name $*" >> '${shimLog}'`,
          'IFS=:',
          'for dir in $PATH; do',
          '  if [ -n "$seen" ] && [ -x "$dir/$name" ] && [ "$(realpath "$dir/$name")" != "$(realpath "$0")" ]; then exec "$dir/$name" "$@"; fi',
          '  [ "$dir" = "$self" ] && seen=1',
          'done',
          'echo "$name: nothing behind the shim" >&2; exit 127',
        ].join('\n'));
        chmodSync(shim, 0o755);
        symlinkSync(shim, join(wrappers, 'fake-agent'));
        process.env['PATH'] = [wrappers, dirname(layout.link), saved.PATH].join(delimiter);
        // The core's own npm prefix names another place, as `NPM_CONFIG_PREFIX=$HOME/.local` did on boite-m1.
        process.env['NPM_CONFIG_PREFIX'] = join(dataDir, 'core-prefix');
        return { kind: 'path', value: 'fake-agent' };
      });
      const { prefix, scope } = layout;
      expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', latest: '1.2.0' });
      const changed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed' || (list[0]?.state === 'idle' && list[0]?.current === '1.2.0'), 20000);
      await client.call('providers.update', { providerId: 'update-fake' });
      expect(only(await changed)).toMatchObject({ state: 'idle', current: '1.2.0', message: null });
      expect(readFileSync(`${state}.prefix`, 'utf8')).toBe(prefix);
      // The updater still ran through what PATH resolves, so a wrapper's own caps and environment apply.
      expect(readFileSync(shimLog, 'utf8')).toContain(`fake-agent ${FAKE} ${state} update-npm`);

      // The writability check reads the copy behind the wrapper too.
      writeFileSync(state, '1.0.0');
      rmSync(`${state}.prefix`);
      await client.call('providers.updates', { refresh: true });
      chmodSync(scope, 0o555);
      try {
        const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 20000);
        await client.call('providers.update', { providerId: 'update-fake' });
        expect(only(await failed).message).toContain(`installed under ${prefix}`);
        expect(existsSync(`${state}.prefix`)).toBe(false);
      } finally {
        chmodSync(scope, 0o755);
      }
      await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
    } finally {
      process.env['PATH'] = saved.PATH;
      if (saved.NPM_CONFIG_PREFIX === undefined) delete process.env['NPM_CONFIG_PREFIX'];
      else process.env['NPM_CONFIG_PREFIX'] = saved.NPM_CONFIG_PREFIX;
    }
  });

  test('a turn in flight pauses once its tool call ends, the agent updates, and the same turn goes on in its session', async () => {
    const { client, state } = await start('command', 'update-gated');
    const core = harness!.core;
    await client.call('providers.updates', { refresh: true });
    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'busy' });
    const other = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'later' });
    const running = toolRunning(thread.id);
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: '[tool:1500][sleep:30000]never written' });
    await running;

    const asked = await client.call('providers.update', { providerId: 'update-fake' });
    expect(asked.state).toBe('updating');
    expect(asked.waitingFor).toBe(1);
    expect(asked.waitingThreadIds).toEqual([thread.id]);
    // The tool call runs to its end before anything is replaced.
    await new Promise((done) => setTimeout(done, 300));
    expect(existsSync(`${state}.running`)).toBe(false);
    await waitFor(() => existsSync(`${state}.running`), 20000);
    expect(core.journal.getTurn(turn.id)?.status).toBe('running');
    const tool = [...core.journal.walkTurnMessages(thread.id, turn.id)].flatMap((message) => message.parts).find((part) => part.type === 'tool');
    expect(tool?.type === 'tool' && tool.status).toBe('done');

    // A prompt sent while the updater runs waits in the queue instead of being refused.
    const queued = await client.call('turns.start', { threadId: other.id, prompt: 'after the update' });
    await new Promise((done) => setTimeout(done, 200));
    expect(core.journal.getTurn(queued.id)?.status).toBe('queued');

    writeFileSync(`${state}.go`, '');
    await client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.2.0', 20000);
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'done' && core.journal.getTurn(queued.id)?.status === 'done', 20000);

    expect(core.journal.listTurns(thread.id).map((entry) => entry.id)).toEqual([turn.id]);
    const messages = [...core.journal.walkTurnMessages(thread.id, turn.id)];
    const labels = messages.filter((message) => message.role === 'system').map((message) => message.parts[0]?.type === 'text' ? message.parts[0].displayText : null);
    expect(labels).toEqual(['Paused while Fake updating agent updates', 'Resumed after the Fake updating agent 1.2.0 update']);
    const answer = messages.filter((message) => message.role === 'assistant').at(-1)!.parts.map((part) => part.type === 'text' ? part.text : '').join('');
    expect(answer).toContain('from 1.0.0 to 1.2.0');
    expect(answer).not.toContain('never written');
    // The resumed run goes on in the session the paused one had.
    expect(core.threads.require(thread.id).sessionId).toBe(`echo-${thread.id}`);
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  }, 30000);

  test('turns that cannot pause in time let the paused ones go on, and the update waits for them to end', async () => {
    const { client } = await start('command');
    const core = harness!.core;
    core.updates.pauseLimitMs = 400;
    await client.call('providers.updates', { refresh: true });
    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const quick = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'quick' });
    const asking = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'asking' });
    // A permission card holds its tool call open until the user answers.
    await client.call('turns.start', { threadId: asking.id, prompt: '[permission]' });
    await waitFor(() => core.threads.require(asking.id).status === 'waiting', 20000);
    const quickRunning = toolRunning(quick.id);
    const turn = await client.call('turns.start', { threadId: quick.id, prompt: '[tool:300][sleep:30000]never written' });
    await quickRunning;

    expect((await client.call('providers.update', { providerId: 'update-fake' })).waitingFor).toBe(2);
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'done', 20000);
    const labels = [...core.journal.walkTurnMessages(quick.id, turn.id)].filter((message) => message.role === 'system').map((message) => message.parts[0]?.type === 'text' ? message.parts[0].displayText : null);
    expect(labels).toEqual(['Paused while Fake updating agent updates', 'Resumed: the Fake updating agent update waits for other turns']);
    const waiting = only(await client.call('providers.updates', {}));
    expect(waiting.state).toBe('updating');
    expect(waiting.current).toBe('1.0.0');
    expect(waiting.waitingFor).toBe(1);

    // Stopping the last turn in flight lets the updater run.
    const updated = client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.2.0', 20000);
    await client.call('turns.stop', { threadId: asking.id });
    await updated;
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  }, 30000);

  test('a turn asked between two tool calls pauses at once, and a stop during the pause ends it as stopped while the update still lands', async () => {
    const { client, state } = await start('command', 'update-gated');
    const core = harness!.core;
    await client.call('providers.updates', { refresh: true });
    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'stopped' });
    // No tool call runs: the turn is between two of them, as a model writing its answer is.
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: '[sleep:30000]never written' });
    await waitFor(() => core.threads.runner.handles.has(thread.id), 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    await waitFor(() => existsSync(`${state}.running`), 20000);
    expect(core.threads.runner.isPaused(thread.id)).toBe(true);

    expect(await client.call('turns.stop', { threadId: thread.id })).toEqual({ stopped: true });
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'stopped', 20000);
    expect(core.threads.require(thread.id).status).toBe('idle');
    writeFileSync(`${state}.go`, '');
    await client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.2.0', 20000);
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  }, 30000);

  test('a Boite restart during the pause hands the paused turn to the next core', async () => {
    const { client, state } = await start('command', 'update-gated');
    const core = harness!.core;
    await client.call('providers.updates', { refresh: true });
    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'restarting' });
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: '[sleep:30000]never written' });
    await waitFor(() => core.threads.runner.handles.has(thread.id), 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    await waitFor(() => core.threads.runner.isPaused(thread.id), 20000);

    await core.threads.handoff.begin();
    expect(core.journal.getTurn(turn.id)?.status).toBe('stopped');
    expect((core.journal.getSetting('restart-handoff') as { turns: { turnId: string; was: string }[] }).turns).toEqual([expect.objectContaining({ turnId: turn.id, was: 'running' })]);
    writeFileSync(`${state}.go`, '');
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0, 20000);
  }, 30000);

  test.each([['asked by hand', false], ['automatic', true]])('a Boite update does not wait for an agent update that waits for a turn, and the next core runs that one first: %s', async (_, automatic) => {
    HANDOFF.graceMs = 200;
    let stops = 0;
    const { client, state } = await start('command', 'update-gated', undefined, undefined, { onShutdown: () => { stops += 1; } });
    const core = harness!.core;
    if (automatic) await client.call('settings.set', { autoUpdateHarnesses: true });
    await client.call('providers.updates', { refresh: true });
    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const long = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'long tool' });
    const paused = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'paused' });
    const inTool = toolRunning(long.id);
    await client.call('turns.start', { threadId: long.id, prompt: '[tool:60000] long command' });
    await inTool;
    await client.call('turns.start', { threadId: paused.id, prompt: '[sleep:30000]never written' });
    await waitFor(() => core.threads.runner.handles.has(paused.id), 20000);
    await core.updates.update('update-fake', automatic);
    await waitFor(() => core.threads.runner.isPaused(paused.id), 20000);
    // A check meanwhile saves its readings without the row under update.
    await client.call('providers.updates', { refresh: true });
    expect(only(await core.updates.list())).toMatchObject({ state: 'updating', waitingFor: 1, waitingThreadIds: [long.id] });

    expect(core.requestIdleShutdown()).toBe('busy');
    expect(core.requestUpdateHandoff()).toBe('accepted');
    await waitFor(() => stops === 1, 20000);
    // Every turn ended, which is what the update waited for: a core on its way out starts no updater.
    expect({ updating: core.updates.updating('update-fake'), installing: core.updates.installing }).toEqual({ updating: true, installing: false });
    expect(existsSync(`${state}.running`)).toBe(false);
    client.close();

    await restarted(async (next) => {
      await waitFor(() => existsSync(`${state}.running`), 20000);
      // The turns the restart cut wait for the new version instead of starting on the old one.
      await waitFor(() => [long, paused].every((thread) => next.journal.listTurns(thread.id).length === 2), 20000);
      await Bun.sleep(100);
      expect([long, paused].map((thread) => next.journal.lastTurn(thread.id)?.status)).toEqual(['queued', 'queued']);
      writeFileSync(`${state}.go`, '');
      await waitFor(() => [long, paused].every((thread) => next.journal.lastTurn(thread.id)?.status === 'done'), 20000);
      expect(only(await next.updates.list())).toMatchObject({ state: 'idle', current: '1.2.0', pending: false });
      expect(readFileSync(state, 'utf8')).toBe('1.2.0');
    });
  }, 45000);

  test.skipIf(process.platform === 'win32').each([['updates it before its turns', '1.0.0'], ['resumes its turns when it updated itself meanwhile', '1.2.0']])('the next core must read the version of an agent left waiting first, then %s', async (_, meanwhile) => {
    HANDOFF.graceMs = 200;
    let stops = 0;
    // Two commands share the agent's name, and only their major tells them apart: one read follows the other.
    const { client, state } = await start('command', 'update-gated', undefined, (dataDir) => ['other', 'agent'].map((name, at) => {
      const value = join(dataDir, name);
      writeFileSync(value, `#!/bin/sh\nsleep 0.2\nexec '${process.execPath}' "$@"\n`);
      chmodSync(value, 0o755);
      return { kind: 'file', value, major: at === 0 ? 2 : 1 };
    }), { onShutdown: () => { stops += 1; } });
    const core = harness!.core;
    await versionsSettled();
    await core.providers.settle();
    await client.call('providers.updates', { refresh: true });
    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'long tool' });
    const inTool = toolRunning(thread.id);
    await client.call('turns.start', { threadId: thread.id, prompt: '[tool:60000] long command' });
    await inTool;
    await core.updates.update('update-fake');
    expect(core.requestUpdateHandoff()).toBe('accepted');
    await waitFor(() => stops === 1, 20000);
    client.close();

    await restarted(async (next) => {
      expect(next.providers.pendingVersion('update-fake')).toBeDefined();
      if (meanwhile === '1.0.0') {
        await waitFor(() => existsSync(`${state}.running`), 20000);
        await waitFor(() => next.journal.listTurns(thread.id).length === 2, 20000);
        expect(next.journal.lastTurn(thread.id)?.status).toBe('queued');
        writeFileSync(`${state}.go`, '');
      }
      await waitFor(() => next.journal.lastTurn(thread.id)?.status === 'done', 20000);
      expect(only(await next.updates.list())).toMatchObject({ state: 'idle', current: '1.2.0', pending: false });
    }, (next) => next.updates.start(), (dataDir) => {
      // As after a program that updated itself meanwhile: what the last core read says nothing about it.
      forgetVersions();
      rmSync(join(dataDir, 'executable-versions.json'), { force: true });
      writeFileSync(state, meanwhile);
    });
  }, 45000);

  test('the pause limit of an agent update handed to the next core does not pass while this one stops', async () => {
    HANDOFF.graceMs = 1000;
    let stops = 0;
    const { client } = await start('command', 'update-gated', undefined, undefined, { onShutdown: () => { stops += 1; } });
    const core = harness!.core;
    await client.call('providers.updates', { refresh: true });
    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'long tool' });
    const inTool = toolRunning(thread.id);
    await client.call('turns.start', { threadId: thread.id, prompt: '[tool:60000] long command' });
    await inTool;
    await core.updates.update('update-fake');
    expect(core.requestUpdateHandoff()).toBe('accepted');
    // A turn that reaches its tool boundary during the grace arms the limit.
    core.updates.pauseLimitMs = 20;
    core.updates.turnPaused('update-fake');
    await Bun.sleep(150);
    expect({ stops, wantsPause: core.updates.wantsPause('update-fake') }).toEqual({ stops: 0, wantsPause: true });
    await waitFor(() => stops === 1, 20000);
  }, 30000);

  test('a Boite update waits for an agent updater that runs, whichever way it asks', async () => {
    let stops = 0;
    const { client, state } = await start('command', 'update-gated', undefined, undefined, { onShutdown: () => { stops += 1; } });
    const { core, token, url } = harness!;
    const fromTheShell = async (): Promise<number> => (await fetch(`${url}${HANDOFF_SHUTDOWN_PATH}?pid=${process.pid}`, { method: 'POST', headers: { authorization: `Bearer ${token}` } })).status;
    await client.call('providers.updates', { refresh: true });
    await client.call('providers.update', { providerId: 'update-fake' });
    await waitFor(() => existsSync(`${state}.running`), 20000);
    expect(core.requestUpdateHandoff()).toBe('busy');
    expect(await fromTheShell()).toBe(409);
    expect(core.stopping).toBe(false);

    writeFileSync(`${state}.go`, '');
    await waitFor(() => !core.updates.busy, 20000);
    await waitFor(() => core.procs.liveCount('update:update-fake') === 0);
    expect(await fromTheShell()).toBe(202);
    await waitFor(() => stops === 1);
    expect(readFileSync(state, 'utf8')).toBe('1.2.0');
  }, 30000);

  test.each(['skipped since', 'left over an hour ago'])('the next core does not run an agent update left waiting that no longer stands: %s', async (why) => {
    const { client, state } = await start('command', 'update', undefined, undefined, { onShutdown: () => undefined });
    const core = harness!.core;
    await client.call('settings.set', { autoUpdateHarnesses: true });
    await client.call('providers.updates', { refresh: true });
    const { threadId } = await echoThread(harness!, client);
    const project = core.threads.require(threadId).projectId!;
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const thread = await client.call('threads.create', { projectId: project, providerId: 'update-fake', accountId: account.id, title: 'at rest' });
    core.threads.agentState.noteBackground(thread.id, [{ id: 'bg', kind: 'shell', description: 'CI', toolId: null, startedAt: Date.now() }]);
    await core.updates.update('update-fake', true);
    expect(only(await core.updates.list()).waitingFor).toBe(1);
    expect(core.requestUpdateHandoff()).toBe('accepted');
    client.close();

    await restarted(async (next) => {
      await Bun.sleep(300);
      expect(readFileSync(state, 'utf8')).toBe('1.0.0');
      expect(next.updates.busy).toBe(false);
      // The offer itself is still listed.
      expect(only(await next.updates.list())).toMatchObject({ state: 'idle', current: '1.0.0', latest: '1.2.0' });
    }, (next) => {
      if (why === 'skipped since') next.updates.skip('update-fake', '1.2.0');
      else HANDOFF.maxAgeMs = -1;
    });
  }, 30000);

  test('a turn resumed on a fresh session reads its own work, and its resume note once', async () => {
    harness = await startTestCore();
    const client = await harness.connect();
    const core = harness.core;
    const { threadId } = await echoThread(harness, client);
    const turn = await client.call('turns.start', { threadId, prompt: 'build the release [tool]' });
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'done', 20000);
    // An agent with no session to resume: the history is the whole context.
    const thread = { ...core.threads.require(threadId), sessionId: null };
    const note = 'Boite paused this turn between two tool calls (test note).';
    const context = await core.threads.contexts.makeContext(thread, core.providers.require(thread.providerId), core.accounts.require(thread.accountId), core.journal.getTurn(turn.id)!, { memory: '', deferred: '', letters: '' }, { prompt: note });
    core.threads.noteSystem(threadId, turn.id, note, 'Resumed', 'turn.resumedAfterUpdate');
    const times = (text: string): number => text.split(note).length - 1;
    expect(context.prompt).toContain('build the release');
    expect(times(context.prompt)).toBe(1);
    // A driver that starts another fresh session later gets the same history, not the note again.
    expect(times((await context.continuation!()).prompt)).toBe(1);
  });

  test("an update releases the provider's idle threads and sweeps what their agents left", async () => {
    const { client } = await start('command');
    await client.call('providers.updates', {});
    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'idle' });
    const swept: string[] = [];
    harness!.core.procs.sweepSoon = (id: string): void => {
      swept.push(id);
    };

    const changed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.2.0', 20000);
    expect((await client.call('providers.update', { providerId: 'update-fake' })).state).toBe('updating');
    expect(swept).toEqual([thread.id]);
    await changed;
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  });

  test('an automatic update waits for the background work of an agent at rest before releasing it', async () => {
    const { client, state } = await start('command');
    const core = harness!.core;
    await client.call('providers.updates', { refresh: true });
    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'ci loop' });
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: 'start the CI loop' });
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'done', 20000);
    // The turn ended on a checkpoint; the loop it started runs on in the agent's process.
    core.threads.agentState.noteBackground(thread.id, [{ id: 'bg-ci', kind: 'shell', description: 'CI loop', toolId: null, startedAt: Date.now() }]);
    const released: string[] = [];
    const release = core.threads.releaseAgent.bind(core.threads);
    core.threads.releaseAgent = (id) => { released.push(id); release(id); };

    core.settings.set({ autoUpdateHarnesses: true });
    const asked = await core.updates.update('update-fake', true);
    await new Promise((done) => setTimeout(done, 300));
    expect(released).toEqual([]);
    expect(asked.waitingFor).toBe(1);
    expect(asked.waitingThreadIds).toEqual([thread.id]);
    expect(readFileSync(state, 'utf8')).toBe('1.0.0');

    const updated = client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.2.0', 20000);
    const owner = { providerId: 'update-fake', sessionGeneration: core.threads.require(thread.id).sessionGeneration ?? 0, parentTurnId: null };
    core.threads.agentState.finishBackground(thread.id, 'bg-ci', owner, 'completed');
    await updated;
    expect(released).toContain(thread.id);
    // The work ended by itself: nothing was cut, nothing is resumed.
    expect(core.threads.resumes.retryOf(thread.id)).toBeNull();
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  }, 30000);

  test('past the background limit an automatic update goes on and resumes the agents whose work it ended', async () => {
    const { client, state } = await start('command');
    const core = harness!.core;
    core.updates.backgroundLimitMs = 400;
    await client.call('providers.updates', { refresh: true });
    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const parent = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'parent' });
    await client.call('delegation.configure', { threadId: parent.id, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true, profiles: [{ id: 'worker', name: 'Worker', providerId: 'update-fake', accountId: account.id, model: 'default', effort: null }] } });
    // The child starts its CI loop in its first turn, which ends on that checkpoint: it stays open while the loop runs.
    const off = core.bus.onAny((name, payload) => {
      const turn = payload as { threadId: string };
      if (name !== 'turn.started' || core.threads.require(turn.threadId).parentThreadId !== parent.id) return;
      off();
      core.threads.agentState.noteBackground(turn.threadId, [{ id: 'bg-ci', kind: 'shell', description: 'CI loop', toolId: null, startedAt: Date.now() }]);
    });
    const child = (await client.call('delegation.spawn', { threadId: parent.id, profileId: 'worker', task: 'watch CI', requestId: 'ci' })).thread.id;
    const server = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'dev server' });
    const turn = await client.call('turns.start', { threadId: server.id, prompt: 'start the dev server' });
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'done' && core.journal.listTurns(child).at(-1)?.status === 'done', 20000);
    // The child's result wakes its parent: let that turn end too.
    await waitFor(() => core.journal.unfinishedTurns().length === 0, 20000);
    // The server's turn started its work before it ended on a checkpoint.
    const during = (threadId: string) => core.journal.listTurns(threadId).at(-1)!.finishedAt! - 1;
    core.threads.agentState.noteBackground(server.id, [{ id: 'bg-dev', kind: 'shell', description: 'dev server', toolId: null, startedAt: during(server.id) }]);
    const started = Date.now();

    core.settings.set({ autoUpdateHarnesses: true });
    expect((await core.updates.update('update-fake', true)).waitingFor).toBe(2);
    await client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.2.0', 20000);
    expect(readFileSync(state, 'utf8')).toBe('1.2.0');
    expect(Date.now() - started).toBeGreaterThanOrEqual(400);
    const notices = (threadId: string, turnId: string) => [...core.journal.walkTurnMessages(threadId, turnId)]
      .filter((message) => message.role === 'system').map((message) => message.parts[0]?.type === 'text' ? message.parts[0].displayText : null);
    const checkpoint = core.journal.listTurns(child)[0]!.id;
    expect(notices(child, checkpoint).at(-1)).toBe('Background work ended by the Fake updating agent update');
    expect(notices(server.id, turn.id)).toEqual(['Background work ended by the Fake updating agent update']);
    // The delegated agent gets the continuation `boite delegate resume` sends, on the new version.
    await waitFor(() => core.journal.listTurns(child).length === 2 && core.journal.listTurns(child).at(-1)?.status === 'done', 20000);
    expect(core.journal.db.query('SELECT 1 FROM delegation_messages WHERE recipient_id = ? AND request_id = ?').get(child, `resume:${checkpoint}`)).not.toBeNull();
    // The conversation of its own resumes like background work that ended without waking it.
    expect(core.threads.resumes.retryOf(server.id)).toMatchObject({ kind: 'auto-continue', turnId: turn.id });
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  }, 30000);

  test('a turn paused for an automatic update keeps its background work, and is told when a forced release ends it', async () => {
    const { client, state } = await start('command', 'update-gated');
    const core = harness!.core;
    await client.call('providers.updates', { refresh: true });
    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'thinking' });
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: '[sleep:30000]never written' });
    await waitFor(() => core.threads.runner.handles.has(thread.id), 20000);
    core.threads.agentState.noteBackground(thread.id, [{ id: 'bg-ci', kind: 'shell', description: 'CI loop', toolId: null, startedAt: Date.now() }]);

    core.settings.set({ autoUpdateHarnesses: true });
    await core.updates.update('update-fake', true);
    await waitFor(() => core.threads.runner.isPaused(thread.id), 20000);
    await new Promise((done) => setTimeout(done, 400));
    expect(core.threads.agentState.background.get(thread.id)?.length).toBe(1);
    expect(existsSync(`${state}.running`)).toBe(false);

    // Asked by hand, the update goes on; the paused turn hears its loop ended.
    await client.call('providers.update', { providerId: 'update-fake' });
    await waitFor(() => existsSync(`${state}.running`), 20000);
    expect(core.threads.agentState.background.get(thread.id)).toBeUndefined();
    writeFileSync(`${state}.go`, '');
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'done', 20000);
    const answer = [...core.journal.walkTurnMessages(thread.id, turn.id)].filter((message) => message.role === 'assistant').at(-1)!.parts.map((part) => part.type === 'text' ? part.text : '').join('');
    expect(answer).toContain('An update of Fake updating agent ended your background work (CI loop)');
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  }, 30000);

  test('a Stop while the updater runs cancels the resume of the agents whose background work it ended', async () => {
    const { client, state } = await start('command', 'update-gated');
    const core = harness!.core;
    await client.call('providers.updates', { refresh: true });
    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const parent = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'parent' });
    await client.call('delegation.configure', { threadId: parent.id, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true, profiles: [{ id: 'worker', name: 'Worker', providerId: 'update-fake', accountId: account.id, model: 'default', effort: null }] } });
    // The child starts its CI loop in its first turn, which ends on that checkpoint: it stays open while the loop runs.
    const off = core.bus.onAny((name, payload) => {
      const turn = payload as { threadId: string };
      if (name !== 'turn.started' || core.threads.require(turn.threadId).parentThreadId !== parent.id) return;
      off();
      core.threads.agentState.noteBackground(turn.threadId, [{ id: 'bg-ci', kind: 'shell', description: 'CI loop', toolId: null, startedAt: Date.now() }]);
    });
    const child = (await client.call('delegation.spawn', { threadId: parent.id, profileId: 'worker', task: 'watch CI', requestId: 'ci' })).thread.id;
    const server = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'dev server' });
    const turn = await client.call('turns.start', { threadId: server.id, prompt: 'start the dev server' });
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'done' && core.journal.listTurns(child).at(-1)?.status === 'done', 20000);
    await waitFor(() => core.journal.unfinishedTurns().length === 0, 20000);
    const during = (threadId: string) => core.journal.listTurns(threadId).at(-1)!.finishedAt! - 1;
    core.threads.agentState.noteBackground(server.id, [{ id: 'bg-dev', kind: 'shell', description: 'dev server', toolId: null, startedAt: during(server.id) }]);
    const childTurns = core.journal.listTurns(child).length;

    await client.call('providers.update', { providerId: 'update-fake' });
    await waitFor(() => existsSync(`${state}.running`), 20000);
    core.delegation.stop(parent.id, child);
    core.threads.stopTurn(server.id);
    writeFileSync(`${state}.go`, '');
    await waitFor(() => !core.updates.updating('update-fake'), 20000);
    await new Promise((done) => setTimeout(done, 800));
    // The continuation queued for the child was stopped with it and never ran.
    expect(core.journal.listTurns(child).slice(childTurns).map((entry) => [entry.status, entry.startedAt])).toEqual([['stopped', null]]);
    expect(core.threads.resumes.retryOf(server.id)).toBeNull();
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  }, 30000);

  test('a crash while the updater runs keeps the resume of a conversation whose background work it ended', async () => {
    const { client, state } = await start('command', 'update-gated');
    const h = harness!;
    const core = h.core;
    await client.call('providers.updates', { refresh: true });
    const project = await client.call('projects.add', { path: h.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'dev server' });
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: 'start the dev server' });
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'done', 20000);
    core.threads.agentState.noteBackground(thread.id, [{ id: 'bg-dev', kind: 'shell', description: 'dev server', toolId: null, startedAt: core.journal.getTurn(turn.id)!.finishedAt! - 1 }]);
    await client.call('providers.update', { providerId: 'update-fake' });
    await waitFor(() => existsSync(`${state}.running`), 20000);

    // The core dies under the updater.
    client.close();
    core.journal.close();
    await h.server.stop();
    await core.close();
    writeFileSync(`${state}.go`, '');
    harness = null;
    const next = new Core({ dataDir: h.dataDir, token: h.token });
    try {
      expect(next.threads.resumes.retryOf(thread.id)).toMatchObject({ kind: 'auto-continue', turnId: turn.id });
    } finally {
      await next.close();
    }
  }, 30000);

  test('an update asked by hand while an automatic one waits on background work goes on at once', async () => {
    const { client, state } = await start('command');
    const core = harness!.core;
    await client.call('providers.updates', { refresh: true });
    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'dev server' });
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: 'start the dev server' });
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'done', 20000);
    core.threads.agentState.noteBackground(thread.id, [{ id: 'bg-dev', kind: 'shell', description: 'dev server', toolId: null, startedAt: core.journal.getTurn(turn.id)!.finishedAt! - 1 }]);
    core.settings.set({ autoUpdateHarnesses: true });
    expect((await core.updates.update('update-fake', true)).waitingFor).toBe(1);
    await new Promise((done) => setTimeout(done, 200));
    expect(readFileSync(state, 'utf8')).toBe('1.0.0');

    const updated = client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.2.0', 20000);
    expect((await client.call('providers.update', { providerId: 'update-fake' })).state).toBe('updating');
    await updated;
    expect(core.threads.resumes.retryOf(thread.id)).toMatchObject({ kind: 'auto-continue', turnId: turn.id });
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  }, 30000);

  test('an accepted turn waits for its provider\'s updater after the picker changes', async () => {
    const { client, state } = await start('command', 'update-gated');
    const core = harness!.core;
    await client.call('providers.updates', { refresh: true });
    const blocker = await echoThread(harness!, client);
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const release = holdAccountTurns(harness!, account.id);
    const thread = await client.call('threads.create', { projectId: core.threads.require(blocker.threadId).projectId!, providerId: 'update-fake', accountId: account.id });
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: 'queued on the old provider' });
    await client.call('threads.update', { threadId: thread.id, accountId: blocker.accountId });
    expect(core.threads.require(thread.id).providerId).toBe('echo');

    await client.call('providers.update', { providerId: 'update-fake' });
    await waitFor(() => existsSync(`${state}.running`), 20000);
    release();
    await new Promise((done) => setTimeout(done, 200));
    expect(core.journal.getTurn(turn.id)?.status).toBe('queued');
    writeFileSync(`${state}.go`, '');
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'done', 20000);
    expect(readFileSync(state, 'utf8')).toBe('1.2.0');
  });

  test('an update asked for during a check waits for it, and a second one is refused while the first runs', async () => {
    // The updater holds until the test opens its gate: "while the first runs" must not
    // depend on a real updater outlasting a turn start and a round trip, which a fast
    // runner's does not.
    const { client, state } = await start('npm', 'update-gated');
    await client.call('providers.updates', { refresh: true });

    const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'gate' });

    let release = (): void => {};
    const gate = new Promise<void>((done) => (release = done));
    harness!.core.updates.npmLatest = async () => {
      await gate;
      return '1.1.0';
    };
    // Subscribe before each operation: a fast updater may finish before its RPC is awaited.
    const checking = client.next('providers.updatesChanged', (list) => list[0]?.state === 'checking', 20000);
    const changed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' && list[0]?.current === '1.2.0', 20000);
    const checked = client.call('providers.updates', { refresh: true });
    await checking;
    const started = client.call('providers.update', { providerId: 'update-fake' });
    await new Promise((done) => setTimeout(done, 50));
    release();

    expect((await started).state).toBe('updating');
    // A turn started now would run on a program half replaced: it waits for the updater.
    expect(harness!.core.updates.updating('update-fake')).toBe(true);
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: 'hello' });
    await checked;
    expect(await thrown(client.call('providers.update', { providerId: 'update-fake' }))).toThrow(/already updating/);
    writeFileSync(`${state}.go`, '');
    const updated = only(await changed);
    await waitFor(() => harness?.core.journal.getTurn(turn.id)?.status === 'done', 20000);
    expect(harness!.core.journal.getTurn(turn.id)!.startedAt!).toBeGreaterThanOrEqual(updated.checkedAt!);
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  });

  test('a descriptor whose update block is wrong is refused by field', async () => {
    harness = await startTestCore();
    const dir = join(harness.dataDir, 'providers');
    writeDescriptor(harness.dataDir, 'npm', 'update');
    const file = join(dir, 'update-fake.json');
    const descriptor = JSON.parse(readFileSync(file, 'utf8'));
    descriptor.profiles.windows.update.latestNpm = '../../etc/passwd';
    descriptor.profiles.linux.update.latestNpm = '../../etc/passwd';
    descriptor.profiles.macos.update.latestNpm = '../../etc/passwd';
    writeFileSync(file, JSON.stringify(descriptor));
    const client = await harness.connect();
    const loaded = await client.call('providers.reload', {});
    expect(loaded.rejected).toHaveLength(1);
    expect(loaded.rejected[0]?.field).toContain('update.latestNpm');
  });

  test('one click starts every agent and Boite together, and Boite installs only once the agents are done', async () => {
    const root = mkdtempSync(join(tmpdir(), 'boite-update-everything-'));
    let stops = 0;
    let downloads = 0;
    const platform: ServerUpdatePlatform = {
      inspect: async () => ({ directory: join(root, 'install'), executable: join(root, 'install', 'boite-core'), service: 'test.service' }),
      launch: async (_run, _executable, plan) => { writeFileSync(join(dirname(plan), 'ready'), ''); },
      control: async () => undefined,
      mainPid: async () => process.pid,
      lock: () => () => undefined,
    };
    try {
      const { client, state } = await start('npm', 'update', undefined, undefined, {
        onShutdown: () => { stops++; },
        serverUpdates: { platform, pollMs: 5,
          findOffer: async () => ({ version: '2.0.0-beta.2', publishedAt: '2026-10-01T00:00:00Z', url: 'https://example.test/signed.zip', signature: 'signed' }),
          prepare: async () => { downloads++; return 'a'.repeat(64); } },
      });
      await client.call('providers.updates', { refresh: true });
      expect((await client.call('core.updateStatus', { refresh: true })).phase).toBe('available');

      // Bad requests are refused by field before anything starts.
      expect(await thrown(client.call('core.updateEverything', { agents: 'update-fake' as never, server: null }))).toThrow(/agents/);
      expect(await thrown(client.call('core.updateEverything', { agents: [], server: 7 as never }))).toThrow(/server/);

      // The registry read after the updater is the moment no process of the update runs:
      // held here, it is the gap an idle restart would slip into.
      let open = (): void => {};
      const registry = new Promise<void>((done) => (open = done));
      let asked = false;
      harness!.core.updates.npmLatest = async () => {
        asked = true;
        await registry;
        return '1.1.0';
      };
      const answer = await client.call('core.updateEverything', { agents: ['update-fake', 'not-a-provider' as never], server: '2.0.0-beta.2' });
      expect(answer.agents).toEqual(['update-fake']);
      expect(answer.failed.map((entry) => entry.providerId)).toEqual(['not-a-provider']);
      expect(answer.serverError).toBeNull();
      // The fixture's download is instant: by the answer it may already wait for the gate.
      expect(['downloading', 'waiting']).toContain(answer.server.phase);

      // The download ran beside the agent's update; the install waits for it to land.
      await waitFor(() => asked);
      expect(readFileSync(state, 'utf8')).toBe('1.2.0');
      expect(harness!.core.procs.liveCount('update:update-fake')).toBe(0);
      await waitFor(() => harness!.core.serverUpdates.snapshot().phase === 'waiting');
      expect(downloads).toBe(1);
      await Bun.sleep(60);
      expect(harness!.core.serverUpdates.snapshot().phase).toBe('waiting');
      expect(harness!.core.updates.updating('update-fake')).toBe(true);
      expect(stops).toBe(0);

      open();
      await waitFor(() => harness!.core.serverUpdates.snapshot().phase === 'installing', 20000);
      await waitFor(() => stops === 1);
      expect(harness!.core.updates.updating('update-fake')).toBe(false);
    } finally { rmSync(root, { recursive: true, force: true }); }
  });

  test('an updater waiting on a check cannot start after the store closes', async () => {
    const { state } = await start('npm');
    const updates = harness!.core.updates;
    await updates.check();
    let release!: () => void;
    let entered!: () => void;
    const gate = new Promise<void>(resolve => { release = resolve; });
    const checking = new Promise<void>(resolve => { entered = resolve; });
    updates.npmLatest = async () => { entered(); await gate; return '1.1.0'; };
    const checked = updates.check();
    await checking;
    const update = updates.update('update-fake');
    updates.close();
    release();
    await checked;
    expect(await thrown(update)).toThrow('stopping');
    expect(readFileSync(state, 'utf8')).toBe('1.0.0');
  });

  test('a client that connects is answered from memory: nothing spawns and the registry is not asked', async () => {
    const { client } = await start('npm');
    let asked = 0;
    harness!.core.updates.npmLatest = async () => {
      asked += 1;
      return '1.1.0';
    };
    expect(await client.call('providers.updates', {})).toEqual([]);
    expect(asked).toBe(0);
    expect(await client.call('trace.get', { threadId: 'update:update-fake' })).toEqual([]);
    // The first automatic check waits ten minutes, not one.
    expect(harness!.core.updates.firstDelay()).toBe(10 * 60 * 1000);
  });

  test.skipIf(process.platform === 'win32')('a check waits for the ACP major and updates the executable selected for the next launch', async () => {
    harness = await startTestCore({ settings: { autoUpdateHarnesses: true } });
    const { core, dataDir } = harness;
    const profile = profileFor(core.providers.require('opencode'))!;
    const state = join(dataDir, 'installed');
    const agent = join(dataDir, 'opencode');
    writeFileSync(state, '1.0.0');
    writeFileSync(agent, `#!/bin/sh\nif [ "$1" = upgrade ]; then set -- update; fi\nexec '${process.execPath}' '${FAKE}' '${state}' "$@"\n`, { mode: 0o755 });
    profile.executable = [{ kind: 'file', value: agent, major: 1 }];
    core.updates.only = new Set(['opencode']);
    core.updates.npmLatest = async () => '1.2.0';
    // The program changes after startup. Its major is unknown at the next check.
    await core.providers.settle();
    writeFileSync(agent, readFileSync(agent, 'utf8') + '# replaced\n');
    core.updates.firstDelay = () => 0;
    core.updates.start();
    const rows = await core.updates.check();
    expect(rows).toMatchObject([{ providerId: 'opencode', route: 'self', current: '1.0.0', latest: '1.2.0' }]);
    await waitFor(() => core.updates.current('opencode') === '1.2.0');
    expect(resolveLaunch(profile)?.executable).toBe(agent);
    expect(readFileSync(state, 'utf8')).toBe('1.2.0');
  }, 15000);

  test('the automatic check runs while another provider has a queued turn', async () => {
    const { client, state } = await start('command');
    const { core } = harness!;
    await client.call('settings.set', { autoUpdateHarnesses: true });
    const { threadId, accountId } = await echoThread(harness!, client);
    const release = holdAccountTurns(harness!, accountId);
    try {
      const turn = await client.call('turns.start', { threadId, prompt: 'queued' });
      core.updates.firstDelay = () => 0;
      core.updates.start();
      await waitFor(() => core.updates.current('update-fake') === '1.2.0');
      expect(core.journal.getTurn(turn.id)?.status).toBe('queued');
      expect(readFileSync(state, 'utf8')).toBe('1.2.0');
    } finally { release(); }
  }, 15000);

  test.each([true, false])('a headless restart checks a pending or previously absent agent (previously detected: %s)', async (detected) => {
    const { client, state } = await start('command');
    await client.call('settings.set', { autoUpdateHarnesses: true });
    if (!detected) harness!.core.updates.only = new Set();
    const readings = await client.call('providers.updates', { refresh: true });
    expect(readings.some(row => row.pending)).toBe(detected);
    const second = new Core({ dataDir: harness!.dataDir, token: newToken() });
    try {
      second.updates.only = new Set(['update-fake']);
      second.updates.refreshRestored();
      expect(second.updates.firstDelay()).toBe(10 * 60 * 1000);
      second.updates.firstDelay = () => 0;
      second.updates.start();
      await waitFor(() => second.updates.current('update-fake') === '1.2.0');
      expect(readFileSync(state, 'utf8')).toBe('1.2.0');
    } finally { await second.close(); }
  }, 15000);

  test.each(['automatic updates off', 'provider off', 'release skipped', 'program changed'])('an automatic update rechecks before releasing a busy agent: %s', async (change) => {
    const { client, state } = await start('command');
    const { core, dataDir } = harness!;
    core.settings.set({ autoUpdateHarnesses: true });
    const project = await client.call('projects.add', { path: dataDir, name: 'updates' });
    const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'busy' });
    core.threads.agentState.noteBackground(thread.id, [{ id: 'bg', kind: 'shell', description: 'CI', toolId: null, startedAt: Date.now() }]);
    core.updates.firstDelay = () => 0;
    core.updates.start();
    await client.next('providers.updatesChanged', list => list[0]?.waitingFor === 1);
    if (change === 'automatic updates off') core.settings.set({ autoUpdateHarnesses: false });
    if (change === 'provider off') await client.call('providers.setEnabled', { providerId: 'update-fake', enabled: false });
    if (change === 'release skipped') core.updates.skip('update-fake', '1.2.0');
    if (change === 'program changed') {
      const profile = profileFor(core.providers.require('update-fake'))!;
      profile.executable = [{ kind: 'file', value: join(dataDir, 'gone') }];
    }
    const owner = { providerId: thread.providerId, sessionGeneration: thread.sessionGeneration ?? 0, parentTurnId: null };
    if (change !== 'program changed') await waitFor(() => !core.updates.busy);
    core.threads.agentState.finishBackground(thread.id, 'bg', owner, 'completed');
    await waitFor(() => !core.updates.busy);
    expect(readFileSync(state, 'utf8')).toBe('1.0.0');
    expect((await core.updates.list())[0]?.state).not.toBe('failed');
  }, 15000);

  test('a restart shows the last reading without running the agent, and waits out the six hours', async () => {
    const { client } = await start('npm');
    const checked = only(await client.call('providers.updates', { refresh: true }));
    expect(checked).toMatchObject({ current: '1.0.0', latest: '1.1.0', pending: true });

    const second = new Core({ dataDir: harness!.dataDir, token: newToken() });
    try {
      let asked = 0;
      second.updates.npmLatest = async () => {
        asked += 1;
        return '1.1.0';
      };
      const [remembered] = await second.updates.list();
      expect(remembered).toMatchObject({ providerId: 'update-fake', current: '1.0.0', latest: '1.1.0', pending: true, state: 'idle' });
      expect(asked).toBe(0);
      expect(second.procs.liveCount('update:update-fake')).toBe(0);
      const delay = second.updates.firstDelay();
      expect(delay).toBeGreaterThan(5 * 60 * 60 * 1000);
      expect(delay).toBeLessThanOrEqual(6 * 60 * 60 * 1000);
      // Seven hours later the reading is stale, and the check comes after the usual ten minutes.
      expect(second.updates.firstDelay(Date.now() + 7 * 60 * 60 * 1000)).toBe(10 * 60 * 1000);
    } finally {
      await second.close();
    }
  });

  test.skipIf(process.platform === 'win32')('a kept reading of another copy of the agent is dropped, and read at the usual first check', async () => {
    let layout!: ReturnType<typeof npmLayout>;
    const { client } = await start('npm', 'update', undefined, (dataDir) => {
      layout = npmLayout(dataDir);
      return { kind: 'file', value: layout.link };
    });
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', latest: '1.1.0' });
    // The same path now leads to another copy, as `claude install` does to a link npm made.
    const native = join(harness!.dataDir, 'native-agent');
    writeFileSync(native, `#!/bin/sh\nexec '${process.execPath}' "$@"\n`);
    chmodSync(native, 0o755);
    rmSync(layout.link);
    symlinkSync(native, layout.link);

    const second = new Core({ dataDir: harness!.dataDir, token: newToken() });
    try {
      second.updates.refreshRestored();
      expect(await second.updates.list()).toEqual([]);
      expect(second.procs.liveCount('update:update-fake')).toBe(0);
      // The check a moment ago read the other copy: it no longer holds off the next one.
      expect(second.updates.firstDelay()).toBe(10 * 60 * 1000);
    } finally {
      await second.close();
    }
  });

  test('a version read whose launcher leaves a child on its pipes fails at its timeout with the whole tree gone', async () => {
    const { client } = await start('command', 'update', { FAKE_HANG: '1' });
    harness!.core.updates.versionTimeoutMs = 1000;
    const began = Date.now();
    const update = only(await client.call('providers.updates', { refresh: true }));
    expect(Date.now() - began).toBeLessThan(6000);
    expect(update).toMatchObject({ state: 'failed' });
    expect(update.message).toMatch(/did not answer `.*--version` within 1 s/);
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  }, 15000);
});
