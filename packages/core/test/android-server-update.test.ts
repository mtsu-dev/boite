import { expect, spyOn, test } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { startTestCore, echoThread, waitFor } from './harness.ts';
import { thrown } from './settle.ts';
import { androidServerUpdates } from '../src/platform/android-server-update.ts';
import { runCli } from '../src/cli.ts';
import type { ServerUpdateOptions } from '../src/server-update.ts';
import type { AndroidServerInstallation, AndroidServerUpdatePlatform } from '../src/server-update/types.ts';

async function fixture(extra: ServerUpdateOptions = {}) {
  const root = mkdtempSync(join(tmpdir(), 'boite-android-update-'));
  const state = { stops: 0, plan: '', busy: true, error: '', available: true, ready: true, version: '2.0.0-nightly.20261104', channel: 'nightly' as 'stable' | 'nightly', gate: Promise.resolve(), checks: 0 };
  const installation: AndroidServerInstallation = { root, controller: join(root, 'boite-server.ts'), executable: process.execPath, channel: state.channel };
  const androidPlatform: AndroidServerUpdatePlatform = {
    inspect: async () => installation,
    check: async () => {
      state.checks++;
      await state.gate;
      if (state.error) throw new Error(state.error);
      // As the platform's own check: the controller answers for the channel its app is set to now.
      installation.channel = state.channel;
      return state.available ? { version: state.version, channel: state.channel } : null;
    },
    launch: async (_run, _installation, plan) => { state.plan = plan; if (state.ready) writeFileSync(join(dirname(plan), 'ready'), ''); },
  };
  const h = await startTestCore({ onShutdown: () => { state.stops++; }, serverUpdates: { androidPlatform, pollMs: 5, ...extra } });
  // An updater that runs is both: an update asked for and an install under way.
  for (const name of ['busy', 'installing']) Object.defineProperty(h.core.updates, name, { get: () => state.busy, configurable: true });
  return { root, state, h, installation, androidPlatform, stop: async () => { await h.stop(); rmSync(root, { force: true, recursive: true }); } };
}

test('Android update checks use the controller channel and surface current and controller errors', async () => {
  const f = await fixture();
  try {
    const c = await f.h.connect();
    expect(await c.call('core.updateStatus', { refresh: true })).toMatchObject({ mode: 'android', channel: 'nightly', phase: 'available', version: '2.0.0-nightly.20261104' });
    f.state.available = false;
    expect((await c.call('core.updateStatus', { refresh: true })).phase).toBe('current');
    f.state.error = 'controller: signed manifest is invalid';
    expect(await c.call('core.updateStatus', { refresh: true })).toMatchObject({ phase: 'error', error: f.state.error });
    expect(f.state.stops).toBe(0);
  } finally { await f.stop(); }
});

test('Android prepares before admission, rejects another version, cancels and hands busy turns over after agent updates', async () => {
  const f = await fixture();
  try {
    const c = await f.h.connect();
    await c.call('core.updateStatus', { refresh: true });
    expect(await thrown(c.call('core.updateInstall', { version: '2.0.0-nightly.OTHER' }))).toThrow('version');
    f.state.ready = false;
    await c.call('core.updateInstall', { version: '2.0.0-nightly.20261104' });
    await waitFor(() => Boolean(f.state.plan));
    expect(f.h.core.serverUpdates.snapshot().phase).toBe('downloading');
    expect(f.state.stops).toBe(0);
    const cancelled = dirname(f.state.plan);
    expect((await c.call('core.updateCancel', {})).phase).toBe('available');
    expect(existsSync(join(cancelled, 'cancelled'))).toBe(true);
    f.state.ready = true;
    const thread = await echoThread(f.h, c, 'Android handoff');
    await c.call('turns.start', { threadId: thread.threadId, prompt: '[sleep:60000] running' });
    await c.call('core.updateInstall', { version: '2.0.0-nightly.20261104' });
    await waitFor(() => f.h.core.serverUpdates.snapshot().phase === 'waiting');
    expect(f.state.stops).toBe(0);
    const plan = JSON.parse(readFileSync(f.state.plan, 'utf8'));
    expect(plan).toMatchObject({ version: '2.0.0-nightly.20261104', channel: 'nightly' });
    f.state.busy = false;
    await waitFor(() => f.h.core.serverUpdates.snapshot().phase === 'installing');
    expect(readFileSync(join(dirname(f.state.plan), 'admitted'), 'utf8')).toBe(plan.id);
    expect(f.h.core.journal.getSetting('restart-handoff')).toBeDefined();
    await waitFor(() => f.state.stops === 1, 15000);
  } finally { await f.stop(); }
});

