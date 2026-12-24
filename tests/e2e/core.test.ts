import { existsSync, mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { PROTOCOL_VERSION, RPC_PATH, RpcCloseCode } from '../../packages/contracts/src/index.ts';
import type {
  Account,
  MessagePart,
  Project,
  ThreadSummary,
  Usage,
} from '../../packages/contracts/src/index.ts';
import { connect, type CoreClient } from '../../packages/core/src/client.ts';
import { CORE_VERSION, removeDirectory, STAMPED_CORE_VERSION, startCore, type RunningCore } from './lib/core.ts';
import { startWatched, type WatchedProcess } from './lib/watched-process.ts';

const TIMEOUT = 60_000;

let core: RunningCore;
let client: CoreClient;
let projectDir: string;
let project: Project;
let thread: ThreadSummary;
let traced: WatchedProcess;
let firstTurnUsage: Usage | null = null;

beforeAll(async () => {
  core = await startCore();
  client = await connect(core.url, core.token);
  projectDir = mkdtempSync(join(tmpdir(), 'boite-e2e-project-'));
}, 30_000);

afterAll(async () => {
  client?.close();
  await core?.stop();
  if (projectDir !== undefined) await removeDirectory(projectDir);
}, 30_000);

test(
  'hello answers with a core that can trace',
  () => {
    expect(client.core.protocolVersion).toBe(PROTOCOL_VERSION);
    expect(client.core.channel).toBe('stable');
    expect(client.core.pid).toBeGreaterThan(0);
    expect(client.core.endpoint.port).toBe(core.port);
    expect(client.core.dataDir).toBe(core.dataDir);
    expect(client.core.trace.mode).toBe(process.platform === 'win32' ? 'events' : 'poll');
    expect(client.core.trace.note.length).toBeGreaterThan(0);
    expect(client.core.trace.os).toBe(process.platform === 'win32' ? 'windows' : client.core.trace.os);
  },
  TIMEOUT,
);

test(
  'a second core on the same data directory refuses to start, and says which pid holds it',
  async () => {
    // Two cores on one journal is not a rare accident: `bun run dev:core` reads
    // the same directory as the installed app. The second one used to take the
    // first one's live turn and rewrite it as a crash.
    const file = join(core.dataDir, 'core.json');
    const before = JSON.parse(readFileSync(file, 'utf8')) as { pid: number; port: number };
    const second = Bun.spawn({
      windowsHide: true,
      cmd: ['bun', 'run', join(import.meta.dir, '..', '..', 'packages', 'core', 'src', 'main.ts'), '--port', '0'],
      env: { ...process.env, BOITE_DATA_DIR: core.dataDir, BOITE_ECHO: '1', BOITE_HOST_AGENTS: '0' },
      stdout: 'pipe',
      stderr: 'pipe',
    });
    const [out, error, code] = await Promise.all([
      new Response(second.stdout).text(),
      new Response(second.stderr).text(),
      second.exited,
    ]);
    expect(code).not.toBe(0);
    expect(out).not.toContain('boite-core ready');
    expect(error).toContain(`another core is already running on ${core.dataDir}`);
    expect(error).toContain(`pid ${before.pid}`);
    expect(error).toContain('--data-dir');

    // The first core is untouched: same port, same journal, still answering.
    expect((await client.call('threads.list', {})).length).toBeGreaterThanOrEqual(0);
    const held = JSON.parse(readFileSync(file, 'utf8')) as { pid: number; port: number };
    expect(held.pid).toBe(before.pid);
    expect(held.port).toBe(core.port);
  },
  TIMEOUT,
);

// The dev channel proved where it is cheap: a second `tauri build` for a dev
// shell executable costs minutes, while the flag, the `CoreInfo` it fills and
// the `core.json` a dev shell then reads all live in the core. The rest of the
// channel, an identifier mapped to a directory name, is `cargo test --lib` in
// `apps/shell/src-tauri`.
test(
  'a core started with --channel dev says so and writes its core.json where a dev shell looks',
  async () => {
    const dev = await startCore({ args: ['--channel', 'dev'] });
    const devClient = await connect(dev.url, dev.token);
    try {
      expect(devClient.core.channel).toBe('dev');
      expect(devClient.core.dataDir).toBe(dev.dataDir);

      const file = join(dev.dataDir, 'core.json');
      expect(existsSync(file)).toBe(true);
      const written = JSON.parse(readFileSync(file, 'utf8')) as { port: number; token: string };
      expect(written.port).toBe(dev.port);
      expect(written.token).toBe(dev.token);
    } finally {
      devClient.close();
      await dev.stop();
    }
  },
  TIMEOUT,
);

// The suite's cores run as its Dev build (lib/suite-build.ts); with no build
// named, the same sources announce the stamped number exactly, the one a
// Release shows in Settings.
test(
  'a core announces the build the suite names, and the stamped version with none',
  async () => {
    expect(client.core.version).toBe(CORE_VERSION);
    const stamped = await startCore({ env: { BOITE_BUILD_VERSION: '' } });
    const stampedClient = await connect(stamped.url, stamped.token);
    try {
      expect(stampedClient.core.version).toBe(STAMPED_CORE_VERSION);
    } finally {
      stampedClient.close();
      await stamped.stop();
    }
  },
  TIMEOUT,
);

test(
  'a project is added from a real directory',
  async () => {
    project = await client.call('projects.add', { path: projectDir, name: 'e2e' });
    expect(project.path).toBe(projectDir);
    const projects = await client.call('projects.list', {});
    expect(projects.map((entry) => entry.id)).toContain(project.id);
  },
  TIMEOUT,
);

test(
  'the shipped providers are echo, runnable, and claude',
  async () => {
    const providers = await client.call('providers.list', {});
    expect(providers.rejected).toEqual([]);
    const echo = providers.loaded.find((provider) => provider.id === 'echo');
    const claude = providers.loaded.find((provider) => provider.id === 'claude');
    expect(echo?.available).toBe(true);
    expect(echo?.protocol).toBe('echo');
    expect(claude).toBeDefined();
    expect(claude?.protocol).toBe('claude-sdk');
  },
  TIMEOUT,
);

test(
  'the echo provider has its Default account',
  async () => {
    const accounts = await client.call('accounts.list', {});
    const echoAccount = accounts.find((account: Account) => account.providerId === 'echo');
    expect(echoAccount?.label).toBe('Default');
    expect(echoAccount?.isolationDir).toBeNull();
  },
  TIMEOUT,
);

test(
  'a thread is created and subscribed',
  async () => {
    const accounts = await client.call('accounts.list', {});
    const echoAccount = accounts.find((account) => account.providerId === 'echo');
    expect(echoAccount).toBeDefined();
    thread = await client.call('threads.create', {
      projectId: project.id,
      providerId: 'echo',
      accountId: echoAccount?.id ?? '',
      title: 'e2e thread',
    });
    expect(thread.status).toBe('idle');
    expect(thread.cwd).toBe(projectDir);
    const subscribed = await client.call('threads.subscribe', { threadId: thread.id });
    expect(subscribed.ok).toBe(true);
  },
  TIMEOUT,
);

test(
  'one turn streams text, a tool, a permission and a process',
  async () => {
    const parts: MessagePart[] = [];
    // The text as a client draws it: a part comes whole, then what is added to it.
    const texts = new Map<string, string>();
    let deltas = 0;
    const offDelta = client.on('message.delta', ({ messageId, partIndex, text }) => {
      deltas += 1;
      texts.set(`${messageId}/${partIndex}`, (texts.get(`${messageId}/${partIndex}`) ?? '') + text);
    });
    const offPart = client.on('message.part', ({ messageId, partIndex, part }) => {
      parts.push(part);
      if (part.type === 'text') texts.set(`${messageId}/${partIndex}`, part.text);
    });
    traced = startWatched(client, core.dataDir);

    const finished = client.next<'turn.finished'>(
      'turn.finished',
      (turn) => turn.threadId === thread.id,
      TIMEOUT,
    );
    const requested = client.next<'permission.requested'>(
      'permission.requested',
      (request) => request.threadId === thread.id,
      TIMEOUT,
    );

    const turn = await client.call('turns.start', {
      threadId: thread.id,
      prompt: `e2e [tool] [permission] ${traced.prompt}`,
    });
    expect(['queued', 'running']).toContain(turn.status);

    const permission = await requested;
    expect(permission.toolName).toBe('fake_tool');
    expect(permission.input).toEqual({ echo: true });
    const resolved = client.next<'permission.resolved'>(
      'permission.resolved',
      (event) => event.requestId === permission.id,
      TIMEOUT,
    );
    await client.call('permissions.answer', { requestId: permission.id, decision: 'allow' });
    expect((await resolved).decision).toBe('allow');

    const started = await traced.started;
    traced.release();
    const exited = await traced.exited;
    const done = await finished;
    offDelta();
    offPart();

    expect(done.status).toBe('done');
    expect(done.usage).not.toBeNull();
    expect(done.usage?.outputTokens).toBeGreaterThan(0);
    firstTurnUsage = done.usage;

    expect(deltas).toBeGreaterThan(0);
    const text = [...texts.values()].join('');
    expect(text).toContain('e2e');
    expect(text).toContain('allowed');
    expect(text).toContain('let go');

    const tool = parts.find((part) => part.type === 'tool' && part.status === 'done');
    expect(tool).toBeDefined();
    const permissionPart = parts.find((part) => part.type === 'permission' && part.decision === 'allow');
    expect(permissionPart).toBeDefined();

    expect(started.threadId).toBe(thread.id);
    expect(started.exitedAt).toBeNull();
    expect(exited.threadId).toBe(thread.id);
    expect(exited.exitedAt).not.toBeNull();
  },
  TIMEOUT,
);

test(
  'the trace and the resources carry that process',
  async () => {
    const records = await client.call('trace.get', { threadId: thread.id });
    const { pid } = await traced.started;
    const record = records.find((entry) => entry.pid === pid);
    expect(record?.threadId).toBe(thread.id);
    expect(record?.exitedAt).not.toBeNull();

    // The task manager is live: a thread lists there only while something runs.
    const resources = await client.call('resources.list', {});
    for (const entry of resources) expect(entry.live.every((record) => record.exitedAt === null)).toBe(true);
    // The echo agent's title, written once the first turn was done: its prefix and the prompt's words.
    expect((await client.call('threads.get', { threadId: thread.id })).title).toBe('Echo: e2e');
  },
  TIMEOUT,
);

test(
  'usage totals what the turn reported',
  async () => {
    const usage = await client.call('usage.get', {});
    // The normalisation marker belongs to the stored turn, never a sum of turns.
    const { buckets, ...total } = firstTurnUsage as Usage;
    expect(buckets).toBe(1);
    expect(usage.byThread[thread.id]).toEqual(total);
    expect(usage.total).toEqual(total);
  },
  TIMEOUT,
);

test(
  'independent turns on one account start together and can each be stopped',
  async () => {
    const accounts = await client.call('accounts.list', {});
    const echoAccount = accounts.find(account => account.providerId === 'echo')!;
    const three: ThreadSummary[] = [];
    for (let index = 0; index < 3; index++) three.push(await client.call('threads.create', {
      projectId: project.id, providerId: 'echo', accountId: echoAccount.id, title: `parallel ${index}`,
    }));
    try {
      for (const entry of three) await client.call('turns.start', { threadId: entry.id, prompt: '[sleep:60000]' });
      const state = await client.call('scheduler.get', {});
      const ours = new Set(three.map(entry => entry.id));
      expect(state.running.filter(entry => ours.has(entry.threadId))).toHaveLength(3);
      expect(state.queued.filter(entry => ours.has(entry.threadId))).toEqual([]);
      const target = three[1]!;
      const finished = client.next('turn.finished', turn => turn.threadId === target.id, TIMEOUT);
      expect((await client.call('turns.stop', { threadId: target.id })).stopped).toBe(true);
      expect((await finished).status).toBe('stopped');
      const after = await client.call('scheduler.get', {});
      expect(after.running.filter(entry => ours.has(entry.threadId))).toHaveLength(2);
    } finally {
      for (const entry of three) await client.call('turns.stop', { threadId: entry.id });
    }
  },
  TIMEOUT,
);

test(
  'a thread archives',
  async () => {
    const archived = await client.call('threads.archive', { threadId: thread.id });
    expect(archived.archived).toBe(true);
    const visible = await client.call('threads.list', {});
    expect(visible.some((entry) => entry.id === thread.id)).toBe(false);
    const all = await client.call('threads.list', { includeArchived: true });
    expect(all.some((entry) => entry.id === thread.id)).toBe(true);
  },
  TIMEOUT,
);

test(
  'a wrong token closes the socket with 4001',
  async () => {
    const socket = new WebSocket(`${core.url.replace(/^http/, 'ws')}${RPC_PATH}`);
    const closed = new Promise<number>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error('the socket never closed')), TIMEOUT / 2);
      socket.addEventListener('close', (event: CloseEvent) => {
        clearTimeout(timer);
        resolve(event.code);
      });
    });
    await new Promise<void>((resolve, reject) => {
      socket.addEventListener('open', () => resolve());
      socket.addEventListener('error', () => reject(new Error('the socket failed to open')));
    });
    socket.send(
      JSON.stringify({
        jsonrpc: '2.0',
        id: 1,
        method: 'hello',
        params: { token: 'not the token', client: { name: 'test', version: '0' } },
      }),
    );
    expect(await closed).toBe(RpcCloseCode.Unauthorized);
  },
  TIMEOUT,
);
