/**
 * Updates a server of the TypeScript core to this one, with the update worker of the TypeScript core: what a server of
 * today does by itself once a release brings the Rust core. Then it goes back, and the old core finds its folder.
 *
 *     bun scripts/port/update.ts [--from packages/core/dist/boite-core] [--core target/debug/boite]
 *
 * `--from` is the compiled TypeScript core (`bun run build:core:exe`, or the one of a release). Three servers go at
 * once: one that updates, one whose release does not start, and one whose release ends after it started. Everything is
 * in a folder of its own, and what systemd does for a server is done here.
 */
import { createHash, randomUUID } from 'node:crypto';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { zipSync } from '../../packages/core/node_modules/fflate';
import { connect } from '../../packages/core/src/client.ts';
import { applyServerUpdate } from '../../packages/core/src/server-update/apply.ts';
import { unpackPayload } from '../../packages/core/src/server-update/release.ts';
import type { ServerUpdatePlatform } from '../../packages/core/src/server-update/types.ts';
import { hostProtocol } from '../ci/core-kind.ts';

const ROOT = join(import.meta.dir, '..', '..');
const VERSION = '99.0.0';
const PROMPT = 'Written before the update';
const { values } = parseArgs({
  options: { from: { type: 'string', default: 'packages/core/dist/boite-core' }, core: { type: 'string', default: 'target/debug/boite' } },
});
const [from, core] = [resolve(values.from), resolve(values.core)];

interface Release { name: string; program: Uint8Array; starts: boolean }
interface Known { token: string; version: string; pid: number }

const must = (truth: boolean, what: string): void => { if (!truth) throw new Error(what); };

function freePort(): Promise<number> {
  return new Promise((found, failed) => {
    const server = createServer().once('error', failed);
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address() as { port: number };
      server.close(() => found(port));
    });
  });
}

/** A server: its folder, its data, and what looks after its process. */
class Server {
  readonly install: string;
  readonly data: string;
  readonly home: string;
  running: Bun.Subprocess | null = null;
  startedAt = 0;
  constructor(readonly root: string, readonly port: number) {
    [this.install, this.data, this.home] = ['install', 'data', 'home'].map((name) => join(root, name)) as [string, string, string];
    for (const folder of [this.install, this.data, this.home]) mkdirSync(folder);
    copyFileSync(from, join(this.install, 'boite-core'));
  }

  start(): void {
    const env = {
      HOME: this.home, PATH: '/usr/bin:/bin', LANG: 'C.UTF-8', BOITE_DATA_DIR: this.data, BOITE_TAILNET: '0', BOITE_ECHO: '1', INVOCATION_ID: 'x',
      // What holds the agents of this core outlives it, for this many seconds here.
      BOITE_HOST_ALONE: '3',
    };
    const said = Bun.file(join(this.root, 'said'));
    this.startedAt = performance.now();
    this.running = Bun.spawn([join(this.install, 'boite-core'), '--port', String(this.port)], { env, cwd: this.home, stdin: 'ignore', stdout: said, stderr: said });
  }

  async stop(): Promise<void> {
    this.running?.kill('SIGTERM');
    await this.running?.exited;
    this.running = null;
  }

  /** The version that answers, once it is the process that was started last. */
  async answers(): Promise<string> {
    for (let attempt = 0; attempt < 300; attempt++) {
      const health = await fetch(`http://127.0.0.1:${this.port}/health`).then((answer) => answer.json(), () => null) as { version: string; pid: number } | null;
      if (health !== null && health.pid === this.running?.pid) return health.version;
      await Bun.sleep(100);
    }
    throw new Error(`no core answers: ${readFileSync(join(this.root, 'said'), 'utf8').slice(-600)}`);
  }

  known(): Known { return JSON.parse(readFileSync(join(this.data, 'core.json'), 'utf8')) as Known; }

  async ask<T>(what: (client: Awaited<ReturnType<typeof connect>>) => Promise<T>): Promise<T> {
    const client = await connect(`http://127.0.0.1:${this.port}`, this.known().token);
    try { return await what(client); } finally { client.close(); }
  }

