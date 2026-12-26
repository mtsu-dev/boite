/**
 * What a day of work writes to the disk, and what of it stays: 200 turns in 10 conversations of one repository, each
 * with some reading, a page of text and one edited file. Then the conversations are archived and the core starts again
 * a day, eight days and forty days later, as `faketime` has it, and says what is left.
 *
 *   bun bench/core-day.ts <boite> [--conversations 10] [--turns 20]
 *
 * On Linux, with `faketime` installed for the days after.
 */
import assert from 'node:assert/strict';
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { startRustCore, type RustCore } from './lib/rust-core.ts';

const { values: options, positionals: [boite] } = parseArgs({
  allowPositionals: true, options: { conversations: { type: 'string', default: '10' }, turns: { type: 'string', default: '20' } },
});
assert(boite && process.platform === 'linux', 'give the path of boite, on Linux');
const [CONVERSATIONS, TURNS] = [Number(options.conversations), Number(options.turns)];
const root = mkdtempSync(join(tmpdir(), 'boite-day-'));
const [data, work] = [join(root, 'data'), join(root, 'work')];
mkdirSync(data);

type Call = (method: string, params: unknown) => Promise<any>;
const mib = (bytes: number): string => (bytes / 1024 ** 2).toFixed(1);

/** The bytes and files below each entry of the data folder. */
function kept(): Map<string, { bytes: number; files: number }> {
  const all = new Map<string, { bytes: number; files: number }>();
  const add = (name: string, path: string): void => {
    const about = lstatSync(path, { throwIfNoEntry: false });
    if (!about) return;
    if (about.isDirectory()) { for (const inside of readdirSync(path)) add(name, join(path, inside)); return; }
    const sum = all.get(name) ?? { bytes: 0, files: 0 };
    all.set(name, { bytes: sum.bytes + about.blocks * 512, files: sum.files + 1 });
  };
  for (const name of readdirSync(data)) add(name, join(data, name));
  return all;
}

function show(when: string): void {
  const all = [...kept()].toSorted(([, one], [, other]) => other.bytes - one.bytes);
  const [bytes, files] = [all.reduce((sum, [, one]) => sum + one.bytes, 0), all.reduce((sum, [, one]) => sum + one.files, 0)];
  const parts = all.filter(([, one]) => one.bytes > 64 * 1024).map(([name, one]) => `${name} ${mib(one.bytes)} (${one.files})`);
  console.log(`| ${when} | ${mib(bytes)} | ${files} | ${parts.join(', ')} |`);
}

/** What the core and the commands it ran gave the disk. */
function wrote(core: RustCore): number {
  return Number(/^write_bytes: (\d+)/m.exec(readFileSync(`/proc/${core.pid}/io`, 'utf8'))![1]);
}

/** A page of prose no two of which are the same. */
function page(seed: number): string {
  const some = ['the', 'core', 'reads', 'a', 'file', 'and', 'then', 'writes', 'what', 'it', 'found', 'before', 'anybody', 'asks', 'for', 'more', 'than', 'one', 'answer', 'again'];
  let state = seed + 1;
  return Array.from({ length: 400 }, () => { state = state * 48_271 % 2_147_483_647; return `${some[state % some.length]}${state % 7 === 0 ? state % 997 : ''}`; }).join(' ');
}

mkdirSync(join(work, 'src'), { recursive: true });
for (let file = 0; file < 300; file++) writeFileSync(join(work, 'src', `file-${file}.ts`), `${page(file)}\n`.repeat(4));
const git = (...args: string[]): void => assert(Bun.spawnSync(['git', '-c', 'user.name=bench', '-c', 'user.email=bench@example.com', ...args], { cwd: work }).success, `git ${args[0]} failed`);
git('init', '-q'); git('add', '.'); git('commit', '-qm', 'first');

const env = { HOME: root };
let core = await startRustCore(resolve(boite), data, env);
try {
  const client = await core.connect();
  const call = client.call as unknown as Call;
  const project = await call('projects.add', { path: work });
  const account = (await call('accounts.list', {})).find((one: any) => one.providerId === 'echo');
  const before = wrote(core);
  const threads = await Promise.all(Array.from({ length: CONVERSATIONS }, async (_, index) => {
    const { id } = await call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, permissionMode: 'default' });
    await call('threads.subscribe', { threadId: id });
    for (let turn = 0; turn < TURNS; turn++) {
      const seed = index * TURNS + turn;
      const { promise, resolve: done } = Promise.withResolvers<void>();
      const off = client.on('turn.finished', (event) => { if (event.threadId === id) done(); });
      const file = `src/file-${seed % 300}.ts`;
      await call('turns.start', { threadId: id, prompt: `/slow 0\n/tool ${page(seed).slice(0, 1500)}\n/shell echo ${seed} >> ${file}\n${page(seed)}` });
      await promise;
      off();
    }
    return id;
  }));
  await Bun.sleep(5_000);
  const all = wrote(core) - before;
  console.log(`${CONVERSATIONS * TURNS} turns wrote ${mib(all)} MiB, ${(all / 1024 / CONVERSATIONS / TURNS).toFixed(0)} KiB each\n`);
  console.log('| When | MiB kept | Files | Where |\n|---|---:|---:|---|');
  show('the day is over');
  for (const id of threads) await call('threads.archive', { threadId: id, archived: true });
  client.close();
  await core.stop();
  show('Boite is closed');
  const fake = ['/usr/lib/x86_64-linux-gnu/faketime/libfaketime.so.1'].find((path) => existsSync(path));
  for (const days of fake ? [1, 8, 40] : []) {
    core = await startRustCore(resolve(boite), data, { ...env, LD_PRELOAD: fake!, FAKETIME: `+${days}d` });
    await Bun.sleep(12_000);
    const written = wrote(core);
    show(`${days} days later, ${mib(written)} MiB written meanwhile`);
    await core.stop();
  }
} finally {
  await core.stop();
  rmSync(root, { recursive: true, force: true });
}
process.exit(0);
