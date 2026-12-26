/**
 * How much of the machine a person's own program keeps while an agent works as hard as it can, and how quick Boite is
 * then. Both programs count on every processor for the same seconds; `alone` is what the person's program reaches with
 * nobody beside it.
 *
 *   bun bench/beside.ts <boite> [<another boite>] [--seconds 4] [--runs 5]
 *
 * On a Linux with systemd both the person's program and the core start as a desktop starts them, each in a group of
 * its own.
 */
import assert from 'node:assert/strict';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { availableParallelism, constants, setPriority, tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import type { CoreClient } from '../packages/core/src/client.ts';
import { startRustCore, type RustCore } from './lib/rust-core.ts';

const { values: options, positionals } = parseArgs({
  allowPositionals: true,
  options: { seconds: { type: 'string', default: '4' }, runs: { type: 'string', default: '5' }, count: { type: 'string' }, from: { type: 'string' }, until: { type: 'string' } },
});
const WORKERS = availableParallelism();

if (options.count) {
  const [file, from, until] = [options.count, Number(options.from), Number(options.until)];
  if (process.env.BESIDE_ONE) {
    await Bun.sleep(from - Date.now());
    let count = 0;
    while (Date.now() < until) for (let step = 0; step < 20_000; step++) count++;
    writeFileSync(1, String(count));
    process.exit();
  }
  const each = Array.from({ length: WORKERS }, () => Bun.spawn([process.execPath, ...process.argv.slice(1)], { env: { ...process.env, BESIDE_ONE: '1' }, windowsHide: true }));
  const counts = await Promise.all(each.map((one) => new Response(one.stdout).text()));
  writeFileSync(`${file}.part`, String(counts.reduce((sum, count) => sum + Number(count), 0)));
  renameSync(`${file}.part`, file);
  process.exit();
}

// What a desktop starts is at the usual rank, and so is what that starts: a runner of GitHub puts its steps below.
if (process.platform === 'win32') setPriority(0, constants.priority.PRIORITY_NORMAL);
const binaries = positionals.map((path) => resolve(path));
assert(binaries.length > 0, 'give the path of boite');
const [SECONDS, RUNS] = [Number(options.seconds), Number(options.runs)];
/** What it takes until all are ready to count, on a machine that is busy already. */
const READY = 2_500;
const root = mkdtempSync(join(tmpdir(), 'boite-beside-'));
const desktop = process.platform === 'linux' && Bun.spawnSync(['systemctl', '--user', 'show-environment'], { stdout: 'ignore', stderr: 'ignore' }).success;
const APART = desktop ? ['systemd-run', '--user', '--scope', '--quiet', '--collect', '--slice=app.slice', '--'] : [];

type Call = (method: string, params: unknown) => Promise<any>;
const words = (file: string, from: number): string[] => [process.execPath, resolve(import.meta.path), '--count', file, '--from', String(from), '--until', String(from + SECONDS * 1000)];

async function counted(file: string): Promise<number> {
  for (let tries = 0; tries < 600; tries++) {
    if (existsSync(file)) return Number(readFileSync(file, 'utf8'));
    await Bun.sleep(50);
  }
  throw new Error(`${file} was never written`);
}

interface One { of: string; core: RustCore; client: CoreClient; call: Call; dir: string }

async function begin(binary: string, index: number): Promise<One> {
  const of = String.fromCharCode(65 + index);
  const dir = join(root, of);
  mkdirSync(join(dir, 'work'), { recursive: true });
  mkdirSync(join(dir, 'data'));
  let program = binary;
  if (desktop) {
    program = join(dir, 'boite');
    writeFileSync(program, `#!/bin/sh\nexec ${APART.join(' ')} '${binary}' "$@"\n`);
    chmodSync(program, 0o755);
  }
  const core = await startRustCore(program, join(dir, 'data'), { HOME: dir, USERPROFILE: dir });
  const client = await core.connect();
  return { of, core, client, call: client.call as unknown as Call, dir };
}

async function conversation({ call, dir }: One): Promise<string> {
  const path = join(dir, 'work');
  const project = (await call('projects.list', {})).find((one: any) => one.path === path) ?? await call('projects.add', { path });
  const account = (await call('accounts.list', {})).find((one: any) => one.providerId === 'echo');
  const { id } = await call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, permissionMode: 'default' });
  await call('threads.subscribe', { threadId: id });
  return id;
}

