/**
 * What a core and the host of its agents cost the PC while nobody asks anything of them: how often they wake, what they
 * write, what they hold. Every case has a core of its own, all run at once and are read at the same moments, so a run
 * takes a minute whatever the number of cases, and two builds stand under the same load.
 *
 *   bun bench/core-idle.ts <boite> [<another boite>] [--seconds 20] [--runs 3] [--only alone,page] [--folder <data folder>]
 *
 * `alone` nobody is connected; `page` an interface has a conversation open; `phone` a paired phone is connected from
 * afar; `warm` twenty conversations with their agents ready; `files` a conversation in a repository of 50,000 files;
 * `mochi` a mochi with a routine and a trigger on the files of that repository; `working` an agent works in silence, and
 * `unseen` the same with nobody connected. `--folder` adds `heavy`, a copy of that data folder. On Linux and Windows.
 */
import assert from 'node:assert/strict';
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { connect, type CoreClient } from '../packages/core/src/client.ts';
import { costs, processes, woke, type Cost } from './lib/at-rest.ts';
import { startRustCore, type RustCore } from './lib/rust-core.ts';

const { values: options, positionals } = parseArgs({
  allowPositionals: true,
  options: { seconds: { type: 'string', default: '20' }, runs: { type: 'string', default: '3' }, only: { type: 'string' }, folder: { type: 'string' }, files: { type: 'string', default: '50000' }, settle: { type: 'string', default: '15' } },
});
const binaries = positionals.map((path) => resolve(path));
assert(binaries.length > 0, 'give the path of boite');
const [SECONDS, RUNS, FILES] = [Number(options.seconds), Number(options.runs), Number(options.files)];
const root = mkdtempSync(join(tmpdir(), 'boite-idle-'));

type Call = (method: string, params: unknown) => Promise<any>;
interface Case { name: string; of: string; core: RustCore; close: () => void }

/** One repository for every case that needs one. */
function repository(): string {
  const at = join(root, 'large');
  for (let folder = 0; folder < Math.ceil(FILES / 100); folder++) {
    const inside = join(at, 'src', `part-${folder % 50}`, `module-${folder}`);
    mkdirSync(inside, { recursive: true });
    for (let file = 0; file < 100; file++) writeFileSync(join(inside, `file-${file}.ts`), `export const value${file} = ${folder * file};\n`);
  }
  const git = (...args: string[]): void => assert(Bun.spawnSync(['git', '-c', 'user.name=bench', '-c', 'user.email=bench@example.com', ...args], { cwd: at }).success, `git ${args[0]} failed`);
  git('init', '-q'); git('add', '.'); git('commit', '-qm', 'first');
  return at;
}

async function conversation(call: Call, path: string): Promise<{ id: string; providerId: string; accountId: string; model: string }> {
  const project = (await call('projects.list', {})).find((one: any) => one.path === path) ?? await call('projects.add', { path });
  const account = (await call('accounts.list', {})).find((one: any) => one.providerId === 'echo');
  return call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, permissionMode: 'default' });
}

/** Sends a prompt and waits until its turn is over, or only until it works. */
async function say(client: CoreClient, thread: string, text: string, status = 'idle'): Promise<void> {
  const call = client.call as unknown as Call;
  await call('threads.subscribe', { threadId: thread });
  await call('turns.start', { threadId: thread, prompt: text });
  for (let tries = 0; tries < 100; tries++) {
    await Bun.sleep(100);
    const now = await call('threads.get', { threadId: thread });
    if (now.status === status) return;
  }
  throw new Error(`the turn did not come to ${status}`);
}

const CASES: Record<string, (client: CoreClient, call: Call, core: RustCore, dir: string, large: () => string) => Promise<CoreClient | null>> = {
  alone: async () => null,
  page: async (client, call, _, dir) => { await say(client, (await conversation(call, join(dir, 'work'))).id, 'hello'); return client; },
  phone: async (_, call, core) => {
    const { grant } = await call('pairing.grant', {});
    return connect(core.url, '', { grant, nonce: 'bench-nonce-of-a-phone-0001', client: { name: 'phone', version: '0' }, headers: { host: 'phone.example' } });
  },
  warm: async (client, call, _, dir) => {
    for (let count = 0; count < 20; count++) await say(client, (await conversation(call, join(dir, 'work'))).id, 'hello');
    return client;
  },
  files: async (client, call, _, __, large) => {
    const thread = await conversation(call, large());
    await say(client, thread.id, 'hello');
    await call('git.status', { threadId: thread.id });
    return client;
  },
  mochi: async (_, call, __, ___, large) => {
    const thread = await conversation(call, large());
    const selection = { providerId: thread.providerId, accountId: thread.accountId, model: thread.model, effort: null, permissionMode: 'default' };
    const mochi = await call('agents.profile.save', { value: { name: 'Pixel', domain: 'the printer', instructions: '/slow 0\nWatch the printer.', avatar: '', status: 'active', selection } });
    const projectId = (await call('projects.list', {})).find((one: any) => one.path === large()).id;
    const source = { kind: 'file', projectId, patterns: ['src/**/*.md'], debounceMs: 500 };
    await call('agents.trigger.save', { value: { agentId: mochi.id, name: 'Notes', prompt: '/slow 0\nLook.', enabled: true, cooldownSeconds: 60, source } });
    return null;
  },
  working: async (client, call, _, dir) => { await say(client, (await conversation(call, join(dir, 'work'))).id, '/pause 3600000', 'running'); return client; },
  unseen: async (client, call, _, dir) => { await say(client, (await conversation(call, join(dir, 'work'))).id, '/pause 3600000', 'running'); return null; },
  heavy: async (client) => client,
};

