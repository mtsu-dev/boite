import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import type { RpcEvents, ThreadId } from '@boite/contracts';
import { connect, type CoreClient } from '../src/client.ts';
import { Core } from '../src/core.ts';
import { ByteRing } from '../src/keeper/byte-ring.ts';
import { KeeperClient, keeperEnabled, keeperToken, type KeptTerminal } from '../src/keeper/client.ts';
import { KEEPER_PROTOCOL, LineReader, keeperSocketPath, keeperTokenPath } from '../src/keeper/protocol.ts';
import { startServer, type RunningServer } from '../src/server.ts';
import { threadTerminalId } from '../src/terminals.ts';
import { echoThread, removeDir, startTestCore, waitFor, type TestCore } from './harness.ts';

/** A shell with the user's profile can take a few seconds to draw its first prompt. */
const SHELL_MS = 20_000;

function alive(pid: number): boolean {
  try { process.kill(pid, 0); return true; } catch { return false; }
}

function watch(client: CoreClient, id: string): { text: () => string; exited: () => boolean } {
  let text = '';
  let exited = false;
  client.on('terminal.output', (event: RpcEvents['terminal.output']) => { if (event.id === id) text += event.data; });
  client.on('terminal.exited', (event: RpcEvents['terminal.exited']) => { if (event.id === id) exited = true; });
  return { text: () => text, exited: () => exited };
}

/** What `main` does on a restart: drain, stop serving, close. */
async function restart(h: TestCore): Promise<void> {
  await h.core.drain();
  await h.server.stop();
  await h.core.close();
}

interface Next { core: Core; server: RunningServer; client: CoreClient }

async function startNext(h: TestCore): Promise<Next> {
  const core = new Core({ dataDir: h.dataDir, token: h.token, onShutdown: () => undefined });
  const server = startServer({ core, host: '127.0.0.1', port: 0 });
  const client = await connect(server.url, h.token);
  return { core, server, client };
}

/** A keeper of its own data directory, and the shell it starts there. */
async function keptShell(cmd: string, args: string[], logs: string[] = []): Promise<{ client: KeeperClient; kept: KeptTerminal; text: () => string; dataDir: string }> {
  const dataDir = mkdtempSync(join(tmpdir(), 'boite-keeper-'));
  const client = new KeeperClient({ dataDir, log: (_level, message) => logs.push(message) });
  const kept = await client.spawnTerminal({ kind: 'test' }, cmd, args, { cwd: dataDir, env: { ...process.env, PS1: '$ ' }, cols: 80, rows: 24 });
  shellPids.push(kept.pid);
  keeperPids.push(client.keeperPid!);
  sockets.push(client.socketPath);
  let text = '';
  kept.onData((bytes) => { text = (text + new TextDecoder().decode(bytes)).slice(-4096); });
  kept.attach();
  return { client, kept, text: () => text, dataDir };
}

const saved = { keeper: process.env.BOITE_KEEPER, idle: process.env.BOITE_KEEPER_IDLE_MS };
let keeperPids: number[] = [];
let shellPids: number[] = [];
let sockets: string[] = [];

/** Ends a captured process that may exit on its own meanwhile. */
function kill(pid: number): void {
  try { process.kill(pid, 'SIGKILL'); }
  catch (error) { if ((error as NodeJS.ErrnoException).code !== 'ESRCH') throw error; }
}

beforeEach(() => {
  process.env.BOITE_KEEPER = '1';
  // The keeper this test starts goes away a second after its last shell.
  process.env.BOITE_KEEPER_IDLE_MS = '1000';
  keeperPids = [];
  shellPids = [];
  sockets = [];
});

afterEach(async () => {
  for (const [name, value] of [['BOITE_KEEPER', saved.keeper], ['BOITE_KEEPER_IDLE_MS', saved.idle]] as const) {
    if (value === undefined) delete process.env[name]; else process.env[name] = value;
  }
  // Only the pids this test captured: the shells first, then their keeper.
  for (const pid of shellPids) kill(pid);
  for (const pid of keeperPids) {
    await waitFor(() => !alive(pid), 5_000).catch(() => kill(pid));
  }
  // A stopped keeper leaves its lock file: the next keeper of that directory takes it again.
  for (const socket of sockets) rmSync(`${socket}.lock`, { force: true });
}, 15_000);

