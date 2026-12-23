import { afterEach, beforeEach, expect, test } from 'bun:test';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import type { ThreadId, Turn, TurnStatus } from '@boite/contracts';
import { startCore } from '../../../tests/e2e/lib/core.ts';
import { connect } from '../src/client.ts';
import { removeDir } from '../src/fs-retry.ts';
import { Journal } from '../src/journal.ts';
import { pluginLaunch } from '../src/plugins/launch.ts';

const entry = join(import.meta.dir, '../src/main.ts');
let dir: string;
let dataDir: string;

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), 'boite-main-entry-'));
  dataDir = join(dir, 'data');
  mkdirSync(dataDir);
});

// Every child here has exited before its test ends: spawnSync returns after it,
// and each core is awaited through `exited` or `stop`. Windows can still refuse
// the directory for a moment (EBUSY on runners on 2026-10-15 and 2026-10-18,
// right after the compiled core shut down), and Bun's rm tries only once.
afterEach(async () => {
  const left: string[] = [];
  await removeDir(dir, (message) => left.push(message), 50);
  expect(left).toEqual([]);
});

test.each(['cli', 'pair', 'update-apply', 'update-recover'])('%s reaches its command path without loading the server runtime', (command) => {
  const guard = join(dir, 'runtime-guard.ts');
  writeFileSync(guard, String.raw`
    import { plugin } from 'bun';
    plugin({ name: 'command-runtime-guard', setup(build) {
      build.onLoad({ filter: /packages[\\/]core[\\/]src[\\/](core|server|journal)\.ts$/ }, () => {
        throw new Error('server runtime loaded on command path');
      });
    } });
  `);
  const args = command === 'cli' ? ['--help'] : command === 'pair' ? ['--data-dir', dataDir] : [];
  const run = Bun.spawnSync([process.execPath, '--preload', guard, entry, command, ...args], {
    env: { ...process.env, BOITE_DATA_DIR: dataDir, BOITE_HOST_AGENTS: '0', BOITE_UI_DIR: join(dir, 'missing-ui'), BOITE_TELEMETRY_URL: '' },
    stdout: 'pipe', stderr: 'pipe', windowsHide: true,
  });
  expect(run.exitCode).toBe(command === 'cli' ? 0 : 1);
  expect(run.stdout.toString()).toBe('');
  const error = run.stderr.toString();
  if (command === 'cli') {
    expect(error).toStartWith('usage: boite');
    expect(error).toEndWith("ends Boite's flags: the words after it are the command's\n");
  } else if (command === 'pair') {
    expect(error).toBe(`boite-core pair: no core has run on ${dataDir}: ${join(dataDir, 'core.json')} does not exist. Start the core first.\n`);
  } else {
    expect(error).toBe(`boite-core update: ${command} expects a private server update plan on Linux\n`);
  }
  expect(readdirSync(dataDir)).toEqual([]);
});

test('a command piped into a reader that stopped early, as `boite delegate list | head` does, ends quietly', async () => {
  // Rows written once the reader is gone, as a long list's later rows are.
  const late = join(dir, 'late-rows.ts');
  writeFileSync(late, `setTimeout(() => { for (let i = 0; i < 2000; i++) process.stdout.write('row ' + i + ' ' + 'x'.repeat(80) + '\\n'); }, 300);\n`);
  const child = Bun.spawn([process.execPath, '--preload', late, entry, 'cli', '--help'], {
    env: { ...process.env, BOITE_DATA_DIR: dataDir, BOITE_HOST_AGENTS: '0', BOITE_TELEMETRY_URL: '' },
    stdout: 'pipe', stderr: 'pipe', windowsHide: true,
  });
  await child.stdout.cancel();
  const [code, error] = await Promise.all([child.exited, new Response(child.stderr).text()]);
  expect(error).not.toContain('EPIPE');
  expect(code).toBe(0);
});

