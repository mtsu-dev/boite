/**
 * Two cores at the same work, turn by turn: the TypeScript one as it ships and the Rust one, or two builds of either.
 *
 *   bun bench/cores.ts <core> <core> [--pairs 5] [--agents 24] [--words 1000]
 *
 * A core is the path of a binary: `boite-core` is started as it is, `boite` as `boite core`. Each run has a data folder
 * of its own and the echo agent, no account and no network:
 *
 * 1. From nothing to the line that says it is ready.
 * 2. Four seconds at rest with one client connected.
 * 3. Thirty turns one after the other: how long `turns.start` takes to answer.
 * 4. Twenty commands of the command line that ask the core something (`boite projects`), one after the other.
 * 5. `--agents` conversations at once, each with a process that writes 16 characters every 5 ms, `--words` times, all
 *    heard by one client, which also asks for the schedule 40 times a second: how long that takes to answer.
 *
 * Processor time and memory are those of the core and of the process that holds the agents (`host`, `keeper`), read
 * in /proc: Linux only. Memory is everything resident; "of its own" leaves out the pages of files, its program first,
 * which the system takes back when it needs room. The agents themselves are left out. A run that loses a character
 * fails, as does a command that fails.
 */
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { availableParallelism, loadavg, tmpdir } from 'node:os';
import { basename, dirname, join } from 'node:path';
import { parseArgs } from 'node:util';
import { connect } from '../packages/core/src/client.ts';
import { median, percentile } from './lib/report.ts';

const { values: options, positionals: cores } = parseArgs({
  allowPositionals: true,
  options: {
    pairs: { type: 'string', default: '5' },
    agents: { type: 'string', default: '24' },
    words: { type: 'string', default: '1000' },
  },
});
const [pairs, agents, words] = [Number(options.pairs), Number(options.agents), Number(options.words)];
assert(cores.length === 2, 'give the paths of two cores');

const TICKS = 100; // clock ticks a second, on every Linux there is
const WORD = 'fifteen-letters ';

interface Use { cpu: number; rss: number; own: number; peak: number }

/** What the core and the process that holds its agents have used so far, in seconds and megabytes. */
function use(pids: number[]): Use {
  const total = { cpu: 0, rss: 0, own: 0, peak: 0 };
  for (const pid of pids) {
    const stat = readFileSync(`/proc/${pid}/stat`, 'utf8').split(') ')[1]!.split(' ');
    const status = readFileSync(`/proc/${pid}/status`, 'utf8');
    const megabytes = (field: string): number => Number(new RegExp(`${field}:\\s+(\\d+)`).exec(status)?.[1] ?? 0) / 1024;
    total.cpu += (Number(stat[11]) + Number(stat[12])) / TICKS;
    total.rss += megabytes('VmRSS');
    total.own += megabytes('RssAnon');
    total.peak += megabytes('VmHWM');
  }
  return total;
}

/** The core and its helper: every process of this data folder that is not an agent. */
function processes(core: number, dir: string): number[] {
  const helpers = readdirSync('/proc').filter((name) => /^\d+$/.test(name) && Number(name) !== core).filter((pid) => {
    try {
      const command = readFileSync(`/proc/${pid}/cmdline`, 'utf8');
      return command.includes(dir) && /keeper|\0host\0/.test(command);
    } catch {
      return false;
    }
  });
  return [core, ...helpers.map(Number)];
}