test('an Android install asks its controller again and prepares the newest build of the channel the owner saw, never one of another channel', async () => {
  const f = await fixture({ freshMs: 0 });
  try {
    const c = await f.h.connect();
    f.state.ready = false;
    const planned = async (version: string) => {
      f.state.plan = '';
      await c.call('core.updateInstall', { version });
      await waitFor(() => Boolean(f.state.plan));
      const plan = JSON.parse(readFileSync(f.state.plan, 'utf8')) as { version: string };
      return [plan.version, (await c.call('core.updateCancel', {})).version];
    };
    await c.call('core.updateStatus', { refresh: true });
    // The worker looks the release up again and refuses a plan for any other: the older one only failed there.
    f.state.version = '2.0.0-nightly.20261105';
    expect(await planned('2.0.0-nightly.20261104')).toEqual(['2.0.0-nightly.20261105', '2.0.0-nightly.20261105']);
    f.state.error = 'controller: signed manifest is invalid';
    expect(await planned('2.0.0-nightly.20261105')).toEqual(['2.0.0-nightly.20261105', '2.0.0-nightly.20261105']);
    // The app now follows Release: that build is not the one the owner agreed to.
    Object.assign(f.state, { error: '', channel: 'stable', version: '2.0.1' });
    expect(await planned('2.0.0-nightly.20261105')).toEqual(['2.0.0-nightly.20261105', '2.0.0-nightly.20261105']);
    // Cancelled before the controller answers: no worker starts, and no operation folder is made.
    const operations = () => readdirSync(f.root).filter(name => name.startsWith('.boite-update-')).length;
    const [before, checks] = [operations(), f.state.checks];
    f.state.plan = '';
    let answer!: () => void;
    f.state.gate = new Promise<void>(resolve => { answer = resolve; });
    await c.call('core.updateInstall', { version: '2.0.0-nightly.20261105' });
    await waitFor(() => f.state.checks === checks + 1);
    expect((await c.call('core.updateCancel', {})).phase).toBe('available');
    answer();
    await Bun.sleep(30);
    expect([f.state.plan, operations()]).toEqual(['', before]);
  } finally { await f.stop(); }
});

const OFFERED = '2.0.0-nightly.20261104';
const STAYS = 'setInterval(() => {}, 1000)';
const alive = (pid: number): boolean => { try { process.kill(pid, 0); return true; } catch { return false; } };

/**
 * `fixture` with the offer in hand and real processes: `hang` puts the platform's own check on a controller that
 * starts a child and answers only once `answer` is called, never by itself, and a launched worker stays.
 */
async function processFixture(extra: ServerUpdateOptions = {}) {
  const f = await fixture({ freshMs: 0, ...extra });
  const [childFile, answerFile] = [join(f.root, 'child'), join(f.root, 'answer')];
  const reply = { ok: true, version: f.h.core.version, available: '2.0.1', channel: 'stable', managedUpdate: 1 };
  writeFileSync(f.installation.controller, `
    import { spawn } from 'node:child_process';
    import { existsSync, writeFileSync } from 'node:fs';
    // Attached, Windows would end it with its parent, whatever the stop reached.
    const child = spawn(process.execPath, ['-e', ${JSON.stringify(STAYS)}], { stdio: 'ignore', windowsHide: true, detached: process.platform === 'win32' });
    writeFileSync(${JSON.stringify(childFile)}, String(child.pid));
    setInterval(() => {
      if (!existsSync(${JSON.stringify(answerFile)})) return;
      child.kill();
      console.log(${JSON.stringify(JSON.stringify(reply))});
      process.exit(0);
    }, 10);
  `);
  const c = await f.h.connect();
  await c.call('core.updateStatus', { refresh: true });
  f.androidPlatform.launch = async run => { await run(process.execPath, ['-e', STAYS]); };
  const spawn = f.h.core.procs.spawn.bind(f.h.core.procs);
  const spawns = spyOn(f.h.core.procs, 'spawn');
  const checks: Promise<unknown>[] = [];
  return {
    ...f, c, checks,
    /** Every process the updater started, in order. */
    pids: () => spawns.mock.results.map(result => (result.value as { proc: { pid: number } }).proc.pid),
    hang: () => {
      f.androidPlatform.check = async (...args) => {
        await f.state.gate;
        const check = androidServerUpdates().check(...args);
        checks.push(check);
        return check;
      };
    },
    /** The controller's child, once it runs. */
    child: async () => {
      const read = () => existsSync(childFile) ? Number(readFileSync(childFile, 'utf8')) : 0;
      await waitFor(() => read() > 0, 15_000);
      return read();
    },
    answer: () => writeFileSync(answerFile, ''),
    /** Processes slow to die: an answer can leave before the stop reaches them. */
    ignoreStops: () => { spawns.mockImplementation((...args) => ({ ...spawn(...args), stop: async () => {} })); },
  };
}

