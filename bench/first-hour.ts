/**
 * The first hour after the update: what a person, the agents and the other programs of a machine wait for while the core
 * brings in the journal of the Boite before it, and in the minute after that, at rest.
 *
 *   bun bench/old-journal.ts /tmp/old
 *   bun bench/first-hour.ts /tmp/old <boite> [<another boite>] [--disk 100] [--memory 4] [--alone] [--rest 60]
 *                           [--limit 1800] [--agents 8] [--json <file>]
 *
 * Each core takes over a folder of its own beside the one given, which has the same journal under a second name: that is
 * only read. From its first answer on, another client asks for the settings every 10 ms, agents write, a person does
 * something each second (opens a conversation that is not here yet, one that is, searches, lists, asks an agent and
 * stops it, changes a setting), one program has the disk keep 4 KB ten times a second, and one reads in a file of 2 GB that
 * the system has in memory. `--disk` holds the core to so many megabytes a second, read and written each, `--memory`
 * leaves so many gigabytes to the whole machine, and with `--alone` nobody is connected and no agent works. Linux, with
 * `sudo` that asks nothing: the core runs in a control group of its own.
 */
import { Database } from 'bun:sqlite';
import assert from 'node:assert/strict';
import { cpSync, existsSync, linkSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { connect, type CoreClient } from '../packages/core/src/client.ts';
import type { Work } from './lib/company.ts';
import { median, percentile } from './lib/report.ts';
import { startRustCore, type RustCore } from './lib/rust-core.ts';
import type { Wait } from './lib/steady-client.ts';

const { values: options, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    disk: { type: 'string' }, memory: { type: 'string' }, alone: { type: 'boolean', default: false }, rest: { type: 'string', default: '60' },
    limit: { type: 'string', default: '1800' }, agents: { type: 'string', default: '8' }, json: { type: 'string' },
  },
});
const [folder, ...binaries] = positionals.map((path) => resolve(path));
assert(folder && existsSync(join(folder, 'journal.db')) && binaries.length > 0, 'give the folder that old-journal.ts made, and one boite or two');

const MB = 1 << 20;
const FILE = 2048 * MB;
const GROUP = '/sys/fs/cgroup/boite-first-hour';
/** Where a core says how it is, in its folder. */
const LOGS = ['said.log', 'logs/core.ndjson'];
const now = (): number => performance.timeOrigin + performance.now();
const read = (file: string): string => { try { return readFileSync(file, 'utf8'); } catch { return ''; } };
function root(command: string): string {
  const { stdout, stderr, success } = Bun.spawnSync(['sudo', '-n', 'sh', '-c', command]);
  assert(success, `${command}: ${stderr.toString()}`);
  return stdout.toString().trim();
}
/** The figure that a line of a file of the system begins with this name. */
const figure = (text: string, name: string): number => Number(new RegExp(`(?:^|\\s)${name}[:=\\s]+(\\d+)`, 'm').exec(text)?.[1] ?? 0);

/** The disk that a folder is on, by the name and the number that the system has for it. */
const source = Bun.spawnSync(['findmnt', '-nvo', 'SOURCE', '-T', dirname(folder)]).stdout.toString().trim();
const block = Bun.spawnSync(['sh', '-c', `d=$(readlink -f /sys/class/block/$(basename $(readlink -f ${source}))); [ -e $d/partition ] && d=$(dirname $d); basename $d; cat $d/dev`]).stdout.toString().trim().split('\n');
const [disk, number] = [block[0]!, block[1]!];

/** What the whole takeover is measured by: the waits of everybody, by what they waited for. */
type Waits = Map<string, Wait[]>;
interface Look { at: number; busy: number; read: number; written: number; dirty: number; cached: number; available: number; file: number; own: number; cpu: number; old: number; next: number; kept: number; log: number }
interface Side { label: string; dir: string; looks: Look[]; waits: Waits; began: number; ended: number; restEnds: number; said: string; memory: number }

/** Has the system count the pages of each file that it has in memory (`cachestat`, Linux 6.5): a program of its own, so that nobody here waits. */
const COUNT = `
import ctypes, os, sys
for name in sys.argv[1:]:
    told = (ctypes.c_uint64 * 5)()
    try:
        file = os.open(name, os.O_RDONLY)
        if ctypes.CDLL(None).syscall(451, file, (ctypes.c_uint64 * 2)(0, 0), told, 0): sys.exit("this system does not count what is in memory of " + name)
    except OSError: pass
    print(told[0] * 4096)`;