test('a refused listen closes the initialized core and releases its data lock', async () => {
  const busy = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response('occupied') });
  const child = Bun.spawn([process.execPath, entry, '--host', '127.0.0.1', '--port', String(busy.port), '--data-dir', dataDir], {
    env: { ...process.env, BOITE_HOST_AGENTS: '0', BOITE_UI_DIR: '', BOITE_TELEMETRY_URL: '', BOITE_ECHO: '1' },
    stdout: 'pipe', stderr: 'pipe', windowsHide: true,
  });
  const deadline = setTimeout(() => child.kill(), 10_000);
  try {
    const [code, out, err] = await Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()]);
    expect(code).toBe(1);
    expect(out).not.toContain('boite-core ready');
    expect(err).toMatch(/Failed to start server|EADDRINUSE|address.*in use/i);
    expect(existsSync(join(dataDir, 'core.lock'))).toBe(false);
  } finally {
    clearTimeout(deadline);
    if (child.exitCode === null) child.kill();
    await child.exited;
    busy.stop(true);
  }
}, 15_000);

// Bun reads a file that starts with its `// @bun` directive as Latin-1 and
// skips its own transpiler, so one UTF-8 character in such a chunk turns its
// strings into mojibake, and in an identifier makes the chunk fail to load:
// `{μs:.001}` failed every ACP turn of the Windows desktop core with
// "Invalid character '\u00bc'" (2026-12-17).
test('every chunk the script bundle hands Bun as-is is ASCII and loads', async () => {
  const bundle = join(dir, 'core');
  const build = Bun.spawnSync([process.execPath, join(import.meta.dir, '../bin/build.ts'), '--outdir', bundle], {
    stdout: 'pipe', stderr: 'pipe', windowsHide: true,
  });
  expect(build.stderr.toString()).toBe('');
  expect(build.exitCode).toBe(0);

  const loaded: string[] = [];
  const nonAscii: string[] = [];
  for (const name of readdirSync(bundle).filter(name => name.startsWith('chunk-') && name.endsWith('.js'))) {
    const source = readFileSync(join(bundle, name), 'utf8');
    if (!source.startsWith('// @bun\n')) continue;
    const at = source.search(/[^\x00-\x7f]/);
    if (at >= 0) nonAscii.push(`${name}: ${JSON.stringify(source.slice(Math.max(0, at - 30), at + 10))}`);
    loaded.push(name);
  }
  expect(nonAscii).toEqual([]);
  expect(loaded.length).toBeGreaterThan(0);
  // The duration units of the Antigravity output reader, the first identifier that broke.
  const units = loaded.find(name => readFileSync(join(bundle, name), 'utf8').match(/\\u03bcs/i) !== null);
  expect(units).toBeDefined();
  await import(pathToFileURL(join(bundle, units!)).href);
});

test('the bundled artifact worker scans the journal from beside the Windows sidecar', async () => {
  const bundle = join(dir, 'core');
  const build = Bun.spawnSync([process.execPath, join(import.meta.dir, '../bin/build.ts'), '--outdir', bundle], {
    stdout: 'pipe', stderr: 'pipe', windowsHide: true,
  });
  expect(build.stderr.toString()).toBe('');
  expect(build.exitCode).toBe(0);

  // The installer puts the worker beside the executable and the split chunks in core/.
  const workerFile = join(dir, 'artifact-retention-worker.js');
  copyFileSync(join(bundle, 'artifact-retention-worker.js'), workerFile);
  const journalFile = join(dataDir, 'journal.db');
  new Journal(journalFile).close();

  const worker = new Worker(pathToFileURL(workerFile));
  try {
    const reply = await new Promise<unknown>((resolve, reject) => {
      worker.onmessage = event => resolve(event.data);
      worker.onerror = event => reject(new Error(event.message));
      worker.postMessage(journalFile);
    });
    expect(reply).toEqual({ ids: [] });
  } finally {
    worker.terminate();
  }
});