test('an Android check past its deadline is stopped, and the worker launched after it runs on', async () => {
  const f = await processFixture({ recheckMs: 50 });
  try {
    f.hang();
    await f.c.call('core.updateInstall', { version: OFFERED });
    await waitFor(() => f.pids().length === 2);
    const [check, worker] = f.pids() as [number, number];
    await waitFor(() => !alive(check));
    expect(alive(worker)).toBe(true);
    expect(f.h.core.serverUpdates.snapshot()).toMatchObject({ phase: 'downloading', version: OFFERED });
    expect(f.installation.channel).toBe('nightly');
  } finally { await f.stop(); }
});

test('Cancel stops an Android check with what it started, never a worker, and a check cancelled before its launch starts nothing', async () => {
  const f = await processFixture();
  try {
    // A worker launch under way shares the check's process scope, and Cancel only tells it through its files.
    await f.c.call('core.updateInstall', { version: OFFERED });
    await waitFor(() => f.pids().length === 1);
    expect((await f.c.call('core.updateCancel', {})).phase).toBe('available');
    f.hang();
    await f.c.call('core.updateInstall', { version: OFFERED });
    const child = await f.child();
    const [worker, check] = f.pids() as [number, number];
    expect([alive(check), alive(child)]).toEqual([true, true]);
    expect((await f.c.call('core.updateCancel', {})).phase).toBe('available');
    await waitFor(() => !alive(check) && !alive(child));
    expect(alive(worker)).toBe(true);
    let open!: () => void;
    f.state.gate = new Promise<void>(resolve => { open = resolve; });
    await f.c.call('core.updateInstall', { version: OFFERED });
    await f.c.call('core.updateCancel', {});
    open();
    await waitFor(() => f.checks.length === 2);
    expect(f.pids()).toEqual([worker, check]);
    expect(await thrown(f.checks[1]!)).toThrow('Server update cancelled');
  } finally { await f.stop(); }
});

test('closing the core stops the Android check a client asked for', async () => {
  const f = await processFixture();
  try {
    f.hang();
    const asked = f.c.call('core.updateStatus', { refresh: true });
    const child = await f.child();
    const [check] = f.pids() as [number];
    f.h.core.serverUpdates.close();
    await waitFor(() => !alive(check) && !alive(child));
    expect((await asked).channel).toBe('nightly');
  } finally { await f.stop(); }
});

test('an Android check that still answers after it was stopped changes no channel', async () => {
  const f = await processFixture();
  try {
    f.ignoreStops();
    f.hang();
    await f.c.call('core.updateInstall', { version: OFFERED });
    await f.child();
    await f.c.call('core.updateCancel', {});
    f.answer();
    expect(await thrown(f.checks[0]!)).toThrow('Server update cancelled');
    expect(f.installation.channel).toBe('nightly');
  } finally { await f.stop(); }
});

test('owner CLI installs the offered Android version', async () => {
  const f = await fixture();
  try {
    writeFileSync(join(f.h.dataDir, 'core.json'), JSON.stringify({ port: f.h.server.port, host: '127.0.0.1', token: f.h.token }));
    let out = ''; let err = '';
    const code = await runCli(['server', 'update', '--data-dir', f.h.dataDir, '--json'], { cwd: f.root, env: {}, out: text => { out += text; }, err: text => { err += text; } });
    expect({ code, err }).toEqual({ code: 0, err: '' });
    expect(JSON.parse(out)).toMatchObject({ mode: 'android', phase: 'downloading', version: '2.0.0-nightly.20261104' });
    await f.h.core.serverUpdates.cancel();
  } finally { await f.stop(); }
});