async function held(files: string[]): Promise<number[]> {
  const count = Bun.spawn(['python3', '-I', '-c', COUNT, ...files], { stderr: 'inherit' });
  const told = await new Response(count.stdout).text();
  assert.equal(await count.exited, 0, 'nothing says what is in memory of the files');
  return told.trim().split('\n').map(Number);
}

async function look(side: Side): Promise<void> {
  const stats = read('/proc/diskstats').split('\n').map((line) => line.trim().split(/\s+/)).find((line) => line[2] === disk)!;
  const [memory, own] = [read('/proc/meminfo'), read(`${GROUP}/memory.stat`)];
  const [old, next, kept] = await held([join(side.dir, 'journal.db'), join(side.dir, 'boite.db'), join(dirname(folder!), 'neighbour.read')]) as [number, number, number];
  side.looks.push({
    at: now(), read: Number(stats[5]) * 512, written: Number(stats[9]) * 512, busy: Number(stats[12]),
    dirty: (figure(memory, 'Dirty') + figure(memory, 'Writeback')) * 1024, cached: figure(memory, 'Cached') * 1024, available: figure(memory, 'MemAvailable') * 1024,
    file: figure(own, 'file'), own: figure(own, 'anon'), cpu: figure(read(`${GROUP}/cpu.stat`), 'usage_usec') / 1e6, old, next, kept,
    log: statSync(join(side.dir, 'boite.db-wal'), { throwIfNoEntry: false })?.size ?? 0,
  });
}

/** Somebody else, in a thread of its own. */
class Other {
  private constructor(readonly name: string, readonly worker: Worker) {}

  static async start(name: string, file: string, data: Work | { url: string; token: string }): Promise<Other> {
    const other = new Other(name, new Worker(new URL(`./lib/${file}.ts`, import.meta.url).href));
    await other.#asked(data);
    return other;
  }

  #asked(data: unknown): Promise<Wait[]> {
    const { promise, resolve: done } = Promise.withResolvers<Wait[]>();
    this.worker.onmessage = ({ data: waits }: MessageEvent<Wait[]>) => done(waits);
    this.worker.postMessage(data);
    return promise;
  }

  async end(waits: Waits): Promise<void> {
    waits.set(this.name, await this.#asked(true));
    this.worker.terminate();
  }
}

/** What the person of this folder may open and look for, read out of the old journal. */
const the = (() => {
  const db = new Database(join(folder, 'journal.db'), { readonly: true });
  const lives = 'NOT archived AND agent_session_id IS NULL AND parent_thread_id IS NULL AND id NOT IN (SELECT thread_id FROM thread_deletions)';
  const all = db.query<{ id: string; count: number }, []>(
    `SELECT id, (SELECT count(*) FROM messages WHERE thread_id = threads.id) AS count FROM threads WHERE ${lives} ORDER BY updated_at`).all();
  const middle = [...all].sort((one, other) => other.count - one.count)[4]?.count ?? 0;
  const said = db.query<{ parts: string }, []>("SELECT parts FROM messages WHERE role = 'user' LIMIT 60").all();
  const words = said.map(({ parts }) => [...parts.matchAll(/[a-z]{5,}/g)].slice(4, 6).join(' ')).filter((pair) => pair.includes(' '));
  const project = db.query<{ project_id: string }, []>(`SELECT project_id FROM threads WHERE ${lives} LIMIT 1`).get()!.project_id;
  const account = db.query<{ id: string }, []>("SELECT id FROM accounts WHERE provider_id = 'echo'").get()!.id;
  db.close();
  return { heavy: all.filter(({ count }) => count > middle * 2).map(({ id }) => id), plain: all.filter(({ count }) => count <= middle * 2).map(({ id }) => id), words, route: { projectId: project, providerId: 'echo', accountId: account } };
})();