describe.skipIf(!keeperEnabled({ BOITE_KEEPER: '1' }))('keeper', () => {
  test('a thread shell survives a core restart with what it printed meanwhile', async () => {
    const h = await startTestCore({ onShutdown: () => undefined });
    let next: Next | null = null;
    try {
      const client = await h.connect();
      const { threadId } = await echoThread(h, client);
      const id = threadTerminalId(threadId);
      const first = watch(client, id);
      await client.call('terminals.open', { threadId, cols: 80, rows: 24 });
      const pidFile = join(h.dataDir, 'shell.pid');
      // Arithmetic, so the typed command itself never matches what the test waits for.
      h.core.terminals.write(id, `echo $$ > ${pidFile}; echo before-$((40+2))\r`);
      await waitFor(() => first.text().includes('before-42'), SHELL_MS);
      const pid = Number(readFileSync(pidFile, 'utf8').trim());
      shellPids.push(pid);
      keeperPids.push(h.core.terminals.keeper!.keeperPid!);
      sockets.push(h.core.terminals.keeper!.socketPath);
      // Printed while no core is attached: only the keeper sees it.
      h.core.terminals.write(id, `(sleep 1; echo during-$((50+5))) &\r`);
      await Bun.sleep(100);

      await restart(h);
      expect(alive(pid)).toBe(true);
      await Bun.sleep(1_500);

      next = await startNext(h);
      const listed = await next.client.call('terminals.list', { threadId });
      expect(listed.map((terminal) => terminal.id)).toEqual([id]);
      const second = watch(next.client, id);
      const state = await next.client.call('terminals.open', { threadId, cols: 100, rows: 30 });
      expect(state.output).toContain('before-42');
      await waitFor(() => (state.output + second.text()).includes('during-55'), 5_000);
      // The same shell answers the next core's input.
      next.core.terminals.write(id, `echo $$-after-$((60+6))\r`);
      await waitFor(() => second.text().includes(`${pid}-after-66`), 5_000);

      await next.client.call('terminals.close', { id });
      await waitFor(() => !alive(pid), 5_000);
      expect(second.exited() || !next.core.terminals.has(id)).toBe(true);
    } finally {
      if (next !== null) {
        next.client.close();
        await next.server.stop();
        await next.core.close();
      }
      delete process.env.BOITE_DATA_DIR;
      await removeDir(h.dataDir);
    }
  }, 60_000);

  test('a core is ready once the shells it took back hold what they printed', async () => {
    const h = await startTestCore({ onShutdown: () => undefined });
    let core: Core | null = null;
    let id = '';
    try {
      const client = await h.connect();
      const { threadId } = await echoThread(h, client);
      id = threadTerminalId(threadId);
      const out = watch(client, id);
      await client.call('terminals.open', { threadId, cols: 80, rows: 24 });
      const pidFile = join(h.dataDir, 'shell.pid');
      h.core.terminals.write(id, `echo $$ > ${pidFile}; echo kept-$((3+4))\r`);
      await waitFor(() => out.text().includes('kept-7') && existsSync(pidFile), SHELL_MS);
      shellPids.push(Number(readFileSync(pidFile, 'utf8').trim()));
      keeperPids.push(h.core.terminals.keeper!.keeperPid!);
      sockets.push(h.core.terminals.keeper!.socketPath);
      await restart(h);

      // Opened in the tick `ready` settles: no keeper frame can arrive in between.
      core = new Core({ dataDir: h.dataDir, token: h.token, onShutdown: () => undefined });
      await core.terminals.ready;
      const state = await core.terminals.openThreadKept(threadId, 100, 30);
      expect(state.output).toContain('kept-7');
    } finally {
      // The shell goes first: its keeper, holding nothing, then exits and takes its socket with it.
      await core?.terminals.close(id);
      await core?.close();
      delete process.env.BOITE_DATA_DIR;
      await removeDir(h.dataDir);
    }
  }, 60_000);

  test('a kept shell closed before the next core has taken it back stays closed', async () => {
    const h = await startTestCore({ onShutdown: () => undefined });
    let next: Next | null = null;
    try {
      const client = await h.connect();
      const { threadId } = await echoThread(h, client);
      const id = threadTerminalId(threadId);
      const out = watch(client, id);
      await client.call('terminals.open', { threadId, cols: 80, rows: 24 });
      const pidFile = join(h.dataDir, 'shell.pid');
      h.core.terminals.write(id, `echo $$ > ${pidFile}; echo up-$((2+2))\r`);
      await waitFor(() => out.text().includes('up-4') && existsSync(pidFile), SHELL_MS);
      const pid = Number(readFileSync(pidFile, 'utf8').trim());
      shellPids.push(pid);
      keeperPids.push(h.core.terminals.keeper!.keeperPid!);
      sockets.push(h.core.terminals.keeper!.socketPath);
      await restart(h);

      // Asked while the new core still waits for the keeper's list.
      const core = new Core({ dataDir: h.dataDir, token: h.token, onShutdown: () => undefined });
      expect(core.terminals.has(id)).toBe(false);
      const closed = core.terminals.close(id);
      const server = startServer({ core, host: '127.0.0.1', port: 0 });
      next = { core, server, client: await connect(server.url, h.token) };
      await closed;
      await core.terminals.ready;
      expect(core.terminals.has(id)).toBe(false);
      await waitFor(() => !alive(pid), 5_000);
    } finally {
      if (next !== null) {
        next.client.close();
        await next.server.stop();
        await next.core.close();
      }
      delete process.env.BOITE_DATA_DIR;
      await removeDir(h.dataDir);
    }
  }, 60_000);

  test('an explicit stop ends the shells the keeper holds', async () => {
    const h = await startTestCore({ onShutdown: () => undefined });
    try {
      const client = await h.connect();
      const { threadId } = await echoThread(h, client);
      const id = threadTerminalId(threadId);
      const out = watch(client, id);
      await client.call('terminals.open', { threadId, cols: 80, rows: 24 });
      const pidFile = join(h.dataDir, 'shell.pid');
      h.core.terminals.write(id, `echo $$ > ${pidFile}; echo up-$((1+1))\r`);
      await waitFor(() => out.text().includes('up-2') && existsSync(pidFile), SHELL_MS);
      const pid = Number(readFileSync(pidFile, 'utf8').trim());
      shellPids.push(pid);
      keeperPids.push(h.core.terminals.keeper!.keeperPid!);
      sockets.push(h.core.terminals.keeper!.socketPath);

      expect(h.core.requestShutdown(true)).toBe(true);
      await restart(h);
      await waitFor(() => !alive(pid), 5_000);
    } finally {
      delete process.env.BOITE_DATA_DIR;
      await removeDir(h.dataDir);
    }
  }, 60_000);

  test('a core the keeper dropped for not reading takes its shell back with what it missed', async () => {
    const logs: string[] = [];
    // 30 MB while this core does not read: past the 16 MiB the keeper queues for it.
    const { client, kept, text, dataDir } = await keptShell('/bin/sh', ['-c', 'sleep 0.3; head -c 30000000 /dev/zero | tr "\\0" x; echo; echo end-$((2+3)); exec sleep 300'], logs);
    try {
      // Keep this reader blocked until the keeper confirms that its queue overflowed.
      const logFile = join(dataDir, 'logs', 'keeper.log');
      const overflow = 'a core stopped reading: its connection is dropped';
      const deadline = performance.now() + SHELL_MS;
      while (performance.now() < deadline && !readFileSync(logFile, 'utf8').includes(overflow)) Bun.sleepSync(20);
      expect(readFileSync(logFile, 'utf8')).toContain(overflow);
      await waitFor(() => text().includes('end-5'), 30_000);
      expect(logs.some((line) => line.includes('1 kept processes attached again'))).toBe(true);
      expect(kept.running).toBe(true);
      expect(alive(kept.pid)).toBe(true);
    } finally {
      kept.release();
      client.close();
      rmSync(dataDir, { recursive: true, force: true });
    }
  }, 60_000);

  test('ending a shell ends a job it started in a group of its own', async () => {
    const { client, kept, text, dataDir } = await keptShell('bash', ['--norc', '--noprofile', '-i']);
    try {
      // An interactive shell gives the job its own group, and nohup makes it ignore the hang-up.
      kept.write('nohup sleep 300 >/dev/null 2>&1 & echo job-$((6*7))-$!\r');
      await waitFor(() => /job-42-\d+/.test(text()), SHELL_MS);
      const job = Number(/job-42-(\d+)/.exec(text())![1]);
      shellPids.push(job);
      kept.release();
      await waitFor(() => !alive(kept.pid) && !alive(job), 5_000);
    } finally {
      client.close();
      rmSync(dataDir, { recursive: true, force: true });
    }
  }, 60_000);

  test('closing a shell or archiving its thread while the keeper starts it ends that shell', async () => {
    const h = await startTestCore({ onShutdown: () => undefined });
    try {
      const client = await h.connect();
      const first = (await echoThread(h, client)).threadId;
      const closed = threadTerminalId(first);
      const { threadId } = await echoThread(h, client);
      const id = threadTerminalId(threadId);
      // The first shells start a keeper, which takes longer than the close and the archive.
      const settled = (call: Promise<unknown>) => call.then(() => 'opened', (error: unknown) => String(error));
      const firstOpening = settled(client.call('terminals.open', { threadId: first, cols: 80, rows: 24 }));
      const opening = settled(client.call('terminals.open', { threadId, cols: 80, rows: 24 }));
      const closing = client.call('terminals.close', { id: closed });
      await client.call('threads.archive', { threadId, archived: true });
      await closing;
      await firstOpening;
      keeperPids.push(h.core.terminals.keeper!.keeperPid!);
      sockets.push(h.core.terminals.keeper!.socketPath);
      expect(h.core.terminals.has(closed)).toBe(false);
      await waitFor(() => h.core.procs.liveCount(closed as ThreadId) === 0, 5_000);
      expect(await opening).toContain('archived');
      expect(h.core.terminals.has(id)).toBe(false);
      await waitFor(() => h.core.procs.liveCount(id as ThreadId) === 0, 5_000);
    } finally {
      await h.core.drain();
      await h.server.stop();
      await h.core.close();
      delete process.env.BOITE_DATA_DIR;
      await removeDir(h.dataDir);
    }
  }, 60_000);

  test('a keeper that stays connected but never answers a launch leaves the thread shell on the core', async () => {
    const runtime = process.env.XDG_RUNTIME_DIR;
    // Short on purpose: a macOS socket path holds 104 bytes, and TMPDIR there is already long.
    const root = mkdtempSync('/tmp/bk-');
    let standIn: ReturnType<typeof Bun.spawn> | undefined;
    let mute: ReturnType<typeof Bun.listen> | undefined;
    let h: TestCore | undefined;
    try {
      process.env.XDG_RUNTIME_DIR = root;
      const dataDir = join(root, 'data');
      mkdirSync(dataDir);
      mkdirSync(join(root, 'boite'));
      // A stand-in pid for the keeper: the core may signal it, never this test's own process.
      const fake = Bun.spawn([process.execPath, '-e', 'setTimeout(() => {}, 60000)']);
      standIn = fake;
      // It welcomes the core, then never answers a spawn: connected, but no longer working.
      mute = Bun.listen({
        unix: keeperSocketPath(dataDir),
        socket: {
          data(socket, bytes) {
            for (const line of new TextDecoder().decode(bytes).split('\n')) {
              if (line.includes('"op":"hello"')) socket.write(`${JSON.stringify({ op: 'welcome', protocol: KEEPER_PROTOCOL, version: 'test', pid: fake.pid, processes: [] })}\n`);
            }
          },
        },
      });
      h = await startTestCore({ dataDir, onShutdown: () => undefined });
      const client = await h.connect();
      const { threadId } = await echoThread(h, client);
      const id = threadTerminalId(threadId);
      const shell = watch(client, id);
      const core = h.core;
      await waitFor(() => core.terminals.keeper!.connected, 5_000);
      await client.call('terminals.open', { threadId, cols: 80, rows: 24 });
      expect(core.terminals.keeper!.connected).toBe(true);
      core.terminals.write(id, `echo $PPID-parent-$((70+8))\r`);
      await waitFor(() => shell.text().includes(`${process.pid}-parent-78`), SHELL_MS);
      await client.call('terminals.close', { id });
      client.close();
    } finally {
      if (h !== undefined) {
        await h.core.drain();
        await h.server.stop();
        await h.core.close();
      }
      mute?.stop(true);
      standIn?.kill('SIGKILL');
      if (runtime === undefined) delete process.env.XDG_RUNTIME_DIR; else process.env.XDG_RUNTIME_DIR = runtime;
      delete process.env.BOITE_DATA_DIR;
      rmSync(root, { recursive: true, force: true });
    }
  }, 40_000);

  test('a keeper that does not start leaves the thread shell on the core', async () => {
    const blocked = mkdtempSync(join(tmpdir(), 'boite-keeper-blocked-'));
    writeFileSync(join(blocked, 'file'), '');
    const runtime = process.env.XDG_RUNTIME_DIR;
    // Under a file: the keeper cannot make its socket's directory and exits.
    process.env.XDG_RUNTIME_DIR = join(blocked, 'file', 'runtime');
    const h = await startTestCore({ onShutdown: () => undefined });
    try {
      const client = await h.connect();
      const { threadId } = await echoThread(h, client);
      const id = threadTerminalId(threadId);
      const shell = watch(client, id);
      await client.call('terminals.open', { threadId, cols: 80, rows: 24 });
      expect(h.core.terminals.keeper!.connected).toBe(false);
      // Its parent is this core, not a keeper.
      h.core.terminals.write(id, `echo $PPID-parent-$((70+7))\r`);
      await waitFor(() => shell.text().includes(`${process.pid}-parent-77`), SHELL_MS);
      const warned = await h.core.logs.query({ source: 'keeper', threadId, minLevel: 'warn' });
      expect(warned.some((log) => log.event === 'keeper.terminal-direct')).toBe(true);
      await client.call('terminals.close', { id });
      client.close();
    } finally {
      await h.core.drain();
      await h.server.stop();
      await h.core.close();
      if (runtime === undefined) delete process.env.XDG_RUNTIME_DIR; else process.env.XDG_RUNTIME_DIR = runtime;
      delete process.env.BOITE_DATA_DIR;
      await removeDir(h.dataDir);
      rmSync(blocked, { recursive: true, force: true });
    }
  }, 30_000);

  test('a keeper told to stop says so as a lifecycle line, not a warning', async () => {
    const logs: string[] = [];
    const dataDir = mkdtempSync(join(tmpdir(), 'boite-keeper-'));
    const client = new KeeperClient({ dataDir, log: (level, message) => logs.push(`${level} ${message}`) });
    try {
      const kept = await client.spawnTerminal({ kind: 'test' }, 'sh', [], { cwd: dataDir, env: { ...process.env }, cols: 80, rows: 24 });
      shellPids.push(kept.pid);
      keeperPids.push(client.keeperPid!);
      sockets.push(client.socketPath);
      process.kill(client.keeperPid!, 'SIGTERM');
      await waitFor(() => logs.some((line) => line.includes('the keeper stops')), 5_000);
      expect(logs.find((line) => line.includes('the keeper stops'))).toBe('info the keeper stops: SIGTERM');
    } finally {
      client.close();
      await removeDir(dataDir);
    }
  }, 30_000);
});

