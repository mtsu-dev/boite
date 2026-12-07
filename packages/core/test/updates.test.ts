import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, delimiter, dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, spyOn, test } from 'bun:test';
import type { HarnessUpdate } from '@boite/contracts';
import { DEFAULT_DELEGATION_CONFIG } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { Core } from '../src/core.ts';
import { newToken } from '../src/ids.ts';
import { npmInstallOf } from '../src/providers/npm.ts';
import { resolveCommand } from '../src/providers/resolve.ts';
import { forgetWhich } from '../src/providers/which.ts';
import { AptPackages } from '../src/providers/termux.ts';
import { inside, readVersion } from '../src/providers/updates.ts';
import { assertOneCopy } from '../src/providers/update-program.ts';
import { readSavedCatalog, saveCatalog } from '../src/providers/saved-catalogs.ts';
import { compareVersions } from '../src/providers/install-latest.ts';
import type { ServerUpdatePlatform } from '../src/server-update/types.ts';
import { holdAccountTurns, echoThread, startTestCore, waitFor } from './harness.ts';
import type { TestCore } from './harness.ts';
import { thrown } from './settle.ts';

const FAKE = fileURLToPath(new URL('./fixtures/update-agent.ts', import.meta.url));

let harness: TestCore | null = null;

afterEach(async () => {
  await harness?.stop();
  harness = null;
});

/** A candidate of the fixture's profile. */
type Candidate = { kind: 'path' | 'file' | 'npm'; value: string; major?: number };