/** Somebody at work: one thing a second, each in turn. */
async function person(side: Side, core: RustCore, goes: () => boolean): Promise<void> {
  // On a slow disk the heaviest conversation takes longer than a request may.
  const client = await connect(core.url, core.token, { requestTimeoutMs: Number(options.limit) * 1000 });
  const journal = new Database(join(side.dir, 'boite.db'), { readonly: true });
  const mark = journal.query<{ data: string }, [string]>("SELECT data FROM documents WHERE id = 'imported:' || ?");
  const isHere = (id: string): boolean => mark.get(id)?.data !== '0';
  const timed = async (what: string, act: () => Promise<unknown>): Promise<void> => {
    const at = now();
    await act();
    side.waits.set(what, [...side.waits.get(what) ?? [], { at, ms: now() - at }]);
  };
  const open = (id: string): Promise<unknown> => client.call('threads.get', { threadId: id, limit: 60, compactToolParts: true });
  const { id: own } = await client.call('threads.create', { ...the.route, title: 'mine' });
  await client.call('threads.subscribe', { threadId: own });
  const [plain, here] = [[...the.plain], [...the.plain].reverse()];
  let turn = 0;
  const acts: (() => Promise<unknown>)[] = [
    async () => {
      while (plain.length > 0 && isHere(plain[0]!)) plain.shift();
      if (plain.length > 0) await timed('opens one that is to come', () => open(plain.shift()!));
    },
    async () => {
      const id = here.splice(0, 5).find(isHere);
      if (id) await timed('opens one that is here', () => open(id));
    },
    () => timed('searches two words', () => client.call('threads.search', { query: the.words[turn % the.words.length]! })),
    () => ask(side, client, own, timed),
    () => timed('lists', () => client.call('threads.list', {})),
    () => timed('changes a setting', () => client.call('settings.set', { warmProcessMinutes: 3 + (turn % 5) })),
  ];
  const heavy = the.heavy.filter((id) => !isHere(id)).slice(0, 2).map((id) => timed('opens one of 5,000 messages that is to come', () => open(id)));
  for (; goes(); turn += 1) {
    const next = Bun.sleep(1000);
    await acts[turn % acts.length]!();
    await next;
  }
  await Promise.all(heavy);
  journal.close();
  client.close();
}

/** A prompt to the echo agent: until its first word, and once it is stopped until it is over. */
async function ask(side: Side, client: CoreClient, threadId: string, timed: (what: string, act: () => Promise<unknown>) => Promise<void>): Promise<void> {
  const over = client.next('turn.finished', (event) => event.threadId === threadId, 120_000);
  await timed('asks, until the first word', async () => {
    const word = client.next('message.delta', (event) => event.threadId === threadId, 120_000);
    await client.call('turns.start', { threadId, prompt: `/slow 15\n${'and more of it '.repeat(200)}` });
    await word;
  });
  await Bun.sleep(400);
  await timed('stops an agent', async () => {
    await client.call('turns.stop', { threadId });
    await over;
  });
}

/** What was taken of the machine and has to be given back, the last one first. */
type Taken = (() => unknown)[];

/** Has a core take over. What was taken of the machine is given back when it ends, however it ends. */
async function measure(label: string, binary: string): Promise<Side> {
  const taken: Taken = [];
  const { promise: broken, reject: breaks } = Promise.withResolvers<never>();
  const stop = (signal: string): void => breaks(new Error(signal));
  process.on('SIGINT', stop).on('SIGTERM', stop);
  try {
    return await Promise.race([takeover(label, binary, taken, breaks), broken]);
  } catch (error) {
    // Its folder goes, and with it what the core said last.
    for (const name of LOGS) console.error(read(join(`${folder}.${label}`, name)).slice(-4000));
    throw error;
  } finally {
    process.off('SIGINT', stop).off('SIGTERM', stop);
    for (const give of taken.reverse()) {
      // What cannot be given back keeps nothing else.
      try { await give(); } catch (error) { console.error(error); }
    }
  }
}