test('the bytecode compiled launcher runs commands and starts a core that shuts down cleanly', async () => {
  const binary = join(dir, process.platform === 'win32' ? 'core.exe' : 'core');
  // The flags of bin/compile.ts on the running Bun. A `--target` other than this
  // Bun's own build (the baseline one on x64) makes `bun build` fetch that
  // runtime from npm with no deadline: a stalled download hung this test past
  // its timeout on a Windows runner (2026-10-15).
  const started = Date.now();
  const build = Bun.spawnSync([
    process.execPath, 'build', '--compile',
    '--minify-whitespace', '--minify-syntax', '--splitting', '--bytecode', '--bytecode-depth=1', '--format=esm', '--env=BOITE_RELEASE_*',
    'src/compiled-main.ts', 'src/artifact-retention-worker.ts', 'src/platform/linux-tcp-worker.ts', '--outfile', binary,
  ], { cwd: join(import.meta.dir, '..'), stdout: 'pipe', stderr: 'pipe', windowsHide: true });
  expect({ code: build.exitCode, stderr: build.stderr.toString().slice(-2000), ms: Date.now() - started }).toMatchObject({ code: 0 });
  if (process.platform === 'win32') {
    const workers = Bun.spawnSync([
      process.execPath, 'build', 'src/platform/windows/jobs-worker.ts', 'src/platform/windows/guard-worker.ts',
      '--target=bun', '--outdir', dir, '--entry-naming', '[name].[ext]', '--minify-whitespace', '--minify-syntax',
    ], { cwd: join(import.meta.dir, '..'), stdout: 'pipe', stderr: 'pipe', windowsHide: true });
    expect(workers.exitCode).toBe(0);
  }
  for (const [args, code, message] of [
    [['cli', '--help'], 0, 'usage: boite'],
    [['pair', '--data-dir', dataDir], 1, 'boite-core pair: no core has run'],
    [['accounts', '--json', '--data-dir', dataDir], 1, 'boite-core accounts: no core has run'],
    [['update-apply'], 1, 'boite-core update: update-apply expects'],
  ] as const) {
    const run = Bun.spawnSync([binary, ...args], {
      env: { ...process.env, BOITE_DATA_DIR: dataDir, BOITE_HOST_AGENTS: '0', BOITE_UI_DIR: join(dir, 'missing-ui'), BOITE_TELEMETRY_URL: '' },
      stdout: 'pipe', stderr: 'pipe', windowsHide: true,
    });
    expect(run.exitCode).toBe(code);
    expect(run.stdout.toString()).toBe('');
    expect(run.stderr.toString()).toStartWith(message);
  }
  // A bun plugin runs on this executable as its own entry point, reads no
  // .env from its directory, and a program it starts is the core again.
  const plugin = join(dir, 'plugin.js');
  writeFileSync(plugin, `import { spawnSync } from 'node:child_process';
const child = spawnSync(process.execPath, ['cli', '--help'], { encoding: 'utf8' });
console.log(JSON.stringify({ main: import.meta.main, args: process.argv.slice(2), beBun: process.env.BUN_BE_BUN ?? null, dotEnv: process.env.FROM_DOT_ENV ?? null, child: child.stderr.slice(0, 12) }));`);
  writeFileSync(join(dir, '.env'), 'FROM_DOT_ENV=1\n');
  const launch = pluginLaunch(plugin, ['hello-threads', '--json'], {}, join(dir, 'plugin-data'), true);
  const ran = Bun.spawnSync([binary, ...launch.args], { cwd: dir, env: { ...process.env, ...launch.env }, stdout: 'pipe', stderr: 'pipe', windowsHide: true });
  expect({ out: ran.stdout.toString(), err: ran.stderr.toString() }).toMatchObject({ err: '' });
  expect(JSON.parse(ran.stdout.toString())).toEqual({ main: true, args: ['hello-threads', '--json'], beBun: null, dotEnv: null, child: 'usage: boite' });
  for (const mode of process.platform === 'win32' ? ['http'] : ['signal', 'http']) {
    const shutdownDataDir = join(dir, mode);
    const core = await startCore({ command: [binary], dataDir: shutdownDataDir });
    let stopped = false;
    const deadline = setTimeout(() => { if (!stopped) process.kill(core.pid, 'SIGKILL'); }, 10_000);
    try {
      expect((await fetch(`${core.url}/health`)).status).toBe(200);
      if (mode === 'http') {
        const client = await connect(core.url, core.token);
        try {
          const project = await client.call('projects.add', { path: shutdownDataDir, name: 'Search fixture' });
          const account = (await client.call('accounts.list', {})).find(a => a.providerId === 'echo')!;
          const source = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Caller' });
          const target = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Search target' });
          for (const thread of [source, target]) await client.call('collaboration.configure', { threadId: thread.id, config: { mode: 'brief', remote: false, resources: '', paused: false } });
          const result = await client.call('collaboration.search', { threadId: source.id, query: 'target' });
          expect(result.matches).toMatchObject([{ threadId: target.id, matched: ['title'] }]);
        } finally { client.close(); }
        const response = await fetch(`${core.url}/shutdown`, { method: 'POST', headers: { Authorization: `Bearer ${core.token}` } });
        expect(response.status).toBe(202);
        expect(await response.json()).toEqual({ ok: true, pid: core.pid });
      } else process.kill(core.pid, 'SIGTERM');
      const code = await core.exited;
      stopped = true;
      expect(code).toBe(0);
      expect(core.output()).toContain('boite-core ready');
      expect(existsSync(join(shutdownDataDir, 'core.lock'))).toBe(false);
    } finally {
      clearTimeout(deadline);
      if (!stopped) await core.stop();
    }
  }
}, 60_000);

