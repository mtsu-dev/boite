/**
 * A standalone copy of an agent, a binary copied into a folder of the user's
 * own, is updated by Boite from the agent's npm platform package: its own
 * updater cannot tell how such a copy was installed. A copy of Bun stands for
 * the program, first on PATH, and a local server plays the npm registry.
 */
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { delimiter, dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, test } from 'bun:test';
import type { HarnessUpdate, OsProfile } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { isNativeBinary, standaloneOwner, standaloneRelease } from '../src/providers/update-standalone.ts';
import { tarball } from './fixtures/tarball.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';

const FAKE = fileURLToPath(new URL('./fixtures/update-agent.ts', import.meta.url));
const WINDOWS = process.platform === 'win32';
const EXE = WINDOWS ? '.exe' : '';
const SYSTEM = WINDOWS ? 'windows' : process.platform === 'darwin' ? 'darwin' : 'linux';
/** The platform package the descriptor names, and the one the registry serves to this machine. */
const PACKAGE = `@boite-test/fake-agent-${SYSTEM}-{arch}`;
const SERVED = PACKAGE.replace('{arch}', process.arch);
const MEMBER = `package/bin/agent${EXE}`;
const PROGRAM = `upfake${EXE}`;
/** Unix permissions decide the writability test; root writes through them. */
const unixUser = !WINDOWS && process.getuid?.() !== 0;
/** Everyone, the account a deny entry on Windows names so that it holds for whoever runs the tests. */
const EVERYONE = '*S-1-1-0';

const path = process.env['PATH'];
let harness: TestCore | null = null;
let registry: ReturnType<typeof Bun.serve> | null = null;
let bin: string | null = null;

afterEach(async () => {
  await harness?.stop();
  harness = null;
  await registry?.stop(true);
  registry = null;
  process.env['PATH'] = path;
  if (bin !== null) {
    if (WINDOWS) spawnSync('icacls', [bin, '/remove:d', EVERYONE], { windowsHide: true });
    else chmodSync(bin, 0o755);
    rmSync(dirname(bin), { recursive: true, force: true });
  }
  bin = null;
});

/** The fake agent's descriptor, its program found on PATH as `upfake`, its own updater failing the way `opencode upgrade` does on a bare copy. */
function writeDescriptor(dataDir: string, state: string, update: Record<string, unknown> = {}): void {
  const profile = {
    detect: {},
    executable: [{ kind: 'path', value: 'upfake' }],
    update: {
      versionArgs: [FAKE, state, '--version'],
      latestNpm: '@boite-test/fake-agent',
      args: [FAKE, state, 'update-unknown-method'],
      standalone: { npm: PACKAGE, path: MEMBER },
      ...update,
    },
    isolation: {},
  };
  const dir = join(dataDir, 'providers');
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, 'update-fake.json'), JSON.stringify({
    id: 'update-fake', schemaVersion: 1, name: 'Fake updating agent', shortName: 'UpFake', protocol: 'echo', roots: ['{isolationDir}'],
    profiles: { windows: profile, linux: profile, macos: profile }, auth: { kind: 'none' },
    models: [{ id: 'default', name: 'Agent default', default: true }],
    capabilities: { approvals: true, hooks: false, checkpoint: false, images: false, planMode: false, resume: true },
  }));
}

/**
 * The fake agent as a copy of Bun alone in a folder first on PATH, at 1.0.0,
 * and a registry whose newest release, 1.2.0, holds `member` as its program.
 * The copy reports 1.0.0 and any file put in its place 1.2.0. `integrity`
 * overrides the digest the registry publishes for the tarball.
 */