test.each([false, true])('Android platform detects both core environments, uses release controller after old bootstrap and rejects inconsistent paths and incomplete checks (aliased root: %s)', async (aliased) => {
  const temporary = mkdtempSync(join(tmpdir(), 'boite-android-detect-'));
  const physical = join(temporary, 'server');
  mkdirSync(physical);
  const root = aliased ? join(temporary, 'alias') : physical;
  if (aliased) symlinkSync(physical, root, process.platform === 'win32' ? 'junction' : 'dir');
  try {
    const release = join(root, 'releases', '1.0.0');
    mkdirSync(join(release, 'ui'), { recursive: true });
    mkdirSync(join(root, 'bin'));
    writeFileSync(join(root, 'bin', 'bun'), 'runtime');
    symlinkSync(release, join(root, 'current'), process.platform === 'win32' ? 'junction' : 'dir');
    writeFileSync(join(root, 'config.json'), JSON.stringify({ channel: 'nightly' }));
    writeFileSync(join(root, 'boite-server.ts'), '// old controller, no managed commands');
    writeFileSync(join(release, 'boite-server.ts'), 'export const MANAGED_UPDATE_PROTOCOL = 1;');
    writeFileSync(join(release, 'managed-update.ts'), '// signed companion');
    const env = { BOITE_DATA_DIR: join(root, 'data'), BOITE_CLI_DIR: join(root, 'cli'), BOITE_UI_DIR: join(release, 'ui') };
    for (const marked of [false, true]) {
      const platform = androidServerUpdates({ ...env, ...(marked ? { BOITE_ANDROID_SERVER_ROOT: root } : {}) });
      const install = await platform.inspect(join(root, 'data'));
      expect(install).toMatchObject({ root, channel: 'nightly', controller: realpathSync(join(release, 'boite-server.ts')) });
      const commands: string[][] = [];
      expect(await platform.check(async (_cmd, args) => { commands.push(args); return JSON.stringify({ ok: true, version: '1.0.0', available: '2.0.0', channel: 'stable', managedUpdate: 1 }); }, install!, '1.0.0')).toEqual({ version: '2.0.0', channel: 'stable' });
      expect(install!.channel).toBe('stable');
      expect(commands[0]).toEqual([install!.controller, 'update', '--check', '--json']);
      const answer = { ok: true, version: '1.0.0', channel: 'nightly', managedUpdate: 1 };
      expect(await thrown(platform.check(async () => JSON.stringify(answer), install!, '1.0.0'))).toThrow('available');
      expect(await platform.check(async () => JSON.stringify({ ...answer, available: null }), install!, '1.0.0')).toBeNull();
    }
    expect(await thrown(androidServerUpdates(env).inspect(join(root, 'wrong')))).toThrow('BOITE_DATA_DIR');
    expect(await thrown(androidServerUpdates({ ...env, BOITE_UI_DIR: join(root, 'bin') }).inspect(join(root, 'data')))).toThrow('BOITE_UI_DIR');
    const otherUi = join(root, 'releases', '2.0.0', 'ui');
    mkdirSync(otherUi, { recursive: true });
    expect(await thrown(androidServerUpdates({ ...env, BOITE_UI_DIR: otherUi }).inspect(join(root, 'data')))).toThrow('BOITE_UI_DIR');
    rmSync(join(release, 'managed-update.ts'));
    expect(await thrown(androidServerUpdates(env).inspect(join(root, 'data')))).toThrow('missing managed-update.ts');
  } finally { rmSync(temporary, { recursive: true, force: true }); }
});