test('normal core startup does not load the CLI command graph', async () => {
  const guard = join(dir, 'cli-guard.ts');
  writeFileSync(guard, String.raw`
    import { plugin } from 'bun';
    plugin({ name: 'server-cli-guard', setup(build) {
      build.onLoad({ filter: /packages[\\/]core[\\/]src[\\/]cli\.ts$/ }, () => {
        throw new Error('CLI command graph loaded on server path');
      });
    } });
  `);
  const core = await startCore({ command: [process.execPath, '--preload', guard, entry], dataDir });
  try {
    expect((await fetch(`${core.url}/health`)).status).toBe(200);
  } finally {
    await core.stop();
  }
}, 35_000);

test('a fatal error cuts its turns as a crash does, and the next core resumes them', async () => {
  const trigger = join(dir, 'fail');
  const preload = join(dir, 'fail-on-demand.ts');
  writeFileSync(preload, `import { existsSync } from 'node:fs';
const timer = setInterval(() => {
  if (!existsSync(${JSON.stringify(trigger)})) return;
  clearInterval(timer);
  throw new Error('an error nobody expected');
}, 20);`);
  const cores = [await startCore({ command: [process.execPath, '--preload', preload, entry], dataDir })];
  const until = async (client: Awaited<ReturnType<typeof connect>>, threadId: ThreadId, statuses: TurnStatus[]): Promise<Turn[]> => {
    for (const end = Date.now() + 20_000; ;) {
      const { turns } = await client.call('threads.get', { threadId });
      const seen = turns.map(turn => turn.status);
      if (seen.join() === statuses.join()) return turns;
      if (Date.now() > end) throw new Error(`the turns are ${seen.join()}, not ${statuses.join()}`);
      await Bun.sleep(50);
    }
  };
  try {
    const client = await connect(cores[0]!.url, cores[0]!.token);
    const project = await client.call('projects.add', { path: dir, name: 'Fatal error' });
    const account = (await client.call('accounts.list', {})).find(a => a.providerId === 'echo')!;
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'A long job' });
    const cut = await client.call('turns.start', { threadId: thread.id, prompt: 'work [sleep:60000]' });
    await until(client, thread.id, ['running']);
    client.close();
    writeFileSync(trigger, '');
    expect(await cores[0]!.exited).toBe(1);
    expect(cores[0]!.output()).toContain('boite-core uncaught exception: Error: an error nobody expected');
    expect(existsSync(join(dataDir, 'core.lock'))).toBe(false);

    cores.push(await startCore({ command: [process.execPath, entry], dataDir }));
    const reader = await connect(cores[1]!.url, cores[1]!.token);
    try {
      const turns = await until(reader, thread.id, ['error', 'done']);
      expect(turns[0]!.id).toBe(cut.id);
    } finally { reader.close(); }
  } finally {
    for (const core of cores) await core.stop({ keepDataDir: true });
  }
}, 60_000);