/** Everybody is at work until all is in and for a while after. `breaks`: a look that fails ends it all. */
async function takeover(label: string, binary: string, taken: Taken, breaks: (error: unknown) => void): Promise<Side> {
  const dir = `${folder}.${label}`;
  taken.push(() => rmSync(dir, { recursive: true, force: true }));
  cpSync(folder!, dir, { recursive: true, filter: (path) => !/journal\.db(-wal|-shm)?$|[/\\]logs$/.test(path) });
  linkSync(join(folder!, 'journal.db'), join(dir, 'journal.db'));
  const starter = join(dir, 'start.sh');
  writeFileSync(starter, `#!/bin/sh\necho $$ | sudo -n tee ${GROUP}/cgroup.procs > /dev/null\nexec '${binary}' "$@"\n`, { mode: 0o755 });
  const side: Side = { label, dir, looks: [], waits: new Map(), began: 0, ended: 0, restEnds: 0, said: '', memory: 0 };
  taken.push(() => root(`sleep 0.5; rmdir ${GROUP}`));
  root(`mkdir -p ${GROUP}; echo '+io +memory +cpu' > /sys/fs/cgroup/cgroup.subtree_control; echo '${number} ${options.disk ? `rbps=${Number(options.disk) * 1e6} wbps=${Number(options.disk) * 1e6}` : 'rbps=max wbps=max'}' > ${GROUP}/io.max`);
  const swaps = read('/proc/swaps').trim().split('\n').slice(1).map((line) => line.split(/\s/)[0]!);
  if (swaps.length > 0) taken.push(() => root(`swapon ${swaps.join(' ')}`));
  root('swapoff -a; sync; echo 3 > /proc/sys/vm/drop_caches');
  if (options.memory) {
    // Pages that nobody else can have. The system finds room for so many large ones only after a few tries.
    const large = '/proc/sys/vm/nr_hugepages';
    const before = read(large).trim();
    taken.push(() => root(`echo ${before} > ${large}`));
    const spare = figure(read('/proc/meminfo'), 'MemAvailable') / 1024 - Number(options.memory) * 1024;
    root(`for time in 1 2 3 4 5 6; do echo 1 > /proc/sys/vm/compact_memory; echo ${Math.max(0, Math.floor(spare / 2))} > ${large}; done`);
    console.log(`${label}: ${(figure(read('/proc/meminfo'), 'MemAvailable') / 1e6).toFixed(1)} GB of memory left to begin with`);
  }
  const [writes, reads] = ['neighbour.written', 'neighbour.read'].map((name) => join(dirname(folder!), name)) as [string, string];
  if (!existsSync(reads)) root(`head -c ${FILE} /dev/zero > ${reads}; chown ${process.getuid!()} ${reads}; sync ${reads}`);
  // Twice, so that the system takes it for something in use.
  for (let time = 0; time < 2; time += 1) assert.equal(await Bun.spawn(['cat', reads], { stdout: 'ignore' }).exited, 0);
  const others = await Promise.all([Other.start('another program: has the disk keep 4 KB', 'company', { work: 'writes', file: writes, bytes: 0 }), Other.start('another program: reads 1 MB it had in memory', 'company', { work: 'reads', file: reads, bytes: FILE })]);
  taken.push(() => others.forEach(({ worker }) => worker.terminate()));
  const from = now();
  const core = await startRustCore(starter, dir);
  taken.push(() => core.stop());
  side.began = now();
  console.log(`${label}: serves after ${((side.began - from) / 1000).toFixed(1)} s`);
  await look(side);
  const watch = setInterval(() => void look(side).catch(breaks), 2000);
  taken.push(() => clearInterval(watch));
  let goes = true;
  let work = Promise.resolve();
  if (!options.alone) {
    others.push(await Other.start('another client: the settings, every 10 ms', 'steady-client', { url: core.url, token: core.token }));
    const client = await core.connect();
    const threads: string[] = [];
    for (let agent = 0; agent < Number(options.agents); agent += 1) threads.push((await client.call('threads.create', { ...the.route, title: `agent ${agent}` })).id);
    client.close();
    const prompt = `/slow 15\n/tool ${'output '.repeat(600)}\n${'words that an agent says while a person reads '.repeat(120)}`;
    others.push(await Other.start('agents: from a word to the next', 'company', { work: 'agents', url: core.url, token: core.token, threads, prompt }));
    work = person(side, core, () => goes);
  }
  const over = /import: (\d+ conversations with \d+ messages in [\d.]+\w+, \d+ things could not be read)/;
  const said = (): string => LOGS.map((name) => read(join(dir, name))).join('\n');
  while (!over.test(said()) && now() - side.began < Number(options.limit) * 1000) await Promise.race([Bun.sleep(options.alone ? 200 : 1000), work.then(() => Bun.sleep(1000))]);
  side.said = over.exec(said())?.[1] ?? 'not all of it came in the time given';
  side.ended = now();
  console.log(`${label}: ${side.said}, ${((side.ended - side.began) / 1000).toFixed(0)} s after its first answer`);
  // What is still on its way to the disk belongs to the takeover, not to the rest.
  await Bun.sleep(15_000 + Number(options.rest) * 1000);
  goes = false;
  await work;
  side.restEnds = now();
  clearInterval(watch);
  side.memory = figure(root(`cat ${GROUP}/memory.stat`), 'anon');
  for (const other of others) await other.end(side.waits);
  await core.stop();
  // What the core said of itself is worth as much as what was measured.
  if (options.json) cpSync(join(dir, 'logs/core.ndjson'), `${options.json}.${label}.ndjson`);
  return side;
}

