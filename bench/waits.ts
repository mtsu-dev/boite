/**
 * What a person waits for that Boite could go on without: a remote, a clock, a copy of files.
 *
 *   bun bench/waits.ts <boite> [<another boite>] [--runs 5] [--only remote,letter,crash,end] [--remote 1000]
 *                      [--files 30000] [--json out.json]
 *
 * remote  a conversation in a worktree of its own, from its creation to the first word, when the remote of the project
 *         takes `--remote` ms to answer
 * letter  between two linked machines, from the moment one has read it to the moment the other knows
 * crash   from the death of what runs the agents to the turn that goes on by itself
 * end     from the word of an agent that it is done to the end of the turn in the journal, in a repository of `--files`
 *
 * Each core has folders of its own, with the echo agent, and they take turns at every run. Linux only.
 */
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import type { ThreadId } from '../packages/contracts/src/index.ts';
import type { CoreClient } from '../packages/core/src/client.ts';
import { median } from './lib/report.ts';
import { startRustCore, type RustCore } from './lib/rust-core.ts';

const { values: options, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    runs: { type: 'string', default: '5' }, only: { type: 'string', default: 'remote,letter,crash,end' }, remote: { type: 'string', default: '1000' },
    files: { type: 'string', default: '30000' }, json: { type: 'string' },
  },
});
const binaries = positionals.map((path) => resolve(path));
assert(binaries.length > 0, 'give one boite or two');
const only = options.only.split(',');

const git = (cwd: string, ...args: string[]): void => assert(Bun.spawnSync(['git', '-c', 'user.name=b', '-c', 'user.email=b@b', ...args], { cwd }).success, args.join(' '));

/** A repository with that many small files. */
function repository(dir: string, files: number): string {
  for (let at = 0; at < files; at += 1) {
    const folder = join(dir, `src${at % 300}`);
    if (at < 300) mkdirSync(folder, { recursive: true });
    writeFileSync(join(folder, `file${at}.txt`), `${at}\n`.repeat(20));
  }
  git(dir, 'init', '--quiet');
  git(dir, 'add', '.');
  git(dir, 'commit', '--quiet', '-m', 'first');
  return dir;
}

/** A core with one project. */
class Machine {
  private constructor(readonly dir: string, readonly core: RustCore, readonly client: CoreClient, readonly where: { projectId: string; providerId: string; accountId: string }) {}

  static async open(binary: string, files: number): Promise<Machine> {
    const dir = mkdtempSync(join(tmpdir(), 'boite-waits-'));
    const work = repository(join(dir, 'work'), files);
    mkdirSync(join(dir, 'data'));
    const core = await startRustCore(binary, join(dir, 'data'));
    const client = await core.connect();
    const project = await client.call('projects.add', { path: work, name: 'work' });
    const account = (await client.call('accounts.list', {})).find((one) => one.providerId === 'echo')!;
    return new Machine(dir, core, client, { projectId: project.id, providerId: 'echo', accountId: account.id });
  }

  async thread(more = {}): Promise<ThreadId> {
    const { id } = await this.client.call('threads.create', { ...this.where, title: 'bench', ...more });
    await this.client.call('threads.subscribe', { threadId: id });
    return id;
  }

  /** One turn from its prompt to its end, by its id. */
  async turn(threadId: ThreadId, prompt: string): Promise<string> {
    const ends = this.client.next('turn.finished', (turn) => turn.threadId === threadId, 60_000);
    await this.client.call('turns.start', { threadId, prompt });
    return (await ends).id;
  }

  /** When a letter of a conversation is no longer on its way, as this machine tells. */
  async read(threadId: ThreadId, letter: string): Promise<number> {
    for (;;) {
      const next = this.client.next('collaboration.changed', (event) => event.threadId === threadId, 60_000);
      next.catch(() => null);
      const { messages } = await this.client.call('collaboration.get', { threadId });
      if (messages.some((one) => one.id === letter && !['queued', 'received', 'uncertain'].includes(one.status))) return performance.now();
      await next;
    }
  }

  async close(): Promise<void> {
    this.client.close();
    await this.core.stop();
    rmSync(this.dir, { recursive: true, force: true });
  }
}

type Case = (binary: string) => Promise<{ once: () => Promise<number>; close: () => Promise<void> }>;