async function standalone(member: Uint8Array, integrity?: string, onTarball?: () => void): Promise<{ client: CoreClient; asked: string[]; id: () => string }> {
  bin = join(realpathSync(mkdtempSync(join(tmpdir(), 'boite-standalone-'))), 'bin');
  mkdirSync(bin);
  const program = join(bin, PROGRAM);
  copyFileSync(process.execPath, program);
  if (!WINDOWS) chmodSync(program, 0o755);
  // Beside the program, as OpenCode's `opencode.exe` beside `opencode2.exe`: no update touches it.
  writeFileSync(join(bin, 'beside.txt'), 'kept');
  process.env['PATH'] = `${bin}${delimiter}${path}`;

  // Stored rather than compressed: the member may be all of Bun.
  const tgz = tarball([{ name: 'package/package.json', bytes: new TextEncoder().encode(JSON.stringify({ name: SERVED, version: '1.2.0' })) }, { name: MEMBER, bytes: member }], 0);
  const digest = integrity ?? `sha512-${createHash('sha512').update(tgz).digest('base64')}`;
  const asked: string[] = [];
  registry = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(request) {
      const url = new URL(request.url);
      const route = decodeURIComponent(url.pathname);
      asked.push(route);
      if (route === `/${SERVED}/1.2.0`) {
        return Response.json({ name: SERVED, version: '1.2.0', dist: { tarball: `${url.origin}/agent.tgz`, integrity: digest, unpackedSize: member.byteLength } });
      }
      if (route === '/agent.tgz') {
        onTarball?.();
        return new Response(tgz);
      }
      return new Response('not found', { status: 404 });
    },
  });

  harness = await startTestCore();
  // Only the fixture: a check must never run the agents of the machine the tests run on.
  harness.core.updates.only = new Set(['update-fake']);
  harness.core.updates.npmLatest = async (name) => {
    expect(name).toBe('@boite-test/fake-agent');
    return '1.2.0';
  };
  harness.core.updates.npmRegistry = registry.url.origin;
  const state = join(harness.dataDir, 'fake-version.txt');
  writeFileSync(state, '1.0.0');
  const id = (): string => statSync(program, { bigint: true }).ino.toString();
  writeFileSync(`${state}.identity`, JSON.stringify({ id: id(), otherwise: '1.2.0' }));
  writeDescriptor(harness.dataDir, state);
  const client = await harness.connect();
  const loaded = await client.call('providers.reload', {});
  expect(loaded.rejected).toEqual([]);
  expect(loaded.loaded.find((provider) => provider.id === 'update-fake')).toMatchObject({ available: true });
  return { client, asked, id };
}

function only(list: HarnessUpdate[]): HarnessUpdate {
  expect(list.map((update) => update.providerId)).toEqual(['update-fake']);
  return list[0]!;
}

/** What is left in the program's folder: the program and its neighbour, nothing staged or set aside. */
function untouchedFolder(): void {
  expect(readdirSync(bin!).sort()).toEqual(['beside.txt', PROGRAM]);
  expect(readFileSync(join(bin!, 'beside.txt'), 'utf8')).toBe('kept');
  expect(existsSync(join(harness!.dataDir, 'agents', 'update-fake', 'standalone'))).toBe(false);
}