const wanted = options.only?.split(',') ?? Object.keys(CASES).filter((name) => name !== 'heavy' || options.folder);
const cases: Case[] = [];
let made: string | undefined;
const large = (): string => made ??= repository();
if (wanted.some((name) => name === 'files' || name === 'mochi')) large();

async function begin(name: string, binary: string): Promise<void> {
  const of = String.fromCharCode(65 + binaries.indexOf(binary));
  const dir = join(root, `${name}-${of}`);
  mkdirSync(join(dir, 'work'), { recursive: true });
  const data = join(dir, 'data');
  if (name === 'heavy') cpSync(options.folder!, data, { recursive: true, filter: (path) => !path.endsWith('.sock') }); else mkdirSync(data);
  const core = await startRustCore(binary, data, { HOME: dir, USERPROFILE: dir });
  const ready: Case = { name, of, core, close: () => {} };
  // Before anything can fail: the host of a core that nobody stops goes on for an hour.
  cases.push(ready);
  const first = await core.connect();
  const kept = await CASES[name]!(first, first.call as unknown as Call, core, dir, large);
  if (kept !== first) first.close();
  ready.close = () => kept?.close();
}

/** The core, the host of its agents, and those agents together. */
async function family(core: number): Promise<Record<string, number[]>> {
  const all = await processes();
  const host = all.find((one) => one.parent === core && / host /.test(one.command));
  const agents: number[] = [];
  for (let next = all.filter((one) => one.parent === host?.pid); next.length > 0; next = all.filter((one) => next.some((above) => above.pid === one.parent))) agents.push(...next.map((one) => one.pid));
  return { core: [core], host: host ? [host.pid] : [], agents };
}

const median = (values: number[]): number => values.toSorted((a, b) => a - b)[values.length >> 1]!;
const both = (values: number[], digits = 1): string => `${median(values).toFixed(digits)} [${Math.max(...values).toFixed(digits)}]`;

try {
  // One after the other: each has the machine for itself while it gets ready.
  for (const name of wanted) for (const binary of binaries) await begin(name, binary);
  await Bun.sleep(Number(options.settle) * 1000);
  const families = await Promise.all(cases.map(({ core }) => family(core.pid)));
  const everyone = families.flatMap((one) => Object.values(one).flat());
  const seen: { at: number; costs: Map<number, Cost> }[] = [];
  for (let run = 0; run <= RUNS; run++) {
    if (run > 0) await Bun.sleep(SECONDS * 1000);
    seen.push({ at: performance.now(), costs: await costs(everyone) });
  }
  console.log(`${process.platform}, ${RUNS} windows of ${SECONDS} s, median [worst]`);
  console.log('| Case | Of | Core | Wakes a minute | CPU ms a minute | KiB written a minute | Own MiB | Mapped MiB | Open |');
  console.log('|---|---|---|---:|---:|---:|---:|---:|---:|');
  cases.forEach(({ name, of }, index) => {
    for (const [role, pids] of Object.entries(families[index]!)) {
      if (pids.length === 0) continue;
      const windows = seen.slice(1).map((after, run) => {
        const [before, minutes] = [seen[run]!, (after.at - seen[run]!.at) / 60_000];
        const sum = { wakes: 0, cpu: 0, wrote: 0, own: 0, mapped: 0, open: 0 };
        for (const pid of pids) {
          const [first, last] = [before.costs.get(pid), after.costs.get(pid)];
          if (!first || !last) continue;
          sum.wakes += woke(first, last) / minutes; sum.cpu += (last.cpuMs - first.cpuMs) / minutes; sum.wrote += (last.wrote - first.wrote) / 1024 / minutes;
          sum.own += last.own / 1024 ** 2; sum.mapped += last.mapped / 1024 ** 2; sum.open += last.open;
        }
        return sum;
      });
      const of_ = (key: keyof (typeof windows)[number], digits = 1): string => both(windows.map((one) => one[key]), digits);
      console.log(`| ${name} | ${role}${pids.length > 1 ? ` (${pids.length})` : ''} | ${of} | ${of_('wakes', 0)} | ${of_('cpu')} | ${of_('wrote', 0)} | ${of_('own')} | ${of_('mapped')} | ${of_('open', 0)} |`);
    }
  });
} finally {
  for (const one of cases) one.close();
  await Promise.all(cases.map(({ core }) => core.stop()));
  rmSync(root, { recursive: true, force: true });
}
process.exit(0);