/** From a message to the first word of its answer, by an agent that has yet to start. */
async function firstWord(one: One): Promise<number> {
  const thread = await conversation(one);
  const { promise, resolve: heard } = Promise.withResolvers<number>();
  const off = one.client.on('message.delta', (delta) => { if (delta.threadId === thread) heard(performance.now()); });
  const sent = performance.now();
  await one.call('turns.start', { threadId: thread, prompt: '/slow 0\nA first word and then some more of them.' });
  const at = await promise;
  off();
  return at - sent;
}

/** How long Boite takes to answer, again and again, and how much later than asked this program itself wakes in between. */
async function answers(one: One, until: number): Promise<{ took: number[]; late: number[] }> {
  const [took, late]: [number[], number[]] = [[], []];
  while (Date.now() < until) {
    const sent = performance.now();
    await one.call('threads.list', {});
    const heard = performance.now();
    took.push(heard - sent);
    await Bun.sleep(20);
    late.push(Math.max(0, performance.now() - heard - 20));
  }
  return { took, late };
}

const rows = new Map<string, number[]>();
const add = (name: string, ...values: number[]): void => void rows.set(name, [...rows.get(name) ?? [], ...values]);
const ones: One[] = [];
let count = 0;

/** The programs of the person and of an agent count for the same seconds, or one of them. */
async function round(one: One, who: { person: boolean; agent: boolean }, label: string): Promise<{ person: number; agent: number }> {
  const [mine, his] = [join(root, `person-${++count}`), join(root, `agent-${count}`)];
  const from = Date.now() + READY;
  if (who.agent) await one.call('turns.start', { threadId: await conversation(one), prompt: `/run ${words(his, from).join(' ')}` });
  if (who.person) Bun.spawn([...APART, ...words(mine, from)], { windowsHide: true, stdout: 'ignore' });
  await Bun.sleep(from + 200 - Date.now());
  const until = from + SECONDS * 1000 - 200;
  // At once: beside a program that takes everything, the first word may come after the end of it.
  const [word, { took, late }] = await Promise.all([firstWord(one), answers(one, until)]);
  add(`${one.of} first word, ${label}`, word);
  add(`${one.of} this bench wakes late, ${label}`, ...late);
  add(`${one.of} answer, ${label}`, ...took);
  return { person: who.person ? await counted(mine) : 0, agent: who.agent ? await counted(his) : 0 };
}

try {
  for (const [index, binary] of binaries.entries()) ones.push(await begin(binary, index));
  for (let run = 0; run <= RUNS; run++) {
    // The first of all reads every program from the disk.
    if (run === 1) rows.clear();
    for (const one of run % 2 === 0 ? ones : ones.toReversed()) {
      add(`${one.of} first word, nothing else`, await firstWord(one));
      const alone = await round(one, { person: true, agent: false }, 'person works');
      await round(one, { person: false, agent: true }, 'agent works');
      const both = await round(one, { person: true, agent: true }, 'both work');
      add(`${one.of} the person's program keeps`, 100 * both.person / alone.person);
      add(`${one.of} the agent's gets`, 100 * both.agent / alone.person);
    }
  }
  console.log(`${process.platform}, ${WORKERS} processors, ${RUNS} runs of ${SECONDS} s${desktop ? ', each program in a group of its own' : ''}. Median, then the worst.\n`);
  console.log(binaries.map((path, index) => `${String.fromCharCode(65 + index)} = ${path}`).join('\n') + '\n\n| | median | worst |\n|---|---:|---:|');
  for (const [name, values] of [...rows].toSorted(([one], [other]) => one.slice(2).localeCompare(other.slice(2)) || one.localeCompare(other))) {
    const sorted = values.toSorted((one, other) => one - other);
    const [unit, worst] = name.includes('keeps') ? [' %', sorted[0]!] : name.includes('gets') ? [' %', sorted.at(-1)!] : [' ms', sorted.at(-1)!];
    console.log(`| ${name} | ${sorted[Math.floor(sorted.length / 2)]!.toFixed(1)}${unit} | ${worst.toFixed(1)}${unit} |`);
  }
} finally {
  for (const one of ones) { one.client.close(); await one.core.stop(); }
  rmSync(root, { recursive: true, force: true, maxRetries: 5 });
}