describe('standalone agent updates', () => {
  test('a copy is standalone only when no installer owns it: npm, a package manager or the agent\'s own installer', () => {
    const root = realpathSync(mkdtempSync(join(tmpdir(), 'boite-owner-')));
    try {
      const at = (...parts: string[]): string => {
        const file = join(root, ...parts);
        mkdirSync(dirname(file), { recursive: true });
        writeFileSync(file, '');
        return file;
      };
      const profile: OsProfile = {
        detect: {},
        executable: [{ kind: 'path', value: 'agent' }, { kind: 'file', value: join(root, 'own', 'bin', `agent${EXE}`) }, { kind: 'file', value: `{npmRoot}/x/bin/agent${EXE}` }],
        isolation: {},
      };
      expect(standaloneOwner(at('local', 'bin', `agent${EXE}`), profile)).toBeNull();
      expect(standaloneOwner(at('own', 'bin', `agent${EXE}`), profile)).toBe('its own installer');
      expect(standaloneOwner(at('pnpm', 'global', 'node_modules', 'x', 'bin', `agent${EXE}`), profile)).toBe('a JavaScript package manager');
      expect(standaloneOwner(at('homebrew', 'Cellar', 'agent', '2.4.5', 'bin', 'agent'), profile)).toBe('Homebrew');
      expect(standaloneOwner(at('scoop', 'apps', 'agent', 'current', `agent${EXE}`), profile)).toBe('Scoop');
      // A Node manager's shim is one binary behind every command name: replacing it would break all of them.
      const elf = (...parts: string[]): string => {
        const file = at(...parts);
        writeFileSync(file, new Uint8Array([0x7f, 0x45, 0x4c, 0x46, 2, 1, 1, 0]));
        return file;
      };
      const releaseProfile: OsProfile = { ...profile, update: { args: ['upgrade'], latestNpm: '@boite-test/agent', standalone: { npm: '@boite-test/agent-linux-{arch}', path: 'package/bin/agent' } } };
      for (const shim of [elf('.volta', 'bin', 'volta-shim'), elf('moved-volta', 'bin', 'volta-shim'), elf('tools', 'mise'), elf('tools', 'asdf')]) {
        expect(standaloneOwner(shim, profile)).not.toBeNull();
        if (!WINDOWS && (process.arch === 'x64' || process.arch === 'arm64')) expect(standaloneRelease(shim, releaseProfile)).toBeNull();
      }
      expect(standaloneOwner(elf('home', '.local', 'share', 'mise', 'installs', 'opencode', '2.0.0', 'bin', 'opencode2'), profile)).toBe('mise');
      // A script or a shim found first on PATH is not the binary a package holds.
      writeFileSync(join(root, 'script'), '#!/bin/sh\necho 1.0.0\n');
      expect(isNativeBinary(join(root, 'script'))).toBe(false);
      expect(isNativeBinary(at('local', 'bin', 'agent.cmd'))).toBe(false);
      expect(isNativeBinary(process.execPath)).toBe(true);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test('a copy no installer owns is replaced by its platform package\'s program, which then reports the new release', async () => {
    const { client, asked, id } = await standalone(readFileSync(process.execPath));
    const before = id();
    expect(only(await client.call('providers.updates', { refresh: true }))).toMatchObject({ route: 'self', current: '1.0.0', latest: '1.2.0', pending: true, state: 'idle' });

    const settled = client.next('providers.updatesChanged', (list) => list[0]?.state === 'idle' || list[0]?.state === 'failed', 60_000);
    expect((await client.call('providers.update', { providerId: 'update-fake' })).state).toBe('updating');
    // The agent's own updater, which cannot tell how a bare copy was installed, never ran: it would have failed.
    expect(only(await settled)).toMatchObject({ current: '1.2.0', latest: '1.2.0', pending: false, state: 'idle', message: null });
    expect(id()).not.toBe(before);
    expect(asked).toEqual([`/${SERVED}/1.2.0`, '/agent.tgz']);
    untouchedFolder();
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  });

  test('a release whose program does not start is undone: the copy that ran comes back, and that release is skipped', async () => {
    const { client, id } = await standalone(new TextEncoder().encode('not a program'));
    const before = id();
    await client.call('providers.updates', { refresh: true });

    const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 60_000);
    await client.call('providers.update', { providerId: 'update-fake' });
    const update = only(await failed);
    expect(update).toMatchObject({ current: '1.0.0', latest: '1.2.0', skipped: '1.2.0', pending: false, failedPhase: 'install' });
    expect(update.message).toContain(`${SERVED}@1.2.0 put in place of`);
    expect(update.message).toContain('did not start');
    expect(update.message).toContain('Boite put back 1.0.0; Boite skips 1.2.0 until a newer release');
    expect(id()).toBe(before);
    untouchedFolder();
    await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
  });

  test.skipIf(WINDOWS)('a release that does not start is undone even when a reload put another copy first on PATH while it downloaded', async () => {
    // Another copy of the agent, which answers its version, goes first on PATH, as a reload finding a Node manager's does.
    const other = realpathSync(mkdtempSync(join(tmpdir(), 'boite-standalone-other-')));
    try {
      const { client, id } = await standalone(new TextEncoder().encode('not a program'), undefined, () => {
        copyFileSync(process.execPath, join(other, PROGRAM));
        chmodSync(join(other, PROGRAM), 0o755);
        process.env['PATH'] = `${other}${delimiter}${process.env['PATH']}`;
      });
      const before = id();
      await client.call('providers.updates', { refresh: true });
      const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed' || list[0]?.state === 'idle', 60_000);
      await client.call('providers.update', { providerId: 'update-fake' });
      const update = only(await failed);
      expect(update.message).toContain('Boite put back 1.0.0; Boite skips 1.2.0 until a newer release');
      expect(id()).toBe(before);
      untouchedFolder();
      await waitFor(() => harness?.core.procs.liveCount('update:update-fake') === 0);
    } finally {
      rmSync(other, { recursive: true, force: true });
    }
  });

  test('a tarball that does not hash to the digest the registry publishes is refused, and the copy stays as it was', async () => {
    const { client, id } = await standalone(new TextEncoder().encode('tampered'), `sha512-${createHash('sha512').update('the published bytes').digest('base64')}`);
    const before = id();
    await client.call('providers.updates', { refresh: true });

    const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 60_000);
    await client.call('providers.update', { providerId: 'update-fake' });
    const update = only(await failed);
    expect(update).toMatchObject({ current: '1.0.0', latest: '1.2.0', skipped: null, failedPhase: 'install' });
    expect(update.message).toContain('hashes to sha512-');
    expect(id()).toBe(before);
    untouchedFolder();
  });

  test.skipIf(!WINDOWS && !unixUser)('a copy in a folder this user cannot write says so, and what to do, before anything is downloaded', async () => {
    const { client, asked, id } = await standalone(new TextEncoder().encode('never fetched'));
    const before = id();
    if (WINDOWS) expect(spawnSync('icacls', [bin!, '/deny', `${EVERYONE}:(W)`], { windowsHide: true }).status).toBe(0);
    else chmodSync(bin!, 0o555);
    await client.call('providers.updates', { refresh: true });

    const failed = client.next('providers.updatesChanged', (list) => list[0]?.state === 'failed', 60_000);
    await client.call('providers.update', { providerId: 'update-fake' });
    const update = only(await failed);
    expect(update).toMatchObject({ current: '1.0.0', latest: '1.2.0', failedPhase: 'install' });
    expect(update.message).toContain(`runs from ${join(bin!, PROGRAM)}, a copy no installer owns`);
    expect(update.message).toContain(`cannot write ${bin}`);
    expect(update.message).toContain(`write that folder, or replace the program by hand with ${MEMBER} from the npm package ${SERVED}@1.2.0`);
    // Neither the agent's updater, whose reason would be "Could not detect the installation method", nor the registry.
    expect(update.message).not.toContain('installation method');
    expect(asked).toEqual([]);
    expect(id()).toBe(before);
  });

  test('a standalone block is refused by field when it names no release or no plain member', async () => {
    harness = await startTestCore();
    const client = await harness.connect();
    const state = join(harness.dataDir, 'fake-version.txt');
    const cases: [Record<string, unknown>, RegExp][] = [
      [{ latestNpm: undefined }, /update\.standalone$/],
      [{ standalone: { npm: PACKAGE, path: '../agent' } }, /update\.standalone\.path$/],
      [{ standalone: { npm: PACKAGE, path: 'package/bin/' } }, /update\.standalone\.path$/],
      [{ standalone: { npm: '../../etc/{arch}', path: MEMBER } }, /update\.standalone\.npm$/],
    ];
    for (const [update, field] of cases) {
      writeDescriptor(harness.dataDir, state, update);
      const loaded = await client.call('providers.reload', {});
      expect(loaded.rejected).toHaveLength(1);
      expect(loaded.rejected[0]?.field).toMatch(field);
    }
  });
});