test('Android platform accepts the bundled controller a signed release ships', async () => {
  // The release build bundles boite-server.ts: `export const X = 1;` becomes `var X = 1;` plus an `export { X }` list.
  const root = mkdtempSync(join(tmpdir(), 'boite-android-bundled-'));
  try {
    const release = join(root, 'releases', '1.0.0');
    mkdirSync(join(release, 'ui'), { recursive: true });
    mkdirSync(join(root, 'bin'));
    writeFileSync(join(root, 'bin', 'bun'), 'runtime');
    symlinkSync(release, join(root, 'current'), process.platform === 'win32' ? 'junction' : 'dir');
    writeFileSync(join(root, 'config.json'), JSON.stringify({ channel: 'nightly' }));
    const bundled = 'var MANAGED_UPDATE_PROTOCOL = 1;\nexport {\n  MANAGED_UPDATE_PROTOCOL,\n  main\n};\n';
    writeFileSync(join(root, 'boite-server.ts'), bundled);
    writeFileSync(join(release, 'boite-server.ts'), bundled);
    writeFileSync(join(release, 'managed-update.ts'), '// signed companion');
    const env = { BOITE_ANDROID_SERVER_ROOT: root, BOITE_DATA_DIR: join(root, 'data'), BOITE_CLI_DIR: join(root, 'cli'), BOITE_UI_DIR: join(release, 'ui') };
    expect(await androidServerUpdates(env).inspect(join(root, 'data'))).toMatchObject({ channel: 'nightly', controller: realpathSync(join(release, 'boite-server.ts')) });
    // A protocol this core does not speak, or a name that only mentions it, is still refused.
    for (const other of ['var MANAGED_UPDATE_PROTOCOL = 2;', '// MANAGED_UPDATE_PROTOCOL = 1 lands later']) {
      writeFileSync(join(root, 'boite-server.ts'), other);
      writeFileSync(join(release, 'boite-server.ts'), other);
      expect(await thrown(androidServerUpdates(env).inspect(join(root, 'data')))).toThrow('does not support managed updates');
    }
  } finally { rmSync(root, { recursive: true, force: true }); }
});

test('Android detection failures become a visible status error and cannot install', async () => {
  const h = await startTestCore({ serverUpdates: { androidPlatform: { inspect: async () => { throw new Error('controller missing managed updates support'); }, check: async () => null, launch: async () => {} } } });
  try {
    const c = await h.connect();
    expect(await c.call('core.updateStatus', { refresh: true })).toMatchObject({ phase: 'error', error: 'controller missing managed updates support' });
    expect(await thrown(c.call('core.updateInstall', { version: '2.0.0' }))).toThrow('version');
  } finally { await h.stop(); }
});

test('Android update policy blocks checks and installation before launching any worker', async () => {
  const f = await fixture();
  try {
    const c = await f.h.connect();
    await c.call('core.updateStatus', { refresh: true });
    const policy = spyOn(f.h.core.policy, 'update').mockReturnValue('off');
    try {
      expect(await thrown(c.call('core.updateStatus', { refresh: true }))).toThrow('updates.server');
      expect(await thrown(c.call('core.updateInstall', { version: '2.0.0-nightly.20261104' }))).toThrow('updates.server');
      expect(f.state.plan).toBe('');
      expect(f.state.stops).toBe(0);
    } finally { policy.mockRestore(); }
  } finally { await f.stop(); }
});

test('a restored core reads a worker result written after startup and clears an old failure after success', async () => {
  const f = await fixture();
  try {
    const c = await f.h.connect();
    writeFileSync(join(f.h.dataDir, 'server-update-result.json'), JSON.stringify({ error: 'new core failed; previous version runs again' }));
    expect(await c.call('core.updateStatus', {})).toMatchObject({ phase: 'error', error: 'new core failed; previous version runs again' });
    writeFileSync(join(f.h.dataDir, 'server-update-result.json'), JSON.stringify({ error: null }));
    expect(await c.call('core.updateStatus', {})).toMatchObject({ phase: 'idle', error: null });
  } finally { await f.stop(); }
});

test('Android controller JSON failures keep their deciding error in RPC status', async () => {
  const h = await startTestCore({ serverUpdates: { androidPlatform: {
    inspect: async () => ({ root: '', executable: process.execPath, controller: '', channel: 'nightly' }),
    check: async run => { await run(process.execPath, ['-e', 'console.log(JSON.stringify({ok:false,error:"the signed Android manifest is missing"}));process.exit(1)']); return null; },
    launch: async () => {},
  } } });
  try {
    const c = await h.connect();
    const status = await c.call('core.updateStatus', { refresh: true });
    expect(status.phase).toBe('error');
    expect(status.error).toContain('the signed Android manifest is missing');
  } finally { await h.stop(); }
});