async function run(path: string): Promise<Record<string, number>> {
  const rust = basename(path) === 'boite';
  const dir = mkdtempSync(join(tmpdir(), 'boite-cores-'));
  // Not those of the conversation that may run this: a command would speak for it.
  const outside = Object.entries(process.env).filter(([name]) => !name.startsWith('BOITE_'));
  const env = {
    ...Object.fromEntries(outside), BOITE_DATA_DIR: dir, BOITE_DRAFTS_DIR: join(dir, 'drafts'), BOITE_ECHO: '1', BOITE_UI_DIR: '',
    BOITE_TELEMETRY_URL: '', BOITE_TAILNET: '0',
  };
  const started = performance.now();
  const core = Bun.spawn([path, ...(rust ? ['core'] : []), '--port', '0'], { env, stdout: 'pipe', stderr: 'ignore' });
  let line = '';
  for await (const chunk of core.stdout) {
    line += new TextDecoder().decode(chunk);
    if (/ready \S+\s/.test(line)) break;
  }
  const ready = performance.now() - started;
  const url = /ready (\S+)/.exec(line)![1]!;
  const { token } = JSON.parse(readFileSync(join(dir, 'core.json'), 'utf8')) as { token: string };
  const client = await connect(url, token, { requestTimeoutMs: 60_000 });
  try {
    const accounts = await client.call('accounts.list', {});
    const account = accounts.find((one) => one.providerId === 'echo')!;
    mkdirSync(join(dir, 'work'));
    const project = await client.call('projects.add', { path: join(dir, 'work'), name: 'work' });
    const conversation = async (title: string) => {
      const thread = await client.call('threads.create', {
        projectId: project.id, providerId: 'echo', accountId: account.id, title,
      });
      await client.call('threads.subscribe', { threadId: thread.id });
      return thread.id;
    };

    const first = await conversation('one after the other');
    await Bun.sleep(2_500);
    let pids = processes(core.pid, dir);
    const [rested, at] = [use(pids), performance.now()];
    await Bun.sleep(4_000);
    const idle = use(pids);
    const idleCpu = (100 * (idle.cpu - rested.cpu)) / ((performance.now() - at) / 1000);

    const answers: number[] = [];
    for (let turn = 0; turn < 30; turn += 1) {
      const end = client.next('turn.finished', (event) => event.threadId === first, 20_000);
      const asked = performance.now();
      await client.call('turns.start', { threadId: first, prompt: 'hello' });
      answers.push(performance.now() - asked);
      await end;
    }

    const command = rust ? path : join(dirname(path), 'boite');
    const commands: number[] = [];
    for (let time = 0; time < 20; time += 1) {
      const asked = performance.now();
      const done = Bun.spawn([command, 'projects'], { env, stdout: 'pipe', stderr: 'pipe' });
      const [said, code] = [await new Response(done.stdout).text(), await done.exited];
      commands.push(performance.now() - asked);
      assert(code === 0 && said.includes('work'), `${command} projects: ${said}${await new Response(done.stderr).text()}`);
    }

    // The same text at the same pace from a process of its own, in the words of each echo agent.
    const text = WORD.repeat(words);
    const prompt = rust ? `/slow 5\n${text}` : `[process] ${text}`;
    const threads = await Promise.all(Array.from({ length: agents }, (_, n) => conversation(`agent ${n}`)));
    let heard = 0;
    client.on('message.delta', (delta) => { heard += delta.text.length; });
    client.on('message.part', ({ part }) => { if (part.type === 'text' && part.text.length < 200) heard += part.text.length; });
    let ends = 0;
    const over = new Promise<void>((resolve) => {
      client.on('turn.finished', () => { if ((ends += 1) === agents) resolve(); });
    });
    const before = use(pids);
    const from = performance.now();
    await Promise.all(threads.map((threadId) => client.call('turns.start', { threadId, prompt })));
    const probes: number[] = [];
    let working = true;
    void over.then(() => { working = false; });
    while (working) {
      const asked = performance.now();
      await client.call('scheduler.get', {});
      probes.push(performance.now() - asked);
      await Bun.sleep(25);
    }
    const seconds = (performance.now() - from) / 1000;
    pids = processes(core.pid, dir);
    const after = use(pids);
    assert(heard >= agents * (text.length - 1), `heard ${heard} characters of ${agents * text.length}`);
    return {
      'ready (ms)': ready,
      'memory at rest (MB)': idle.rss,
      'of its own (MB)': idle.own,
      'processor at rest (% of a core)': idleCpu,
      'turns.start answers (ms)': median(answers),
      'a command, boite projects (ms)': median(commands),
      'processor for that work (s)': after.cpu - before.cpu,
      'peak memory (MB)': after.peak,
      'answers under load, median (ms)': median(probes),
      'answers under load, 99th percentile (ms)': percentile(probes, 0.99),
      'load lasted (s)': seconds,
    };
  } finally {
    client.close();
    await fetch(new URL('/shutdown', url), { method: 'POST', headers: { authorization: `Bearer ${token}` } }).catch(() => null);
    await Promise.race([core.exited, Bun.sleep(8_000)]);
    core.kill('SIGKILL');
    rmSync(dir, { recursive: true, force: true });
  }
}

const runs = cores.map((): Record<string, number>[] => []);
for (let pair = 0; pair < pairs; pair += 1) {
  for (const side of pair % 2 === 0 ? [0, 1] : [1, 0]) runs[side]!.push(await run(cores[side]!));
}
console.log(`${new Date().toISOString()}, ${pairs} pairs, ${agents} agents, ${words} words each, ${availableParallelism()} processors, load ${loadavg()[0]!.toFixed(1)}`);
console.log(`A ${cores[0]}\nB ${cores[1]}`);
const show = (value: number): string => (value >= 100 ? value.toFixed(0) : value >= 1 ? value.toFixed(1) : value.toFixed(2));
for (const metric of Object.keys(runs[0]![0]!)) {
  const [a, b] = runs.map((side) => side.map((run) => run[metric]!));
  const range = (side: number[]): string => `${show(median(side))} [${show(Math.min(...side))}..${show(Math.max(...side))}]`;
  const ratio = median(a!.map((value, pair) => value / b![pair]!));
  console.log(`${metric.padEnd(42)} A ${range(a!).padEnd(24)} B ${range(b!).padEnd(24)} A/B ${show(ratio)}`);
}
process.exit(0);