test('the keeper is on by default on Linux and macOS, and BOITE_KEEPER=0 turns it off', () => {
  expect(keeperEnabled({}, 'linux')).toBe(true);
  expect(keeperEnabled({}, 'darwin')).toBe(true);
  expect(keeperEnabled({ BOITE_KEEPER: '0' }, 'linux')).toBe(false);
  expect(keeperEnabled({}, 'win32')).toBe(false);
});

test('the keeper keeps the last bytes of a shell, whatever the chunks', () => {
  const ring = new ByteRing(8);
  ring.push(new TextEncoder().encode('abc'));
  ring.push(new TextEncoder().encode('defgh'));
  ring.push(new TextEncoder().encode('ijklmnopqrst'));
  expect(new TextDecoder().decode(ring.bytes())).toBe('mnopqrst');
  ring.push(new TextEncoder().encode('uv'));
  expect(new TextDecoder().decode(ring.bytes())).toBe('opqrstuv');
});

test('a keeper frame longer than the limit is refused, whole or cut', () => {
  const encode = (text: string): Uint8Array => new TextEncoder().encode(text);
  expect(new LineReader(8).push(encode('{"a":1}\n{"b":2}\n'))).toEqual(['{"a":1}', '{"b":2}']);
  expect(() => new LineReader(8).push(encode('{"a":"0123456789"}\n'))).toThrow('without a line break');
  expect(() => new LineReader(8).push(encode('{"a":"0123456789'))).toThrow('without a line break');
  // A frame cut over many reads, one of them inside a character, comes whole; so does the limit across the cuts.
  const frame = encode('{"a":"été"}\n{"b":2}\n');
  const reader = new LineReader(12), read: string[] = [];
  for (const byte of frame) read.push(...reader.push(Uint8Array.of(byte)));
  expect(read).toEqual(['{"a":"été"}', '{"b":2}']);
  const cut = new LineReader(8);
  expect(cut.push(encode('{"a":'))).toEqual([]);
  expect(() => cut.push(encode('"0123"'))).toThrow('without a line break');
});

test('a keeper token file cut short is replaced by a new token', () => {
  const dataDir = mkdtempSync(join(tmpdir(), 'boite-keeper-'));
  try {
    writeFileSync(keeperTokenPath(dataDir), '{"tok');
    const token = keeperToken(dataDir);
    expect(token.length).toBeGreaterThanOrEqual(32);
    expect(keeperToken(dataDir)).toBe(token);
  } finally { rmSync(dataDir, { recursive: true, force: true }); }
});