const CASES: Record<string, Case> = {
  async remote(binary) {
    const machine = await Machine.open(binary, 50);
    const [first, script] = [join(machine.dir, 'work'), join(machine.dir, 'ssh.sh')];
    writeFileSync(script, `sleep ${Number(options.remote) / 1000}\nexec git upload-pack '${first}'\n`);
    let at = 0;
    return {
      async once() {
        // Another project each time: what the remote of one said is good for a moment.
        const work = join(machine.dir, `work${at += 1}`);
        git(machine.dir, 'clone', '--quiet', first, work);
        git(work, 'config', 'ssh.variant', 'simple');
        git(work, 'config', 'core.sshCommand', `sh '${script}'`);
        git(work, 'remote', 'set-url', 'origin', 'ssh://there/work');
        const { id: projectId } = await machine.client.call('projects.add', { path: work });
        const from = performance.now();
        const threadId = await machine.thread({ projectId, worktree: {} });
        const word = machine.client.next('message.delta', (delta) => delta.threadId === threadId, 60_000);
        await machine.client.call('turns.start', { threadId, prompt: 'hello' });
        await word;
        return performance.now() - from;
      },
      close: () => machine.close(),
    };
  },
  async letter(binary) {
    const [near, far] = await Promise.all([Machine.open(binary, 50), Machine.open(binary, 50)]);
    const [here, there] = await Promise.all([near, far].map((machine) => machine.client.call('collaboration.identity', {})));
    await near.client.call('collaboration.trust', { peer: there! });
    await far.client.call('collaboration.trust', { peer: here! });
    const ends = await Promise.all([near, far].map(async (machine) => {
      await machine.client.call('settings.set', { coordinationReach: 'group' });
      const threadId = await machine.thread();
      await machine.turn(threadId, 'I paint the shed');
      return threadId;
    })) as [ThreadId, ThreadId];
    return {
      async once() {
        const sent = await near.client.call('collaboration.send', { threadId: ends[0], to: { coreId: there!.coreId, threadId: ends[1] }, text: 'Is it blue?', requestId: crypto.randomUUID() });
        const [known, read] = await Promise.all([near.read(ends[0], sent.id), far.read(ends[1], sent.id)]);
        return known - read;
      },
      close: async () => { await Promise.all([near.close(), far.close()]); },
    };
  },
  async crash(binary) {
    const machine = await Machine.open(binary, 50);
    return {
      async once() {
        const threadId = await machine.thread();
        const asked = machine.client.next('question.asked', (question) => question.threadId === threadId, 60_000);
        const { id } = await machine.client.call('turns.start', { threadId, prompt: '/ask forever?' });
        await asked;
        const live = (await machine.client.call('resources.list', {})).flatMap((one) => one.live);
        const agent = live[0]!.pid;
        // Its parent runs the agents, and takes them along.
        const host = Number(readFileSync(`/proc/${agent}/stat`, 'utf8').split(') ')[1]!.split(' ')[1]);
        const next = machine.client.next('turn.started', (turn) => turn.threadId === threadId && turn.id !== id, 60_000);
        const from = performance.now();
        process.kill(host, 'SIGKILL');
        await next;
        const took = performance.now() - from;
        await machine.client.call('turns.stop', { threadId }).catch(() => null);
        return took;
      },
      close: () => machine.close(),
    };
  },
  async end(binary) {
    const machine = await Machine.open(binary, Number(options.files));
    const threadId = await machine.thread();
    await machine.turn(threadId, 'hello');
    let at = 0;
    return {
      async once() {
        writeFileSync(join(machine.dir, 'work', 'src0', 'file0.txt'), `${at += 1}`);
        const turn = await machine.turn(threadId, `hello ${at}`);
        for (;;) {
          const line = readFileSync(join(machine.dir, 'data', 'logs', 'core.ndjson'), 'utf8').split('\n').findLast((one) => one.includes('"turn.pace"') && one.includes(turn));
          if (line) {
            const { data } = JSON.parse(line) as { data: { endedMs: number; overMs: number } };
            // The next one has the copy of this one behind it.
            await Bun.sleep(500);
            return data.endedMs - data.overMs;
          }
          await Bun.sleep(10);
        }
      },
      close: () => machine.close(),
    };
  },
};

const table: Record<string, number[][]> = {};
for (const name of only) {
  const sides = [];
  for (const binary of binaries) sides.push(await CASES[name]!(binary));
  const times: number[][] = table[name] = sides.map(() => []);
  for (let run = 0; run < Number(options.runs); run += 1) {
    for (const [at, side] of sides.entries()) times[at]!.push(await side.once());
  }
  for (const side of sides) await side.close();
  const cells = times.map((all) => `${median(all).toFixed(0)} | ${Math.max(...all).toFixed(0)}`);
  console.log(`| ${name} | ${cells.join(' | ')} |`);
}
if (options.json) writeFileSync(options.json, JSON.stringify(table, null, 2));
process.exit(0);