const sides: Side[] = [];
for (const [at, binary] of binaries.entries()) sides.push(await measure(binaries.length > 1 ? ['before', 'after'][at]! : 'core', binary));

const show = (value: number): string => value < 10 ? value.toFixed(1) : value.toFixed(0);
const during = (side: Side, waits: Wait[], isRest: boolean): number[] =>
  waits.filter(({ at }) => isRest ? at > side.restEnds - Number(options.rest) * 1000 : at < side.ended && at >= side.began).map(({ ms }) => ms);
function row(times: number[]): string {
  if (times.length === 0) return ' | | | | | ';
  const over = [20, 50, 200].map((limit) => times.filter((ms) => ms > limit).length);
  return `${times.length} | ${show(median(times))} | ${show(percentile(times, 0.99))} | ${show(times.reduce((most, ms) => Math.max(most, ms)))} | ${over.join(', ')}`;
}
console.log(`\n${options.disk ? `The core held to ${options.disk} MB/s. ` : ''}${options.memory ? `${options.memory} GB of memory left. ` : ''}${options.alone ? 'Nobody connected. ' : ''}Milliseconds.\n`);
console.log('| core | who waits | when | times | median | 99 % | longest | over 20, 50, 200 ms |\n|---|---|---|--:|--:|--:|--:|--:|');
for (const what of new Set(sides.flatMap((side) => [...side.waits.keys()]))) {
  for (const side of sides) {
    for (const isRest of [false, true]) {
      const times = during(side, side.waits.get(what) ?? [], isRest);
      if (times.length > 0) console.log(`| ${side.label} | ${what} | ${isRest ? 'at rest' : 'takeover'} | ${row(times)} |`);
    }
  }
}
const gb = (bytes: number): string => (bytes / 1e9).toFixed(2);
console.log('\n| core | when | s | disk busy | read, GB | written, GB | dirty at most, GB | processor of the core, s | its own memory at most, MB | old journal in memory at most, GB | new one | the log of the new one at most, GB | of the 2 GB of the other program still there at least | memory left at least, GB |\n|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|');
for (const side of sides) {
  for (const isRest of [false, true]) {
    const looks = side.looks.filter(({ at }) => isRest ? at > side.restEnds - Number(options.rest) * 1000 : at <= side.ended + 2000);
    const [first, last] = [looks[0]!, looks.at(-1)!];
    const most = (key: keyof Look): number => Math.max(...looks.map((one) => one[key]));
    const seconds = (last.at - first.at) / 1000;
    console.log(`| ${side.label} | ${isRest ? 'at rest' : 'takeover'} | ${seconds.toFixed(0)} | ${((last.busy - first.busy) / seconds / 10).toFixed(0)} % | ${gb(last.read - first.read)} | ${gb(last.written - first.written)} | ${gb(most('dirty'))} | ${(last.cpu - first.cpu).toFixed(0)} | ${(most('own') / 1e6).toFixed(0)} | ${gb(most('old'))} | ${gb(most('next'))} | ${gb(most('log'))} | ${(Math.min(...looks.map(({ kept }) => kept)) / FILE * 100).toFixed(0)} % | ${gb(Math.min(...looks.map(({ available }) => available)))} |`);
  }
}
for (const side of sides) {
  console.log(`\n${side.label}: the longest waits, by when they began after the first answer`);
  const all = [...side.waits].flatMap(([what, waits]) => waits.filter(({ at }) => at >= side.began).map((wait) => ({ what, ...wait })));
  for (const { what, at, ms } of all.filter(({ what }) => !what.includes('5,000')).sort((one, other) => other.ms - one.ms).slice(0, 15)) console.log(`- ${show(ms)} ms at ${((at - side.began) / 1000).toFixed(1)} s${at > side.ended ? ' (all is in)' : ''}: ${what}`);
}
if (options.json) await Bun.write(options.json, JSON.stringify(sides.map(({ waits, ...side }) => ({ ...side, waits: [...waits] }))));
console.log(`\nThe old journal has ${(statSync(join(folder, 'journal.db')).size / 1e9).toFixed(1)} GB.`);
process.exit(0);