  /**
   * What the TypeScript core does with a release it downloaded and checked, until its own worker is done with it. That
   * worker waits half a minute for an answer.
   */
  async update({ program, starts }: Release): Promise<string> {
    const id = randomUUID(), operation = join(this.root, `.boite-update-${id}`), before = this.known();
    mkdirSync(operation, { mode: 0o700 });
    const archive = zipSync({
      'server-release.json': Buffer.from(JSON.stringify({ version: VERSION, host: hostProtocol() })),
      'boite-core': program,
      boite: readFileSync(join(ROOT, 'packages/core/shims/boite')),
      'ui/index.html': Buffer.from('<!doctype html>'),
    }, { level: 1 });
    writeFileSync(join(operation, 'payload.zip'), archive);
    await unpackPayload(join(operation, 'payload.zip'), join(operation, 'stage'), VERSION);
    writeFileSync(join(operation, 'plan.json'), JSON.stringify({
      id, installation: { directory: this.install, executable: join(this.install, 'boite-core'), service: 'none.service' }, dataDir: this.data,
      version: VERSION, previousVersion: before.version, originalPid: this.running!.pid, healthUrl: `http://127.0.0.1:${this.port}/health`,
      archiveHash: createHash('sha256').update(archive).digest('hex'),
    }));
    writeFileSync(join(operation, 'admitted'), id);
    const system = {
      inspect: async () => null, launch: async () => undefined, lock: () => () => undefined,
      mainPid: async () => this.running?.exitCode === null ? this.running.pid : 0,
      control: async (_: string, action: string) => { if (action === 'start') this.start(); else await this.stop(); },
    } as unknown as ServerUpdatePlatform;
    return applyServerUpdate(join(operation, 'plan.json'), system, { ...(starts ? {} : { healthTimeoutMs: 3000 }), pollMs: 50, spareBytes: 0 })
      .then(() => '', (error: Error) => error.message);
  }
}

/** How many conversations of the server hold the turn of before, prompt and answer. */
const written = (server: Server): Promise<number> => server.ask(async (client) => {
  let found = 0;
  for (const { id } of await client.call('threads.list', {})) {
    const { messages } = await client.call('threads.get', { threadId: id });
    const said = (role: string): string => JSON.stringify(messages.filter((message) => message.role === role).map(({ parts }) => parts));
    if (said('user').includes(PROMPT) && said('assistant').includes(PROMPT)) found += 1;
  }
  return found;
});

async function cross(release: Release): Promise<string> {
  const server = new Server(mkdtempSync(join(tmpdir(), 'boite-update-')), await freePort());
  try {
    server.start();
    const old = await server.answers(), { token } = server.known();
    await server.ask(async (client) => {
      const project = await client.call('projects.add', { path: server.home });
      const account = (await client.call('accounts.list', {})).find((one) => one.providerId === 'echo')!;
      const { id: threadId } = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id });
      await client.call('threads.subscribe', { threadId });
      const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 15_000);
      await client.call('turns.start', { threadId, prompt: PROMPT });
      await finished;
    });
    must(await written(server) === 1, 'the conversation was not written to begin with');
    const refusal = await server.update(release), took = Math.round(performance.now() - server.startedAt);
    const now = await server.answers();
    must(server.known().token === token, 'its clients have to pair again: the token changed');
    if (!release.starts) {
      must(refusal !== '' && now === old, `it says "${refusal}" and runs ${now}, after ${old}`);
      must(await written(server) === 1, 'the old core lost its conversation');
      return `is refused, ${now} runs again with its conversation`;
    }
    must(refusal === '' && now !== old, `it says "${refusal}" and runs ${now}, after ${old}`);
    const status = await server.ask((client) => client.call('core.updateStatus', {}));
    must(status.mode === 'systemd', `the next update is not its own to make: ${status.mode}`);
    must(await written(server) === 1, 'it lost the conversation');
    // Going back is the old program on the same folder.
    await server.stop();
    copyFileSync(from, `${server.install}/old`);
    rmSync(join(server.install, 'boite-core'));
    copyFileSync(`${server.install}/old`, join(server.install, 'boite-core'));
    server.start();
    must(await server.answers() === old && await written(server) === 1, 'the old core lost its conversation');
    return `${old} became ${now}, which answers ${took} ms after its start and has its conversation; the old core finds it again`;
  } finally {
    // Whoever runs last ends all it started.
    if (server.running) await fetch(`http://127.0.0.1:${server.port}/shutdown`, { method: 'POST', headers: { authorization: `Bearer ${server.known().token}` } }).catch(() => undefined);
    await server.stop();
    rmSync(server.root, { recursive: true, force: true });
  }
}

const script = (text: string): Uint8Array => Buffer.from(`#!/bin/sh\n${text}\n`);
const releases: Release[] = [
  { name: 'this core', program: readFileSync(core), starts: true },
  { name: 'one that does not start', program: script('echo broken >&2; exit 3'), starts: false },
  { name: 'one that never answers', program: script('exec sleep 600'), starts: false },
];
const results = await Promise.all(releases.map((release) => cross(release).then(
  (said) => ({ ok: true, line: `ok     ${release.name}: ${said}` }),
  (error: Error) => ({ ok: false, line: `FAILS  ${release.name}: ${error.message}` }),
)));
for (const { line } of results) console.log(line);
process.exit(results.every(({ ok }) => ok) ? 0 : 1);