/** A user descriptor whose updater is the fixture, reading its newest version the way `source` says. */
function writeDescriptor(
  dataDir: string,
  source: 'command' | 'npm' | 'none',
  updater: string,
  updateEnv?: Record<string, string>,
  program: Candidate | Candidate[] = { kind: 'path', value: 'bun' },
): string {
  const dir = join(dataDir, 'providers');
  mkdirSync(dir, { recursive: true });
  const state = join(dataDir, 'fake-version.txt');
  writeFileSync(state, '1.0.0');
  const profile = {
    detect: {},
    executable: Array.isArray(program) ? program : [{ ...program, ...(updateEnv === undefined ? {} : { updateEnv }) }],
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
      // An npm candidate is Pi's and ACP's alone: the update path never starts a turn.
      protocol: Array.isArray(program) && program.some((candidate) => candidate.kind === 'npm') ? 'pi' : 'echo',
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

/** A second prefix under `dir` whose `lib/node_modules` is a link to `layout`'s, with npm's relative link in its `bin`; returns that `bin`. */
function sharedPrefix(layout: ReturnType<typeof npmLayout>, dir: string): string {
  const other = join(dir, 'npm');
  for (const each of ['bin', 'lib']) mkdirSync(join(other, each), { recursive: true });
  symlinkSync(join(layout.prefix, 'lib', 'node_modules'), join(other, 'lib', 'node_modules'));
  symlinkSync('../lib/node_modules/@boite-test/fake-agent/bin/agent', join(other, 'bin', 'fake-agent'));
  return join(other, 'bin');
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
  program?: (dataDir: string) => Candidate | Candidate[],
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

  /** A self update of `fake-agent` in a first folder, with a second copy put first on PATH once `moves` says so of a reading between reloads. */
  async function updateMoved(moves: (answer: unknown) => boolean, then: (at: { dirs: string[]; saved: string }) => void = ({ dirs, saved }) => { process.env['PATH'] = [dirs[1], saved].join(delimiter); }, candidate?: (dirs: string[]) => Candidate): Promise<{ row: HarnessUpdate; state: string; log: string }> {
    const saved = process.env['PATH'] ?? '';
    const dirs = ['first', 'second'].map((name) => join(tmpdir(), `boite-update-copy-${process.pid}-${name}`));
    const log = join(tmpdir(), `boite-update-copy-${process.pid}.log`);
    try {
      rmSync(log, { force: true });
      for (const dir of dirs) {
        rmSync(dir, { recursive: true, force: true });
        mkdirSync(dir, { recursive: true });
        // Two copies, each its own program, each noting its runs.
        writeFileSync(join(dir, 'fake-agent'), `#!/bin/sh\necho ${basename(dir)} >> '${log}'\n'${process.execPath}' "$@"\n`);
        chmodSync(join(dir, 'fake-agent'), 0o755);
      }
      process.env['PATH'] = [dirs[0], saved].join(delimiter);
      const { client, state } = await start('command', 'update', undefined, () => candidate?.(dirs) ?? { kind: 'path', value: 'fake-agent' });
      expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', pending: true });
      const providers = harness!.core.providers;
      const betweenReloads = providers.betweenReloads.bind(providers);
      const move = (value: unknown): unknown => {
        if (moves(value)) { then({ dirs, saved }); forgetWhich(); }
        return value;
      };
      spyOn(providers, 'betweenReloads').mockImplementation(((read: () => unknown) => betweenReloads(() => {
        const answer = read();
        return answer instanceof Promise ? answer.then(move) : move(answer);
      })) as typeof providers.betweenReloads);
      const done = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed' || (list[0]?.state === 'idle' && list[0]?.current !== '1.0.0'), 20000);
      await client.call('providers.update', { providerId: 'update-fake' });
      const row = only(await done);
      return { row, state: readFileSync(state, 'utf8'), log: readFileSync(log, 'utf8') };
    } finally {
      process.env['PATH'] = saved;
      for (const dir of dirs) rmSync(dir, { recursive: true, force: true });
      rmSync(log, { force: true });
    }
  }

  /** True of the second copy an update names between reloads: the one right before it starts its updater. */
  function secondNamed(): (answer: unknown) => boolean {
    let named = 0;
    return (answer) => answer !== null && typeof answer === 'object' && 'found' in answer && ++named === 2;
  }

  test.skipIf(process.platform === 'win32')('an updater starts the copy the agent\'s descriptor names when it starts, not one an older descriptor\'s link now leads to', async () => {
    // The descriptor named a link of the user's to the first copy; a reload names that copy outright, and the link moves to the second.
    const alias = join(tmpdir(), `boite-update-copy-${process.pid}-alias`);
    rmSync(alias, { force: true });
    try {
      const { row, log } = await updateMoved(secondNamed(), ({ dirs }) => {
        const descriptor = harness!.core.providers.require('update-fake');
        const profile = { ...descriptor.profiles.linux!, executable: [{ kind: 'file' as const, value: join(dirs[0]!, 'fake-agent') }] };
        Object.assign(descriptor, { profiles: { windows: profile, linux: profile, macos: profile } });
        rmSync(alias);
        symlinkSync(join(dirs[1]!, 'fake-agent'), alias);
      }, (dirs) => {
        symlinkSync(join(dirs[0]!, 'fake-agent'), alias);
        return { kind: 'file', value: alias };
      });
      expect(row).toMatchObject({ state: 'idle', current: '1.2.0' });
      expect(log).not.toContain('second');
    } finally {
      rmSync(alias, { force: true });
    }
  });

  test.skipIf(process.platform === 'win32')('npm does not start once the agent was turned off after its update named its copy', async () => {
    let layout!: ReturnType<typeof npmLayout>;
    const { client } = await start('npm', 'update', undefined, (dataDir) => {
      layout = npmLayout(dataDir);
      return { kind: 'file', value: layout.link };
    });
    const calls = join(harness!.dataDir, 'npm-calls.txt');
    const cli = join(harness!.dataDir, 'npm-cli.js');
    writeFileSync(cli, `require('node:fs').appendFileSync(${JSON.stringify(calls)}, 'npm\\n');`);
    harness!.core.updates.npmCli = () => ({ executable: process.execPath, script: cli });
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', latest: '1.1.0' });
    const providers = harness!.core.providers;
    const betweenReloads = providers.betweenReloads.bind(providers);
    const summary = providers.summary.bind(providers);
    const named = secondNamed();
    spyOn(providers, 'betweenReloads').mockImplementation(((read: () => unknown) => betweenReloads(() => {
      const answer = read();
      if (named(answer)) spyOn(providers, 'summary').mockImplementation((id) => { const real = summary(id); return real === undefined || id !== 'update-fake' ? real : { ...real, enabled: false }; });
      return answer;
    })) as typeof providers.betweenReloads);
    const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 20000);
    await client.call('providers.update', { providerId: 'update-fake' });
    expect(only(await failed).message).toContain('was turned off');
    expect(existsSync(calls)).toBe(false);
  });

  test.skipIf(process.platform === 'win32')('an updater starts only on the copy its update was asked for: a reload that moved the agent to another copy since fails it with nothing run', async () => {
    // Right after the update has named its copy (the second time it names one between reloads), a reload puts another first.
    const { row, state } = await updateMoved(secondNamed());
    expect(row).toMatchObject({ state: 'failed', current: '1.0.0' });
    expect(row.message).toContain('check again');
    expect(state).toBe('1.0.0');
  });

  test.skipIf(process.platform === 'win32')('an update\'s reading is not recorded once a reload has moved the agent to another copy since it was read', async () => {
    // Right after the reading once the updater ran, a reload puts another copy first.
    const { row, state } = await updateMoved((answer) => Array.isArray(answer) && answer.length === 2 && typeof answer[1] === 'object' && answer[1] !== null && 'found' in answer[1]);
    expect(state).toBe('1.2.0');
    expect(row.state).toBe('failed');
    expect(row.message).toContain('was updated, but another copy runs now: check again');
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

  // `toolsFirst`: a relative entry before the wrapper holds another copy in the data folder the updater starts in, not
  // where the core looked the agent up: the wrapper the core picked still runs the npm install, which is what is updated.
  for (const toolsFirst of [false, true]) test.skipIf(!unixUser)(toolsFirst ? 'an npm install behind a wrapper the core picked past a relative entry is updated into its own prefix, though that entry holds another copy where the updater starts' : 'an npm install behind a wrapper first on PATH is updated into its own prefix, through the wrapper', async () => {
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
        process.env['PATH'] = [...(toolsFirst ? ['tools'] : []), wrappers, dirname(layout.link), saved.PATH].join(delimiter);
        if (toolsFirst) {
          mkdirSync(join(dataDir, 'tools'), { recursive: true });
          writeFileSync(join(dataDir, 'tools', 'fake-agent'), '#!/bin/sh\nexit 3\n');
          chmodSync(join(dataDir, 'tools', 'fake-agent'), 0o755);
        }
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

  /** Asks an update while a turn holds the agent, then moves PATH as a reload would: the update must not run. */
  /** `said` null: the update goes on, by npm, which records the prefix it was given. */
  async function movedWhileWaiting(after: (first: string, second: string, saved: string) => string, said: string | null, shared = false, homeLink = false, candidate?: (dataDir: string, first: string) => Candidate): Promise<void> {
    const saved = process.env['PATH'] ?? '';
    let first = '', second = '';
    try {
      const { client, state } = await start(said === null ? 'npm' : 'command', 'update-gated', undefined, (dataDir) => {
        const layout = npmLayout(dataDir);
        first = dirname(layout.link);
        // `shared`: the second prefix's `lib/node_modules` is a link to the first's, so both run one program.
        second = shared ? sharedPrefix(layout, join(dataDir, 'other')) : dirname(npmLayout(join(dataDir, 'other')).link);
        // `homeLink`: PATH reaches the agent through a link of the user's own, `~/bin/fake-agent` to the first prefix's.
        if (homeLink) {
          mkdirSync(join(dataDir, 'home-bin'), { recursive: true });
          symlinkSync(layout.link, join(dataDir, 'home-bin', 'fake-agent'));
        }
        process.env['PATH'] = [...(homeLink ? [join(dataDir, 'home-bin')] : []), first, saved].join(delimiter);
        return candidate?.(dataDir, first) ?? { kind: 'path', value: 'fake-agent' };
      });
      const prefixes = join(harness!.dataDir, 'npm-prefixes.txt');
      const cli = join(harness!.dataDir, 'npm-cli.js');
      writeFileSync(cli, [
        "const { appendFileSync, writeFileSync } = require('node:fs');",
        `appendFileSync(${JSON.stringify(prefixes)}, String(process.env.npm_config_prefix) + '\\n');`,
        `writeFileSync(${JSON.stringify(state)}, process.argv.at(-1).split('@').at(-1));`,
      ].join('\n'));
      if (said === null) harness!.core.updates.npmCli = () => ({ executable: process.execPath, script: cli });
      await client.call('providers.updates', { refresh: true });
      const project = await client.call('projects.add', { path: harness!.dataDir, name: 'updates' });
      const account = await client.call('accounts.add', { providerId: 'update-fake', label: 'Fake', useDefaultLocation: true });
      const thread = await client.call('threads.create', { projectId: project.id, providerId: 'update-fake', accountId: account.id, title: 'busy' });
      const running = toolRunning(thread.id);
      await client.call('turns.start', { threadId: thread.id, prompt: '[tool:1500]done' });
      await running;
      expect((await client.call('providers.update', { providerId: 'update-fake' })).waitingFor).toBe(1);
      process.env['PATH'] = after(first, second, saved);
      forgetWhich();
      const ended = only(await client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed' || (list[0]?.state === 'idle' && list[0]?.current === '1.1.0'), 20000));
      if (said === null) {
        expect(ended).toMatchObject({ state: 'idle', current: '1.1.0', message: null });
        expect(readFileSync(prefixes, 'utf8').trim().split('\n')).toEqual([dirname(first)]);
        return;
      }
      expect(ended.message).toContain(said);
      expect(existsSync(`${state}.running`)).toBe(false);
      expect(readFileSync(state, 'utf8')).toBe('1.0.0');
    } finally {
      process.env['PATH'] = saved;
    }
  }

  test('an update that waited on a turn does not run when the agent now runs from another copy', async () => {
    // A reload made another install the one that runs, as a Node manager's new default does.
    await movedWhileWaiting((first, second, saved) => [second, first, saved].join(delimiter), 'the update was asked for: check again');
  }, 30000);

  test('an update that waited on a turn does not run when another prefix sharing its lib/node_modules now holds the agent', async () => {
    // One program, two prefixes: npm would write the links of the prefix asked for, not the one that now runs.
    await movedWhileWaiting((first, second, saved) => [second, first, saved].join(delimiter), 'the update was asked for: check again', true);
  }, 30000);

  test('an update that waited on a turn does not run when the user\'s own link to the agent now points into another prefix sharing its lib/node_modules', async () => {
    // PATH and both real paths stay the same: only the link, read when the update was asked for, names the prefix.
    await movedWhileWaiting((first, second, saved) => {
      const link = join(dirname(dirname(first)), 'home-bin', 'fake-agent');
      rmSync(link);
      symlinkSync(join(second, 'fake-agent'), link);
      return [dirname(link), first, saved].join(delimiter);
    }, 'the update was asked for: check again', true, true);
  }, 30000);

  test('an update that waited on a turn installs into the prefix it was asked for when the user\'s link now points elsewhere and that copy comes first by another path', async () => {
    await movedWhileWaiting((first, second, saved) => {
      const link = join(dirname(dirname(first)), 'home-bin', 'fake-agent');
      rmSync(link);
      symlinkSync(join(second, 'fake-agent'), link);
      return [first, dirname(link), saved].join(delimiter);
    }, null, true, true);
  }, 30000);

  test('an update that waited on a turn does not run when the prefix, named through a link of its own, now leads to another prefix sharing its lib/node_modules', async () => {
    // Pi's package with no command link, under npm's configured prefix `active`, a link: its path and real path stay the same.
    let active = '';
    await movedWhileWaiting((first, second, saved) => {
      rmSync(active);
      symlinkSync(dirname(second), active);
      return [first, saved].join(delimiter);
    }, 'the update was asked for: check again', true, false, (dataDir, first) => {
      active = join(dataDir, 'active');
      symlinkSync(dirname(first), active);
      return { kind: 'file', value: join(active, 'lib', 'node_modules', '@boite-test', 'fake-agent', 'bin', 'agent') };
    });
  }, 30000);

  test.skipIf(process.platform === 'win32')('a check asked during a reload that will fail reads and records the copy PATH holds once it is put back', async () => {
    const saved = process.env['PATH'] ?? '';
    let own = '', other = '';
    try {
      const { client } = await start('npm', 'update', undefined, (dataDir) => {
        own = dirname(npmLayout(dataDir).link);
        // The copy the reload puts first, another release.
        other = join(dataDir, 'other-bin');
        mkdirSync(other, { recursive: true });
        writeFileSync(join(other, 'fake-agent'), '#!/bin/sh\necho 2.0.0\n');
        chmodSync(join(other, 'fake-agent'), 0o755);
        process.env['PATH'] = [own, saved].join(delimiter);
        return { kind: 'path', value: 'fake-agent' };
      });
      let open = false;
      let go!: () => void;
      const gate = new Promise<void>((resolve) => { go = resolve; });
      harness!.core.providers.attachPublished(() => gate, () => open);
      process.env['PATH'] = [other, own, saved].join(delimiter);
      forgetWhich();
      setTimeout(() => { process.env['PATH'] = [own, saved].join(delimiter); forgetWhich(); open = true; go(); }, 1500);
      expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', latest: '1.1.0', state: 'idle' });
    } finally {
      process.env['PATH'] = saved;
    }
  }, 30000);

  test.skipIf(process.platform === 'win32')('a check whose copy a reload moves to another prefix sharing its package while it reads records nothing for the copy now named', async () => {
    const saved = process.env['PATH'] ?? '';
    let first = '', other = '', hold = '', reading = '';
    try {
      const { client } = await start('npm', 'update', undefined, (dataDir) => {
        const layout = npmLayout(dataDir);
        first = dirname(layout.link);
        other = sharedPrefix(layout, join(dataDir, 'other'));
        hold = join(dataDir, 'hold');
        reading = join(dataDir, 'reading');
        // One package, two prefixes: run through the other prefix's link it reports 2.0.0, through the first 1.0.0,
        // once `hold` is gone.
        writeFileSync(join(layout.scope, 'fake-agent', 'bin', 'agent'), `#!/bin/sh\ncase "$0" in */other/*) echo 2.0.0; exit 0;; esac\nif [ -e '${hold}' ]; then : > '${reading}'; fi\nwhile [ -e '${hold}' ]; do sleep 0.05; done\necho 1.0.0\n`);
        process.env['PATH'] = [first, saved].join(delimiter);
        return { kind: 'path', value: 'fake-agent' };
      });
      writeFileSync(hold, '');
      const checked = client.call('providers.updates', { refresh: true });
      await waitFor(() => existsSync(reading), 10000);
      // A reload that settled while the first prefix was read: the other prefix comes first now.
      process.env['PATH'] = [other, first, saved].join(delimiter);
      forgetWhich();
      rmSync(hold);
      expect((await checked).map((update) => update.current)).not.toContain('1.0.0');
      expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '2.0.0', state: 'idle' });
    } finally {
      process.env['PATH'] = saved;
    }
  }, 30000);

  test.skipIf(process.platform === 'win32')('an update asked by hand once a reload moved the agent to another prefix sharing its package reads that prefix\'s copy again', async () => {
    const saved = process.env['PATH'] ?? '';
    let first = '', other = '';
    try {
      const { client } = await start('npm', 'update', undefined, (dataDir) => {
        const layout = npmLayout(dataDir);
        first = dirname(layout.link);
        other = sharedPrefix(layout, join(dataDir, 'other'));
        // One package, two prefixes: through the first prefix's link it reports the newest release, through the other's 1.0.0.
        writeFileSync(join(layout.scope, 'fake-agent', 'bin', 'agent'), '#!/bin/sh\ncase "$0" in */other/*) echo 1.0.0;; *) echo 1.1.0;; esac\n');
        process.env['PATH'] = [first, saved].join(delimiter);
        return { kind: 'path', value: 'fake-agent' };
      });
      expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.1.0', latest: '1.1.0', state: 'idle' });
      // A reload settled with the other prefix first: the reading of the first one does not stand for it.
      process.env['PATH'] = [other, first, saved].join(delimiter);
      forgetWhich();
      const calls = join(harness!.dataDir, 'npm-calls.txt');
      const cli = join(harness!.dataDir, 'npm-cli.js');
      writeFileSync(cli, `require('node:fs').appendFileSync(${JSON.stringify(calls)}, process.argv.at(-1) + '\\n');\n`);
      harness!.core.updates.npmCli = () => ({ executable: process.execPath, script: cli });
      const answer = await client.call('providers.update', { providerId: 'update-fake' }).then(() => 'started', (error: unknown) => String(error));
      expect(answer).not.toContain('already on its newest known version');
      await waitFor(() => existsSync(calls), 10000);
      expect(readFileSync(calls, 'utf8')).toContain('@boite-test/fake-agent@1.1.0');
      await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0, 20000);
    } finally {
      process.env['PATH'] = saved;
    }
  }, 30000);

  test.skipIf(process.platform === 'win32')('a check that fails on the copy a reload moved to another prefix sharing the package keeps none of the version read in the first', async () => {
    const saved = process.env['PATH'] ?? '';
    let first = '', other = '';
    try {
      const { client } = await start('npm', 'update', undefined, (dataDir) => {
        const layout = npmLayout(dataDir);
        first = dirname(layout.link);
        other = sharedPrefix(layout, join(dataDir, 'other'));
        // One package, two prefixes: through the first prefix's link it reports the newest release, through the other's nothing.
        writeFileSync(join(layout.scope, 'fake-agent', 'bin', 'agent'), '#!/bin/sh\ncase "$0" in */other/*) echo no version here;; *) echo 1.1.0;; esac\n');
        process.env['PATH'] = [first, saved].join(delimiter);
        return { kind: 'path', value: 'fake-agent' };
      });
      expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.1.0', state: 'idle' });
      process.env['PATH'] = [other, first, saved].join(delimiter);
      forgetWhich();
      const row = only(await client.call('providers.updates', { refresh: true }));
      expect(row).toMatchObject({ state: 'failed', failedPhase: 'check' });
      expect(row.current).not.toBe('1.1.0');
    } finally {
      process.env['PATH'] = saved;
    }
  }, 30000);

  test.skipIf(process.platform === 'win32')('a failed row read again before an update asked by hand reads the copy PATH holds once a reload that fails puts it back', async () => {
    const saved = process.env['PATH'] ?? '';
    let own = '', other = '';
    try {
      const { client, state } = await start('npm', 'update', undefined, (dataDir) => {
        own = dirname(npmLayout(dataDir).link);
        // The copy the reload puts first, already on the newest release.
        other = join(dataDir, 'other-bin');
        mkdirSync(other, { recursive: true });
        writeFileSync(join(other, 'fake-agent'), '#!/bin/sh\necho 1.1.0\n');
        chmodSync(join(other, 'fake-agent'), 0o755);
        process.env['PATH'] = [own, saved].join(delimiter);
        return { kind: 'path', value: 'fake-agent' };
      });
      writeFileSync(state, 'no version here');
      expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ state: 'failed', failedPhase: 'check' });
      writeFileSync(state, '1.0.0');
      const calls = join(harness!.dataDir, 'npm-calls.txt');
      const cli = join(harness!.dataDir, 'npm-cli.js');
      writeFileSync(cli, `require('node:fs').appendFileSync(${JSON.stringify(calls)}, process.argv.at(-1) + '\\n'); require('node:fs').writeFileSync(${JSON.stringify(state)}, '1.1.0');`);
      harness!.core.updates.npmCli = () => ({ executable: process.execPath, script: cli });
      // A reload starts once the update has named its copy, puts the other copy first and fails 1.5 s later.
      const providers = harness!.core.providers;
      const between = providers.betweenReloads.bind(providers);
      let armed = true;
      providers.betweenReloads = (async (write: () => unknown) => {
        const out = await between(write);
        if (armed) {
          armed = false;
          let open = false;
          let go!: () => void;
          const gate = new Promise<void>((resolve) => { go = resolve; });
          providers.attachPublished(() => gate, () => open);
          process.env['PATH'] = [other, own, saved].join(delimiter);
          forgetWhich();
          setTimeout(() => { process.env['PATH'] = [own, saved].join(delimiter); forgetWhich(); open = true; go(); }, 1500);
        }
        return out;
      }) as typeof providers.betweenReloads;
      const asked = await client.call('providers.update', { providerId: 'update-fake' });
      expect(asked.current).not.toBe('1.1.0');
      await waitFor(() => existsSync(calls), 20000);
      expect(readFileSync(calls, 'utf8').trim()).toBe('@boite-test/fake-agent@1.1.0');
    } finally {
      process.env['PATH'] = saved;
    }
  }, 30000);

  test('a relative or empty PATH entry decides a launcher\'s copy only between the launcher\'s folder and the copy\'s', () => {
    const launched = { shown: '/opt/early/fake-agent', found: '/opt/npm/bin/fake-agent' };
    expect(() => assertOneCopy('Fake', launched, ['', '/opt/early', '/opt/npm/bin'].join(delimiter))).not.toThrow();
    expect(() => assertOneCopy('Fake', launched, ['/opt/early', '/opt/npm/bin', ''].join(delimiter))).not.toThrow();
    expect(() => assertOneCopy('Fake', launched, ['/opt/early', 'tools', '/opt/npm/bin'].join(delimiter))).toThrow(/relative or empty entry/);
    expect(() => assertOneCopy('Fake', launched, ['/opt/early', ''].join(delimiter))).toThrow(/relative or empty entry/);
    expect(() => assertOneCopy('Fake', { shown: launched.found, found: launched.found }, ['/opt/npm/bin', 'tools'].join(delimiter))).not.toThrow();
  });

  test('an update that waited on a turn does not run when the agent is no longer found', async () => {
    // The new default Node holds no copy of the agent.
    await movedWhileWaiting((_first, _second, saved) => saved, 'is no longer found where the update was asked for');
  }, 30000);

  /**
   * An npm update held until `during` has changed where the agent resolves, as a reload does; `broken` makes the
   * release installed under the first prefix not start. Returns the failed row and the npm calls.
   */
  async function npmChangedDuring(during: (at: { first: string; other: string; early: string; saved: string }) => void | (() => Promise<void>) | Promise<void>, broken: boolean, release: { anyIdle?: boolean; prints?: string; major?: number; moves?: boolean; helperOnly?: boolean; unlinks?: boolean; noBinLinks?: boolean; npmCandidate?: boolean; fileCandidate?: boolean; linkedModules?: boolean; heldReload?: boolean; sharedOther?: boolean; otherFile?: boolean; otherPackageFile?: boolean; active?: boolean; activeAlias?: boolean; innerLink?: boolean; binDirLink?: boolean; aliasDir?: boolean; brokenScript?: string; ownThenAlias?: boolean } = {}): Promise<{ update: HarnessUpdate; calls: string[]; prefixes: string[] }> {
    const saved = process.env['PATH'] ?? '';
    let layout!: ReturnType<typeof npmLayout>;
    let other = '', early = '';
    try {
      const { client, state } = await start('npm', 'update', undefined, (dataDir) => {
        layout = npmLayout(dataDir);
        // `sharedOther`: the other prefix runs this one's package through a link to its `lib/node_modules`.
        other = release.sharedOther === true ? sharedPrefix(layout, join(dataDir, 'other')) : dirname(npmLayout(join(dataDir, 'other')).link);
        // A folder already on PATH that holds no copy yet, as a manager's shim folder can.
        early = join(dataDir, 'early');
        mkdirSync(early, { recursive: true });
        process.env['PATH'] = [early, dirname(layout.link), saved].join(delimiter);
        const own: Candidate = { kind: 'path', value: 'fake-agent', ...(release.major === undefined ? {} : { major: release.major }) };
        // Pi's profile also runs the script the package declares, with no link needed.
        // An ACP profile may name the package's file outright, behind a command only another copy provides.
        // The prefix's `lib/node_modules` a link to another disk: only the link npm wrote names the prefix.
        if (release.linkedModules === true) {
          const modules = join(layout.prefix, 'lib', 'node_modules');
          renameSync(modules, join(dataDir, 'srv-modules'));
          symlinkSync(join(dataDir, 'srv-modules'), modules);
        }
        // `otherFile`: after the agent's own command, a `file` candidate names the other prefix's.
        if (release.otherFile === true) return [own, { kind: 'file', value: join(other, 'fake-agent') }];
        // `otherPackageFile`: after the agent's own command, a `file` candidate names the script of the other prefix's package.
        if (release.otherPackageFile === true) return [own, { kind: 'file', value: join(dirname(other), 'lib', 'node_modules', '@boite-test', 'fake-agent', 'bin', 'agent') }];
        // `active`: the package named under npm's configured prefix `active`, a link to the first prefix.
        if (release.active === true) {
          symlinkSync(layout.prefix, join(dataDir, 'active'));
          const script = join(dataDir, 'active', 'lib', 'node_modules', '@boite-test', 'fake-agent', 'bin', 'agent');
          // `activeAlias`: the candidate is a link of the user's to that file.
          if (release.activeAlias !== true) return { kind: 'file', value: script };
          // `aliasDir`: the user's link is to the package's `bin` folder, the candidate the file named through it.
          if (release.aliasDir === true) {
            symlinkSync(dirname(script), join(dataDir, 'cli-bin'));
            return { kind: 'file', value: join(dataDir, 'cli-bin', 'agent') };
          }
          symlinkSync(script, join(dataDir, 'cli'));
          return { kind: 'file', value: join(dataDir, 'cli') };
        }
        // `ownThenAlias`: after the agent's own command, a link of the user's to the script of the first prefix's package.
        if (release.ownThenAlias === true) {
          symlinkSync(join(layout.scope, 'fake-agent', 'bin', 'agent'), join(dataDir, 'cli'));
          return [own, { kind: 'file', value: join(dataDir, 'cli') }];
        }
        if (release.fileCandidate === true) return [{ kind: 'path', value: 'other-agent' }, { kind: 'file', value: join(layout.scope, 'fake-agent', 'bin', 'agent') }];
        return release.npmCandidate === true ? [own, { kind: 'npm', value: '@boite-test/fake-agent#fake-agent' }] : own;
      });
      const program = join(layout.scope, 'fake-agent', 'bin', 'agent');
      const moved = join(layout.scope, 'fake-agent', 'dist', 'agent');
      const script = readFileSync(program, 'utf8');
      // `innerLink`: the command is a link inside the package to `lib/old.js`, which the new release replaces with `lib/new.js`.
      const inner = (name: string): string => join(layout.scope, 'fake-agent', 'lib', name);
      if (release.innerLink === true) {
        mkdirSync(dirname(inner('old.js')), { recursive: true });
        renameSync(program, inner('old.js'));
        symlinkSync('../lib/old.js', program);
      }
      // `binDirLink`: the package's `bin` is a link to `dist/v1`, which the new release replaces with `dist/v2`.
      const dist = (name: string): string => join(layout.scope, 'fake-agent', 'dist', name);
      if (release.binDirLink === true) {
        mkdirSync(join(layout.scope, 'fake-agent', 'dist'), { recursive: true });
        renameSync(dirname(program), dist('v1'));
        symlinkSync('dist/v1', dirname(program));
      }
      const calls = join(harness!.dataDir, 'npm-calls.txt');
      const prefixes = join(harness!.dataDir, 'npm-prefixes.txt');
      const gate = join(harness!.dataDir, 'npm-go');
      const cli = join(harness!.dataDir, 'npm-cli.js');
      // npm installs into the first prefix and holds until the test has moved things; 1.0.0 is the release put back.
      writeFileSync(cli, [
        "const { appendFileSync, chmodSync, existsSync, writeFileSync } = require('node:fs');",
        `appendFileSync(${JSON.stringify(calls)}, process.argv.at(-1) + '\\n');`,
        `appendFileSync(${JSON.stringify(prefixes)}, String(process.env.npm_config_prefix) + '\\n');`,
        "const version = process.argv.at(-1).split('@').at(-1);",
        `if (version === '1.1.0') while (!existsSync(${JSON.stringify(gate)})) Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 20);`,
        `writeFileSync(${JSON.stringify(state)}, version === '1.1.0' ? ${JSON.stringify(release.prints ?? '1.1.0')} : version);`,
        `writeFileSync(${JSON.stringify(program)}, version === '1.1.0' && ${broken} ? ${JSON.stringify(release.brokenScript ?? '#!/bin/sh\nexit 3\n')} : ${JSON.stringify(script)});`,
        `chmodSync(${JSON.stringify(program)}, 0o755);`,
        // A release that moves its command within the package: the old file goes, the link follows the manifest.
        // A release that drops the profile's command and keeps only a helper that answers `--version` too.
        ...(release.helperOnly === true ? [
          "const { rmSync: drop, symlinkSync: link } = require('node:fs');",
          `const helper = ${JSON.stringify(join(layout.scope, 'fake-agent', 'bin', 'helper'))};`,
          `if (version === '1.1.0') { writeFileSync(helper, ${JSON.stringify(script)}); chmodSync(helper, 0o755); drop(${JSON.stringify(program)}); drop(${JSON.stringify(layout.link)}); link(helper, ${JSON.stringify(join(dirname(layout.link), 'fake-helper'))}); writeFileSync(${JSON.stringify(join(layout.scope, 'fake-agent', 'package.json'))}, JSON.stringify({ name: '@boite-test/fake-agent', bin: { 'fake-helper': 'bin/helper' } })); }`,
          `if (version === '1.0.0' && !existsSync(${JSON.stringify(layout.link)})) link(${JSON.stringify(program)}, ${JSON.stringify(layout.link)});`,
        ] : []),
        // A release installed with `--no-bin-links`: no link, the manifest still declares the command, a JavaScript file
        // the prefix's Node (here Bun) runs.
        ...(release.noBinLinks === true ? [
          "const { rmSync: nolink, symlinkSync: nodeLink } = require('node:fs');",
          `if (version === '1.1.0') { nolink(${JSON.stringify(layout.link)}); writeFileSync(${JSON.stringify(program)}, ${JSON.stringify("const run = require('node:child_process').spawnSync(process.execPath, process.argv.slice(2), { stdio: 'inherit' }); process.exit(run.status ?? 1);\n")}); writeFileSync(${JSON.stringify(join(layout.scope, 'fake-agent', 'package.json'))}, JSON.stringify({ name: '@boite-test/fake-agent', bin: { 'fake-agent': 'bin/agent' } })); if (!existsSync(${JSON.stringify(join(dirname(layout.link), 'node'))})) nodeLink(process.execPath, ${JSON.stringify(join(dirname(layout.link), 'node'))}); }`,
        ] : []),
        // A release that drops the command's link and leaves its old file in the package.
        ...(release.unlinks === true ? [
          "const { rmSync: unlink, symlinkSync: relink } = require('node:fs');",
          `if (version === '1.1.0') { unlink(${JSON.stringify(layout.link)}); writeFileSync(${JSON.stringify(join(layout.scope, 'fake-agent', 'package.json'))}, JSON.stringify({ name: '@boite-test/fake-agent', bin: {} })); }`,
          `if (version === '1.0.0' && !existsSync(${JSON.stringify(layout.link)})) relink(${JSON.stringify(program)}, ${JSON.stringify(layout.link)});`,
        ] : []),
        ...(release.innerLink === true ? [
          "const { rmSync: dropOld, symlinkSync: linkNew, writeFileSync: writeNew } = require('node:fs');",
          `if (version === '1.1.0') { writeNew(${JSON.stringify(inner('new.js'))}, ${JSON.stringify(script)}); chmodSync(${JSON.stringify(inner('new.js'))}, 0o755); dropOld(${JSON.stringify(program)}); linkNew('../lib/new.js', ${JSON.stringify(program)}); dropOld(${JSON.stringify(inner('old.js'))}); }`,
        ] : []),
        ...(release.binDirLink === true ? [
          "const { mkdirSync: makeDir, rmSync: dropDir, symlinkSync: linkDir, writeFileSync: writeIn } = require('node:fs');",
          `if (version === '1.1.0') { makeDir(${JSON.stringify(dist('v2'))}, { recursive: true }); writeIn(${JSON.stringify(join(dist('v2'), 'agent'))}, ${JSON.stringify(script)}); chmodSync(${JSON.stringify(join(dist('v2'), 'agent'))}, 0o755); dropDir(${JSON.stringify(dirname(program))}); linkDir('dist/v2', ${JSON.stringify(dirname(program))}); dropDir(${JSON.stringify(dist('v1'))}, { recursive: true }); }`,
        ] : []),
        ...(release.moves === true ? [
          "const { mkdirSync, renameSync, rmSync, symlinkSync } = require('node:fs');",
          `if (version === '1.1.0') { mkdirSync(${JSON.stringify(dirname(moved))}, { recursive: true }); renameSync(${JSON.stringify(program)}, ${JSON.stringify(moved)}); rmSync(${JSON.stringify(layout.link)}); symlinkSync(${JSON.stringify(moved)}, ${JSON.stringify(layout.link)}); writeFileSync(${JSON.stringify(join(layout.scope, 'fake-agent', 'package.json'))}, JSON.stringify({ name: '@boite-test/fake-agent', bin: { 'fake-agent': 'dist/agent' } })); }`,
        ] : []),
      ].join('\n'));
      harness!.core.updates.npmCli = () => ({ executable: process.execPath, script: cli });
      expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', latest: '1.1.0', pending: true });
      // `anyIdle`: the update ends idle at any version, once it has run.
      let updating = false;
      const failed = client.next('providers.updatesChanged', (list) => {
        updating ||= list[0]?.state === 'updating';
        return list[0]?.state === 'failed' || (list[0]?.state === 'idle' && (list[0]?.current === '1.1.0' || (release.anyIdle === true && updating)));
      }, 30000);
      // A reload under way has put another copy first on PATH, and will put the old PATH back when it fails.
      let reopen = (): void => {};
      if (release.heldReload === true) {
        let open = false;
        let go!: () => void;
        const gate = new Promise<void>((resolve) => { go = resolve; });
        harness!.core.providers.attachPublished(() => gate, () => open);
        const kept = process.env['PATH'];
        process.env['PATH'] = [other, saved].join(delimiter);
        forgetWhich();
        reopen = () => { process.env['PATH'] = kept; forgetWhich(); open = true; go(); };
      }
      const asked = client.call('providers.update', { providerId: 'update-fake' });
      if (release.heldReload === true) {
        await Bun.sleep(400);
        expect(existsSync(calls)).toBe(false);
        reopen();
      }
      await asked;
      await waitFor(() => existsSync(calls));
      // A promise is awaited while npm still holds; a function runs once npm goes on.
      const later = during({ first: dirname(layout.link), other, early, saved });
      if (later instanceof Promise) await later;
      forgetWhich();
      writeFileSync(gate, '');
      if (typeof later === 'function') await later();
      const update = only(await failed);
      await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
      return { update, calls: readFileSync(calls, 'utf8').trim().split('\n'), prefixes: readFileSync(prefixes, 'utf8').trim().split('\n') };
    } finally {
      process.env['PATH'] = saved;
    }
  }

  test.skipIf(process.platform === 'win32')('a prefix named through a link of its own that leads to another prefix once npm has started keeps the check and the put-back in the prefix npm was given', async () => {
    // npm's configured prefix `active` leads to the other prefix once npm runs: the release npm wrote into the first one
    // does not start, and is put back there; the other prefix is not npm's to touch.
    let first = '';
    const repoint = ({ other }: { other: string }) => {
      const active = join(harness!.dataDir, 'active');
      first = realpathSync(active);
      rmSync(active);
      symlinkSync(dirname(other), active);
    };
    const broken = await npmChangedDuring(repoint, true, { active: true });
    expect(broken.prefixes).toEqual([first, first]);
    expect(broken.calls).toEqual(['@boite-test/fake-agent@1.1.0', '@boite-test/fake-agent@1.0.0']);
    expect(broken.update.message).toContain(`left Fake updating agent unable to start (the program that answers is not in ${first}`);
    expect(broken.update.message).toContain('Boite put back 1.0.0');
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release that starts in the prefix npm was given is kept when that prefix\'s link now leads to another', async () => {
    let first = '';
    const fine = await npmChangedDuring(({ other }) => {
      const active = join(harness!.dataDir, 'active');
      first = realpathSync(active);
      rmSync(active);
      symlinkSync(dirname(other), active);
    }, false, { active: true });
    expect(fine.prefixes).toEqual([first]);
    expect(fine.update.message).toContain(`installed into ${first}, where it starts, but Fake updating agent now runs from another copy: check again`);
    expect(fine.update.skipped ?? null).toBeNull();
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release that starts is kept when a reload during npm names the same copy outright and the link the update was asked through is gone', async () => {
    const fine = await npmChangedDuring(() => {
      const descriptor = harness!.core.providers.require('update-fake');
      const script = join(harness!.dataDir, 'active', 'lib', 'node_modules', '@boite-test', 'fake-agent', 'bin', 'agent');
      const profile = { ...descriptor.profiles.linux!, executable: [{ kind: 'file' as const, value: script }] };
      Object.assign(descriptor, { profiles: { windows: profile, linux: profile, macos: profile } });
      rmSync(join(harness!.dataDir, 'cli'));
    }, false, { active: true, activeAlias: true });
    expect(fine.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
    expect(fine.update).toMatchObject({ state: 'idle', current: '1.1.0', message: null });
    expect(fine.update.skipped ?? null).toBeNull();
  }, 60000);

  test.skipIf(process.platform === 'win32')('a broken release is put back when a link of the user\'s to it is repointed at another prefix\'s copy while the release is asked by its own command', async () => {
    // PATH answers with the other prefix's copy; the release fails by its own command, and that start (run in the data
    // folder) repoints the user's link at the other prefix's copy, which answers.
    const repoint = "#!/bin/sh\nrm -f cli\nln -s other/npm/lib/node_modules/@boite-test/fake-agent/bin/agent cli\nexit 3\n";
    const broken = await npmChangedDuring(({ other, early, first, saved }) => {
      process.env['PATH'] = [other, early, first, saved].join(delimiter);
    }, true, { ownThenAlias: true, brokenScript: repoint });
    expect(broken.calls).toEqual(['@boite-test/fake-agent@1.1.0', '@boite-test/fake-agent@1.0.0']);
    expect(broken.update.message).toContain('Boite put back 1.0.0');
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release that answers only the version arguments of the descriptor a reload published during npm is kept', async () => {
    const fine = await npmChangedDuring(() => {
      const descriptor = harness!.core.providers.require('update-fake');
      const old = descriptor.profiles.linux!;
      const profile = { ...old, update: { ...old.update!, versionArgs: [...old.update!.versionArgs!, 'v2'] } };
      Object.assign(descriptor, { profiles: { windows: profile, linux: profile, macos: profile } });
    }, true, { brokenScript: `#!/bin/sh\n[ "$4" = v2 ] || exit 3\nexec '${process.execPath}' "$@"\n` });
    expect(fine.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
    expect(fine.update).toMatchObject({ state: 'idle', current: '1.1.0', message: null });
    expect(fine.update.skipped ?? null).toBeNull();
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release that starts is kept when the profile names its file through a link of the user\'s to a prefix link that now leads to another', async () => {
    let first = '';
    const fine = await npmChangedDuring(({ other }) => {
      const active = join(harness!.dataDir, 'active');
      first = realpathSync(active);
      rmSync(active);
      symlinkSync(dirname(other), active);
    }, false, { active: true, activeAlias: true });
    expect(fine.prefixes).toEqual([first]);
    expect(fine.update.message).toContain(`installed into ${first}, where it starts, but Fake updating agent now runs from another copy: check again`);
    expect(fine.update.skipped ?? null).toBeNull();
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release that starts is kept when the user\'s link reaches a command that links inside the package to a file the release replaced', async () => {
    let first = '';
    const fine = await npmChangedDuring(({ other }) => {
      const active = join(harness!.dataDir, 'active');
      first = realpathSync(active);
      rmSync(active);
      symlinkSync(dirname(other), active);
    }, false, { active: true, activeAlias: true, innerLink: true });
    expect(fine.prefixes).toEqual([first]);
    expect(fine.update.message).toContain(`installed into ${first}, where it starts, but Fake updating agent now runs from another copy: check again`);
    expect(fine.update.skipped ?? null).toBeNull();
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release that starts is kept when the user\'s link reaches a command under a folder of the package that links to one the release replaced', async () => {
    let first = '';
    const fine = await npmChangedDuring(({ other }) => {
      const active = join(harness!.dataDir, 'active');
      first = realpathSync(active);
      rmSync(active);
      symlinkSync(dirname(other), active);
    }, false, { active: true, activeAlias: true, binDirLink: true });
    expect(fine.prefixes).toEqual([first]);
    expect(fine.update.message).toContain(`installed into ${first}, where it starts, but Fake updating agent now runs from another copy: check again`);
    expect(fine.update.skipped ?? null).toBeNull();
  }, 60000);

  for (const binDirLink of [false, true]) test.skipIf(process.platform === 'win32')(`${binDirLink ? 'linked' : 'plain'} package folder: a release that starts is kept when the command is named through a link of the user's to that folder`, async () => {
    let first = '';
    const fine = await npmChangedDuring(({ other }) => {
      const active = join(harness!.dataDir, 'active');
      first = realpathSync(active);
      rmSync(active);
      symlinkSync(dirname(other), active);
    }, false, { active: true, activeAlias: true, aliasDir: true, binDirLink });
    expect(fine.prefixes).toEqual([first]);
    expect(fine.update.message).toContain(`installed into ${first}, where it starts, but Fake updating agent now runs from another copy: check again`);
    expect(fine.update.skipped ?? null).toBeNull();
  }, 60000);

  test.skipIf(process.platform === 'win32')('a reload during npm that moves the agent to another copy neither puts back nor skips the release', async () => {
    // The reload puts another prefix first: PATH changed.
    const moved = await npmChangedDuring(({ first, other, early, saved }) => {
      process.env['PATH'] = [early, other, first, saved].join(delimiter);
    }, false);
    expect(moved.update.message).toContain('where it starts, but Fake updating agent now runs from another copy: check again');
    expect(moved.update.skipped ?? null).toBeNull();
    expect(moved.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('another copy that starts answering during npm with PATH unchanged leaves the release alone', async () => {
    // A folder already on PATH gains a copy (a manager re-admits its shim): the text of PATH is the same.
    const moved = await npmChangedDuring(({ other, early }) => symlinkSync(join(other, 'fake-agent'), join(early, 'fake-agent')), false);
    expect(moved.update.message).toContain('now runs from another copy: check again');
    expect(moved.update.skipped ?? null).toBeNull();
    expect(moved.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release that moved its command in the package, during a reload that moved the agent, is left alone', async () => {
    const moved = await npmChangedDuring(({ first, other, early, saved }) => {
      process.env['PATH'] = [early, other, first, saved].join(delimiter);
    }, false, { moves: true });
    expect(moved.update.message).toContain('where it starts, but Fake updating agent now runs from another copy: check again');
    expect(moved.update.skipped ?? null).toBeNull();
    expect(moved.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release of another major than the profile asks for is put back, with nothing moved', async () => {
    const other = await npmChangedDuring(() => {}, false, { prints: '2.0.0', major: 1 });
    expect(other.update.message).toMatch(/left Fake updating agent unable to start .*; Boite put back 1\.0\.0/);
    expect(other.update.skipped).toBe('1.1.0');
    expect(other.calls).toEqual(['@boite-test/fake-agent@1.1.0', '@boite-test/fake-agent@1.0.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a broken release put back while a reload moved the agent reports the version put back', async () => {
    const both = await npmChangedDuring(({ first, other, early, saved }) => {
      process.env['PATH'] = [early, other, first, saved].join(delimiter);
    }, true);
    expect(both.update.message).toMatch(/left Fake updating agent unable to start .*; Boite put back 1\.0\.0; Boite skips/);
    expect(both.update.skipped).toBe('1.1.0');
    expect(both.calls).toEqual(['@boite-test/fake-agent@1.1.0', '@boite-test/fake-agent@1.0.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release that drops the command the profile runs is put back, though another command of its package answers', async () => {
    const dropped = await npmChangedDuring(() => {}, false, { helperOnly: true });
    expect(dropped.update.message).toMatch(/left Fake updating agent unable to start .*; Boite put back 1\.0\.0; Boite skips/);
    expect(dropped.update.skipped).toBe('1.1.0');
    expect(dropped.calls).toEqual(['@boite-test/fake-agent@1.1.0', '@boite-test/fake-agent@1.0.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release that drops the command but leaves its old file in the package is put back', async () => {
    const dropped = await npmChangedDuring(() => {}, false, { unlinks: true, npmCandidate: true });
    expect(dropped.update.message).toMatch(/left Fake updating agent unable to start .*; Boite put back 1\.0\.0; Boite skips/);
    expect(dropped.update.skipped).toBe('1.1.0');
    expect(dropped.calls).toEqual(['@boite-test/fake-agent@1.1.0', '@boite-test/fake-agent@1.0.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release that drops the command is put back even when a file candidate reaches the package through another prefix sharing its lib/node_modules', async () => {
    const dropped = await npmChangedDuring(() => {}, false, { unlinks: true, sharedOther: true, otherFile: true });
    expect(dropped.update.message).toMatch(/left Fake updating agent unable to start .*; Boite put back 1\.0\.0; Boite skips/);
    expect(dropped.calls).toEqual(['@boite-test/fake-agent@1.1.0', '@boite-test/fake-agent@1.0.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release that drops the command is put back though a file candidate names the same script in another prefix\'s package', async () => {
    // That candidate never led to the prefix npm installed into: the old file left there is no command of the profile.
    const dropped = await npmChangedDuring(() => {}, false, { unlinks: true, otherPackageFile: true });
    expect(dropped.update.message).toMatch(/left Fake updating agent unable to start .*; Boite put back 1\.0\.0; Boite skips/);
    expect(dropped.calls).toEqual(['@boite-test/fake-agent@1.1.0', '@boite-test/fake-agent@1.0.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release installed without bin links that the profile still runs by its package script is left alone when a reload moved the agent', async () => {
    const moved = await npmChangedDuring(({ first, other, early, saved }) => {
      process.env['PATH'] = [early, other, first, saved].join(delimiter);
    }, false, { noBinLinks: true, npmCandidate: true });
    expect(moved.update.message).toContain('where it starts, but Fake updating agent now runs from another copy: check again');
    expect(moved.update.skipped ?? null).toBeNull();
    expect(moved.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release the profile runs by an absolute file of the package is left alone when another command took over', async () => {
    const moved = await npmChangedDuring(({ other, early }) => symlinkSync(join(other, 'fake-agent'), join(early, 'other-agent')), false, { fileCandidate: true });
    expect(moved.update.message).toContain('where it starts, but Fake updating agent now runs from another copy: check again');
    expect(moved.update.skipped ?? null).toBeNull();
    expect(moved.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('an answer from another copy, given while a reload brings back the broken one, is not credited to it', async () => {
    let answered = false;
    const raced = await npmChangedDuring(({ first, other, early, saved }) => {
      const answering = join(harness!.dataDir, 'other-answering');
      const go = join(harness!.dataDir, 'other-go');
      process.env['PATH'] = [early, other, first, saved].join(delimiter);
      // The other copy answers only once the reload has brought back the one npm installed.
      const agent = realpathSync(join(other, 'fake-agent'));
      writeFileSync(agent, `#!/bin/sh\ntouch '${answering}'\nwhile [ ! -e '${go}' ]; do sleep 0.02; done\nexec '${process.execPath}' "$@"\n`);
      // Boite starts only the copy it found in the package, so the other copy may never be asked at all.
      return async () => {
        await waitFor(() => existsSync(answering), 5000).catch(() => {});
        answered = existsSync(answering);
        process.env['PATH'] = [early, first, saved].join(delimiter);
        forgetWhich();
        writeFileSync(go, '');
      };
    }, true);
    expect(raced.update.message).toMatch(/left Fake updating agent unable to start .*; Boite put back 1\.0\.0/);
    expect(raced.update.skipped).toBe('1.1.0');
    // Boite never asked the copy outside the package.
    expect(answered).toBe(false);
  }, 60000);

  test.skipIf(process.platform === 'win32')('an update asked during a reload that will fail waits for it, and updates the copy PATH holds once it is put back', async () => {
    let prefix = '';
    const kept = await npmChangedDuring(({ first }) => { prefix = dirname(first); }, false, { heldReload: true });
    expect(kept.update).toMatchObject({ state: 'idle', current: '1.1.0', message: null });
    expect(kept.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
    expect(kept.prefixes).toEqual([prefix]);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a reload that starts during npm and then fails does not make the check after npm read the copy its PATH put first', async () => {
    const held = await npmChangedDuring(({ other, saved }) => {
      let open = false;
      let go!: () => void;
      const gate = new Promise<void>((resolve) => { go = resolve; });
      harness!.core.providers.attachPublished(() => gate, () => open);
      const kept = process.env['PATH'];
      process.env['PATH'] = [other, saved].join(delimiter);
      return async () => {
        await Bun.sleep(1500);
        process.env['PATH'] = kept;
        forgetWhich();
        open = true;
        go();
      };
    }, false);
    expect(held.update).toMatchObject({ state: 'idle', current: '1.1.0', message: null });
    expect(held.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a reload that starts while the copy npm installed answers, and then fails, does not make the reading after the update run the copy its PATH put first', async () => {
    const held = await npmChangedDuring(({ other, saved }) => {
      const procs = harness!.core.procs;
      const spawnPiped = procs.spawnPiped.bind(procs);
      // The first version read after npm is the check that validates the copy installed: the reload starts as it runs.
      procs.spawnPiped = ((...args: Parameters<typeof procs.spawnPiped>) => {
        const spawned = spawnPiped(...args);
        if (args[0] === 'update:update-fake' && args[2].includes('--version')) {
          procs.spawnPiped = spawnPiped;
          let open = false;
          let go!: () => void;
          const gate = new Promise<void>((resolve) => { go = resolve; });
          harness!.core.providers.attachPublished(() => gate, () => open);
          const kept = process.env['PATH'];
          process.env['PATH'] = [other, saved].join(delimiter);
          forgetWhich();
          // The copy it puts first is another release, which reports 1.0.0.
          rmSync(join(other, 'fake-agent'));
          writeFileSync(join(other, 'fake-agent'), '#!/bin/sh\necho 1.0.0\n');
          chmodSync(join(other, 'fake-agent'), 0o755);
          setTimeout(() => { process.env['PATH'] = kept; forgetWhich(); open = true; go(); }, 1500);
        }
        return spawned;
      }) as typeof procs.spawnPiped;
    }, false);
    expect(held.update).toMatchObject({ state: 'idle', current: '1.1.0', message: null });
    expect(held.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a reload that replaces the agent\'s command during npm makes the reading after the update the new copy\'s, recorded under that copy', async () => {
    const replaced = await npmChangedDuring(async () => {
      const dataDir = harness!.dataDir;
      // The descriptor now names another program, which reports 1.0.0, by a `file` candidate.
      const other = join(dataDir, 'otherpkg', 'node_modules', 'b', 'agent');
      mkdirSync(dirname(other), { recursive: true });
      writeFileSync(other, '#!/bin/sh\necho 1.0.0\n');
      chmodSync(other, 0o755);
      writeDescriptor(dataDir, 'npm', 'update', undefined, [{ kind: 'file', value: other }]);
      const client = await harness!.connect();
      expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    }, false, { anyIdle: true });
    // The copy that runs now reports 1.0.0: the row says so, and still offers 1.1.0.
    expect(replaced.update).toMatchObject({ state: 'idle', current: '1.0.0', latest: '1.1.0', message: null });
    expect(replaced.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('the list sent once an update ends waits for a reload under way, which may fail and put its PATH back', async () => {
    const executables: (string | undefined)[] = [];
    let link = '';
    const done = await npmChangedDuring(({ first, other, saved }) => {
      link = join(first, 'fake-agent');
      const providers = harness!.core.providers;
      const settle = providers.settle.bind(providers);
      const state = join(harness!.dataDir, 'fake-version.txt');
      harness!.core.bus.onAny((name, payload) => {
        if (name === 'providers.updated') executables.push((payload as { loaded: { id: string; executable?: string }[] }).loaded.find((each) => each.id === 'update-fake')?.executable);
      });
      // Once npm has written the release, the next settle is followed by a reload that puts another copy first, then fails.
      providers.settle = async (...args: Parameters<typeof settle>) => {
        await settle(...args);
        if (readFileSync(state, 'utf8') !== '1.1.0') return;
        providers.settle = settle;
        let open = false;
        let go!: () => void;
        const gate = new Promise<void>((resolve) => { go = resolve; });
        providers.attachPublished(() => gate, () => open);
        const kept = process.env['PATH'];
        process.env['PATH'] = [other, saved].join(delimiter);
        forgetWhich();
        setTimeout(() => { process.env['PATH'] = kept; forgetWhich(); open = true; go(); }, 1000);
      };
    }, false);
    expect(done.update).toMatchObject({ state: 'idle', current: '1.1.0', message: null });
    expect(executables.length).toBeGreaterThan(0);
    expect(executables.every((each) => each === link)).toBe(true);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a broken release is put back even when a reload starts between resolving the launcher in front of the copy npm installed and starting it', async () => {
    const dropped = await npmChangedDuring(async ({ first, other, saved }) => {
      // A launcher in front runs the first copy after its own folder: the copy npm installed, until the reload.
      const launchers = join(harness!.dataDir, 'launchers');
      mkdirSync(launchers, { recursive: true });
      writeFileSync(join(launchers, 'fake-agent'), '#!/bin/sh\nPATH="${PATH#*:}"; export PATH; exec fake-agent "$@"\n');
      chmodSync(join(launchers, 'fake-agent'), 0o755);
      process.env['PATH'] = [launchers, first, saved].join(delimiter);
      forgetWhich();
      const providers = harness!.core.providers;
      const betweenReloads = providers.betweenReloads.bind(providers);
      const state = join(harness!.dataDir, 'fake-version.txt');
      // Once the check after npm has found the launcher leading to that copy, a reload puts another copy behind it, then fails.
      providers.betweenReloads = (async (write: () => unknown) => {
        const value = await betweenReloads(write);
        if (readFileSync(state, 'utf8') !== '1.1.0' || (value as { ours?: unknown } | null)?.ours == null) return value;
        providers.betweenReloads = betweenReloads;
        let open = false;
        let go!: () => void;
        const gate = new Promise<void>((resolve) => { go = resolve; });
        providers.attachPublished(() => gate, () => open);
        const kept = process.env['PATH'];
        process.env['PATH'] = [launchers, other, saved].join(delimiter);
        forgetWhich();
        setTimeout(() => { process.env['PATH'] = kept; forgetWhich(); open = true; go(); }, 1500);
        return value;
      }) as typeof providers.betweenReloads;
    }, true);
    expect(dropped.update.message).toMatch(/left Fake updating agent unable to start .*; Boite put back 1\.0\.0/);
    expect(dropped.calls).toEqual(['@boite-test/fake-agent@1.1.0', '@boite-test/fake-agent@1.0.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('an agent turned off during npm is not started again to read its version', async () => {
    let started = 0;
    const off = await npmChangedDuring(async () => {
      const client = await harness!.connect();
      await client.call('providers.setEnabled', { providerId: 'update-fake', enabled: false });
      // From here on, nothing starts the agent: not the check after npm, not the reading once the update ends.
      const procs = harness!.core.procs;
      const spawnPiped = procs.spawnPiped.bind(procs);
      procs.spawnPiped = ((...args: Parameters<typeof procs.spawnPiped>) => {
        if (args[0] === 'update:update-fake' && !args[1].endsWith('npm-cli.js') && !args[2].some((arg) => arg.endsWith('npm-cli.js'))) started += 1;
        return spawnPiped(...args);
      }) as typeof procs.spawnPiped;
    }, false);
    expect(off.update.state).toBe('failed');
    expect(off.update.message).toContain('Fake updating agent was turned off during its update, so its version was not read');
    expect(started).toBe(0);
  }, 60000);

  test.skipIf(process.platform === 'win32')('an agent turned off during the last start of a release that does not start is neither skipped nor put back', async () => {
    let starts = '', go = '';
    const off = await npmChangedDuring(() => async () => {
      // The second start, the last try, holds until the agent is off, then fails.
      await waitFor(() => existsSync(starts) && readFileSync(starts, 'utf8').trim() === '2', 20000);
      const client = await harness!.connect();
      await client.call('providers.setEnabled', { providerId: 'update-fake', enabled: false });
      writeFileSync(go, '');
    }, true, { get brokenScript() {
      starts = join(harness!.dataDir, 'broken-starts');
      go = join(harness!.dataDir, 'broken-go');
      return `#!/bin/sh\nn=$(cat '${starts}' 2>/dev/null || echo 0)\nn=$((n + 1))\necho $n > '${starts}'\nif [ $n -ge 2 ]; then while [ ! -e '${go}' ]; do sleep 0.05; done; fi\nexit 3\n`;
    } });
    expect(off.update.state).toBe('failed');
    expect(off.update.message).toContain('Fake updating agent was turned off during its update');
    expect(off.update.skipped ?? null).toBeNull();
    expect(off.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
    expect(readFileSync(starts, 'utf8').trim()).toBe('2');
  }, 60000);

  test.skipIf(process.platform === 'win32')('the check after npm does not take another prefix sharing the package\'s lib/node_modules for the copy npm installed', async () => {
    // A reload that succeeds puts the other prefix first during npm: same files, its own Node, not the copy updated.
    const moved = await npmChangedDuring(({ first, other, saved }) => { process.env['PATH'] = [other, first, saved].join(delimiter); }, false, { sharedOther: true });
    expect(moved.update.state).toBe('failed');
    expect(moved.update.message).toContain('where it starts, but Fake updating agent now runs from another copy: check again');
    expect(moved.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
  }, 60000);

  test.skipIf(process.platform === 'win32')('an agent behind a launcher is not updated while a relative or empty PATH entry decides which copy that launcher runs', async () => {
    const saved = process.env['PATH'] ?? '';
    try {
      const { client } = await start('npm', 'update', undefined, (dataDir) => {
        const layout = npmLayout(dataDir);
        const early = join(dataDir, 'early');
        mkdirSync(early, { recursive: true });
        writeFileSync(join(early, 'fake-agent'), `#!/bin/sh\nexec '${layout.link}' "$@"\n`, { mode: 0o755 });
        process.env['PATH'] = [early, '', dirname(layout.link), saved].join(delimiter);
        return { kind: 'path', value: 'fake-agent' };
      });
      // Never the machine's npm and its registry, whatever this test catches.
      harness!.core.updates.npmCli = () => null;
      expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ current: '1.0.0', latest: '1.1.0' });
      const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 20000);
      await client.call('providers.update', { providerId: 'update-fake' });
      expect(only(await failed).message).toMatch(/relative or empty entry, so the copy it runs depends on the folder it starts in/);
    } finally {
      process.env['PATH'] = saved;
    }
  }, 60000);

  test.skipIf(process.platform === 'win32')('an npm prefix whose lib/node_modules is a link to another disk is updated by npm into that prefix', async () => {
    let prefix = '';
    const kept = await npmChangedDuring(({ first }) => { prefix = dirname(first); }, false, { linkedModules: true });
    expect(kept.update).toMatchObject({ state: 'idle', current: '1.1.0', message: null });
    expect(kept.calls).toEqual(['@boite-test/fake-agent@1.1.0']);
    expect(kept.prefixes).toEqual([prefix]);
  }, 60000);

  test.skipIf(process.platform === 'win32')('a release that does not start is put back and skipped even when a reload changed PATH meanwhile', async () => {
    // The reload adds a folder that holds no copy: the same copy answers, and it is broken.
    const broken = await npmChangedDuring(({ first, early, saved }) => {
      process.env['PATH'] = [early, first, join(saved.split(delimiter)[0] ?? '/usr/bin', 'nothing-here'), saved].join(delimiter);
    }, true);
    expect(broken.update.message).toMatch(/left Fake updating agent unable to start .*; Boite put back 1\.0\.0/);
    expect(broken.update.skipped).toBe('1.1.0');
    expect(broken.calls).toEqual(['@boite-test/fake-agent@1.1.0', '@boite-test/fake-agent@1.0.0']);
  }, 60000);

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

    const asked = await core.updates.update('update-fake', true);
    await new Promise((done) => setTimeout(done, 300));
    expect(released).toEqual([]);
    expect(asked.waitingFor).toBe(1);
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
