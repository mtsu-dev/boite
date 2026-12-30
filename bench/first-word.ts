/**
 * From Enter to the first word of an agent, from its last word to the end of its turn, and from Stop to its silence.
 *
 *   bun bench/first-word.ts <boite> [<boite>] [--agents claude,codex,opencode,pi,muse] [--runs 5] [--files 3000]
 *     [--busy 0] [--cases new,next] [--data <folder>] [--skills 0] [--json out.json]
 *
 * The real programs, those that are installed here, in a home of their own with no login. The model behind them is
 * `lib/model.ts`, which answers at once: what is left is the time of the agent and of Boite. Two cores take turns.
 *
 * new     the first message of a conversation that nothing was prepared for
 * typed   the same with an agent made ready while the message was written, for three seconds
 * old     the next message of a conversation whose agent is gone
 * shown   the same once that conversation was on a screen for three seconds
 * next    the next message, right after an answer
 * calls   from the first to the last request of an answer that runs ten commands, for one of them. Claude alone
 * queued  a message sent while the agent answers another one. It starts at the last word of that answer
 * stop    an answer without an end that is stopped
 * again   a message written for three seconds after a stop, which took the agent with it
 * eight   eight new conversations sent within a second
 *
 * `--busy 2` has two programs for each processor that never rest, as a build does. `--data` starts on a copy of that data
 * folder, such as the one of a heavy user, and `--skills 300` has a person who installed that many.
 * Each time is counted from Enter. The steps of the core are those of its log (`turn.pace`, `crates/core/src/logs/pace.rs`),
 * which it writes for every turn: `boite logs` has those of a real one. A core without that line has the others.
 */
import assert from 'node:assert/strict';
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { availableParallelism, loadavg, tmpdir } from 'node:os';
import { basename, delimiter, dirname, join } from 'node:path';
import { parseArgs } from 'node:util';
import type { ThreadId, Turn } from '../packages/contracts/src/index.ts';
import { connect, type CoreClient } from '../packages/core/src/client.ts';
import { CALLS, ENDLESS, MANY_CALLS, startModel, type Asked, type Model } from './lib/model.ts';
import { median } from './lib/report.ts';

const AGENTS = ['claude', 'codex', 'opencode', 'pi', 'muse'];
const { values: options, positionals: cores } = parseArgs({
  allowPositionals: true,
  options: {
    agents: { type: 'string', default: AGENTS.join() }, runs: { type: 'string', default: '5' },
    files: { type: 'string', default: '3000' }, json: { type: 'string' }, busy: { type: 'string', default: '0' },
    cases: { type: 'string', default: 'new,old,shown,next,calls,queued,stop,again,typed,eight' },
    data: { type: 'string' }, skills: { type: 'string', default: '0' },
  },
});
assert(cores.length === 1 || cores.length === 2, 'give the path of one core or of two');
const WRITING = 3_000;
const MANY = 8;
/** An agent that is told to leave does it within this. */
const LEAVING = 1_500;
const wanted = options.cases.split(',');
const STEPS = ['folder', 'copied', 'free', 'dressed', 'process', 'line', 'told', 'heard', 'word', 'last', 'over', 'ended'];

type Times = Record<string, number>;

/** A home with the settings of every agent, and nothing else. */
function home(dir: string, model: Model): void {
  const write = (name: string, text: string): void => {
    mkdirSync(dirname(join(dir, name)), { recursive: true });
    writeFileSync(join(dir, name), text);
  };
  write('.claude/settings.json', JSON.stringify({ env: {
    CLAUDE_CODE_OAUTH_TOKEN: 'sk-ant-oat01-made-up', CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: '1', CLAUDE_CODE_MAX_RETRIES: '0',
  } }));
  write('.claude/.credentials.json', '{}');
  write('codex/auth.json', '{}');
  write('codex/config.toml', [
    'model = "gpt-5.5"', 'model_provider = "stage"', '[model_providers.stage]', 'name = "stage"', `base_url = "${model.url}/v1"`,
    'wire_api = "responses"', 'env_key = "STAGE_KEY"', 'request_max_retries = 0', 'stream_max_retries = 0', '',
  ].join('\n'));
  const one = { name: 'Stage', reasoning: true, tool_call: true, limit: { context: 100_000, output: 8_000 } };
  const opencode = JSON.stringify({
    $schema: 'https://opencode.ai/config.json', autoupdate: false, model: 'stage/one', small_model: 'stage/one',
    provider: { stage: { name: 'Stage', npm: '@ai-sdk/openai-compatible', options: { baseURL: `${model.url}/v1`, apiKey: 'none' }, models: { one } } },
  });
  write('.config/opencode/opencode.json', opencode);
  write('.config/opencode-v2/opencode/opencode.json', opencode);
  const pi = { id: 'one', name: 'One', reasoning: true, input: ['text'], contextWindow: 100_000, maxTokens: 8_000 };
  write('.pi/agent/models.json', JSON.stringify({ providers: { stage: { baseUrl: `${model.url}/v1`, api: 'openai-completions', apiKey: 'none', models: [pi] } } }));
  write('.pi/agent/settings.json', JSON.stringify({ defaultProvider: 'stage', defaultModel: 'one', defaultThinkingLevel: 'low' }));
  write('.config/muse/settings.json', JSON.stringify({ schema_version: 1, model: 'muse-one', endpoint_transport: { base_url: `${model.url}/v1`, auth: 'bearer' } }));
  // Boite sees by it that somebody signed in. The key in the environment comes first.
  write('.config/muse/auth.json', '{}');
  for (let n = 0; n < Number(options.skills); n += 1) {
    const text = `---\nname: skill-${n}\ndescription: Does the work number ${n} of a person who has many.\n---\n${'A line of what it does.\n'.repeat(80)}`;
    for (const folder of ['.claude', 'codex', '.agents', '.pi/agent']) write(`${folder}/skills/skill-${n}/SKILL.md`, text);
  }
  mkdirSync(join(dir, 'tmp'));
}

/** A `PATH` with one agent of this machine in it: a core asks each one it finds for its models. */
function programs(dir: string, agent: string): string {
  // Boite takes Muse from where its launcher puts it.
  const bin = join(dir, agent === 'muse' ? '.local/bin' : 'bin');
  mkdirSync(bin, { recursive: true });
  let real = Bun.which(agent)!;
  const version = Bun.spawnSync([real, '--version'], { env: { ...process.env, HOME: dir } }).stdout.toString();
  let name = agent === 'opencode' && !version.trim().startsWith('1.') ? 'opencode2' : agent;
  if (agent === 'muse') {
    const release = readFileSync(join(dirname(real), '.muse-version'), 'utf8').trim();
    for (const [file, text] of [['muse', '#!/bin/sh\nexit 1\n'], ['.muse-version', release]] as const) writeFileSync(join(bin, file), text, { mode: 0o755 });
    name = `muse-bin-${release}`;
    real = join(dirname(real), name);
  }
  writeFileSync(join(bin, name), `#!/bin/sh\nexport META_API_KEY=key${agent === 'muse' ? ' HTTPS_PROXY=http://127.0.0.1:9' : ''} PI_OFFLINE=1 OPENCODE_DISABLE_MODELS_FETCH=1 npm_config_registry=http://127.0.0.1:9\nexec '${real}' "$@"\n`);
  chmodSync(join(bin, name), 0o755);
  for (const tool of ['node', 'git']) if (Bun.which(tool)) symlinkSync(Bun.which(tool)!, join(bin, tool));
  const plain = (process.env.PATH ?? '').split(delimiter).filter((folder) => !AGENTS.some((other) => existsSync(join(folder, other))));
  return [bin, ...plain].join(delimiter);
}

/** A repository with that many small files, one of them changed. */
function work(dir: string, files: number): void {
  for (let n = 0; n < files; n += 1) {
    const folder = join(dir, `part${n % 50}`);
    if (n < 50) mkdirSync(folder, { recursive: true });
    writeFileSync(join(folder, `file${n}.ts`), `export const value${n} = ${n};\n`.repeat(20));
  }
  const git = (...args: string[]): void => assert(Bun.spawnSync(['git', '-c', 'user.name=b', '-c', 'user.email=b@b', '-C', dir, ...args]).success, args[0]);
  git('init', '--quiet');
  git('add', '.');
  git('commit', '--quiet', '-m', 'start');
  writeFileSync(join(dir, 'part0', 'file0.ts'), 'changed\n');
}

/** A core with one agent. */
class Side {
  private constructor(readonly dir: string, readonly core: Bun.Subprocess, readonly client: CoreClient, readonly url: string,
    readonly token: string, readonly where: { projectId: string; providerId: string; accountId: string }) {}

  static async open(path: string, agent: string, model: Model): Promise<Side> {
    const dir = mkdtempSync(join(tmpdir(), 'boite-first-word-'));
    home(dir, model);
    work(join(dir, 'work'), Number(options.files));
    if (options.data) cpSync(options.data, join(dir, 'data'), { recursive: true, filter: (path) => !path.endsWith('.sock') && basename(path) !== 'logs' });
    const outside = Object.entries(process.env).filter(([name]) => !/^(BOITE|CLAUDE|ANTHROPIC|CODEX|OPENCODE|PI|XDG)_/.test(name) && name !== 'CLAUDECODE');
    const env = {
      ...Object.fromEntries(outside), BOITE_DATA_DIR: join(dir, 'data'), BOITE_DRAFTS_DIR: join(dir, 'drafts'), BOITE_UI_DIR: '', BOITE_TELEMETRY_URL: '',
      BOITE_TAILNET: '0', HOME: dir, CLAUDE_CONFIG_DIR: join(dir, '.claude'), CODEX_HOME: join(dir, 'codex'), TMPDIR: join(dir, 'tmp'), PATH: programs(dir, agent),
      ANTHROPIC_BASE_URL: model.url, ANTHROPIC_API_KEY: '', ANTHROPIC_AUTH_TOKEN: '', DISABLE_AUTOUPDATER: '1', STAGE_KEY: 'key',
    };
    const core = Bun.spawn([path, 'core', '--port', '0'], { env, stdout: 'pipe', stderr: 'ignore' });
    let line = '';
    for await (const chunk of core.stdout) {
      line += new TextDecoder().decode(chunk);
      if (/ready \S+\s/.test(line)) break;
    }
    const url = /ready (\S+)/.exec(line)![1]!;
    const { token } = JSON.parse(readFileSync(join(dir, 'data', 'core.json'), 'utf8')) as { token: string };
    const client = await connect(url, token, { requestTimeoutMs: 60_000 });
    const project = await client.call('projects.add', { path: join(dir, 'work'), name: 'work' });
    if (options.data) {
      for (const { id } of (await client.call('providers.list', {})).loaded) {
        if ([agent, `${agent}-v2`].includes(id)) await client.call('providers.setEnabled', { providerId: id, enabled: true });
      }
      // It looks for the program and for who is signed in.
      await Bun.sleep(3_000);
    }
    // An agent that nobody signed in on this machine has no account by itself.
    const account = (await client.call('accounts.list', {})).find((one) => [agent, `${agent}-v2`].includes(one.providerId) && one.status !== 'unauthenticated')
      ?? await client.call('accounts.add', { providerId: agent, label: '', useDefaultLocation: true });
    // Its version and its models are asked for as the core starts.
    await Bun.sleep(2_000);
    return new Side(dir, core, client, url, token, { projectId: project.id, providerId: account.providerId, accountId: account.id });
  }

  /** The changes that the others waited for longer than 10 ms: what the core says of them in its log, how often, the longest. */
  long(): string[] {
    const held = new Map<string, number[]>();
    for (const [, place, time, unit] of readFileSync(join(this.dir, 'data', 'logs', 'core.ndjson'), 'utf8').matchAll(/the change at (\S+) held the journal for ([\d.]+)(m?s)/g)) {
      held.set(place!, [...held.get(place!) ?? [], Number(time) * (unit === 's' ? 1000 : 1)]);
    }
    return [...held].sort(([, a], [, b]) => Math.max(...b) - Math.max(...a)).map(([place, times]) => `${place} ${times.length} times, ${Math.max(...times).toFixed(0)} ms at most`);
  }

  async close(): Promise<void> {
    this.client.close();
    await fetch(new URL('/shutdown', this.url), { method: 'POST', headers: { authorization: `Bearer ${this.token}` } }).catch(() => null);
    await Promise.race([this.core.exited, Bun.sleep(8_000)]);
    this.core.kill('SIGKILL');
    rmSync(this.dir, { recursive: true, force: true });
  }

  /** How long the agent of a conversation stays once its turn is over. */
  keep(warmProcessMinutes: number): Promise<unknown> {
    return this.client.call('settings.set', { warmProcessMinutes });
  }

  async create(preparationId?: string): Promise<ThreadId> {
    const thread = await this.client.call('threads.create', { ...this.where, title: 'bench', ...(preparationId ? { preparationId } : {}) });
    await this.client.call('threads.subscribe', { threadId: thread.id });
    return thread.id;
  }

  /** The steps of a turn that the log of the core has, counted from a moment. */
  async paces(turn: string, from: number): Promise<Times> {
    for (let tries = 0; tries < 20; tries += 1) {
      const lines = readFileSync(join(this.dir, 'data', 'logs', 'core.ndjson'), 'utf8').split('\n');
      const found = lines.findLast((line) => line.includes('"turn.pace"') && line.includes(turn));
      if (found) {
        const { at, data } = JSON.parse(found) as { at: number; data: Times };
        const began = at - data.endedMs! - from;
        return Object.fromEntries(STEPS.filter((step) => data[`${step}Ms`] !== undefined).map((step) => [`core: ${step}`, began + data[`${step}Ms`]!]));
      }
      await Bun.sleep(10);
    }
    return {};
  }
}

/** Does what a person does, and says when each thing was there, counted from Enter. */
async function answer(side: Side, model: Model, thread: () => Promise<ThreadId> | ThreadId, prompt = 'hello'): Promise<Times> {
  const from = Date.now();
  const mine = `${prompt} ${crypto.randomUUID()}`;
  const threadId = await thread();
  const word = heard(side.client, threadId);
  const phases: Times = {};
  const off = side.client.on('thread.progress', (told) => { if (told.threadId === threadId) phases[`says: ${told.progress.phase}`] ??= Date.now() - from; });
  const end = side.client.next('turn.finished', (turn) => turn.threadId === threadId, 60_000);
  const turn = await side.client.call('turns.start', { threadId, prompt: mine });
  const answered = Date.now() - from;
  const first = await word;
  const ended = await end;
  const over = Date.now();
  off();
  assert.equal(ended.status, 'done', ended.error ?? '');
  const asked = model.asked.find((one) => one.prompt.includes(mine))!;
  return { 'Enter is answered': answered, ...phases, ...await side.paces(turn.id, from), 'the model is asked': asked.at - from, 'FIRST WORD': first - from, 'last word to end': over - asked.said! };
}

/** When the first word of an answer is there. */
function heard(client: CoreClient, threadId: ThreadId): Promise<number> {
  return new Promise((resolve) => {
    const offs = [
      client.on('message.delta', (delta) => { if (delta.threadId === threadId) done(); }),
      client.on('message.part', (told) => { if (told.threadId === threadId && told.part.type === 'text') done(); }),
    ];
    const done = (): void => { offs.forEach((off) => off()); resolve(Date.now()); };
  });
}

/** What one command costs that takes no time itself, from the end of the answer that has it to the request after it. */
async function calls(side: Side, model: Model, threadId: ThreadId): Promise<Times> {
  const before = model.asked.length;
  const end = side.client.next('turn.finished', (turn) => turn.threadId === threadId, 60_000);
  await side.client.call('turns.start', { threadId, prompt: `run ${crypto.randomUUID()} ${CALLS}` });
  assert.equal((await end).status, 'done');
  // The agent may ask for something else once the answer is over.
  const asked = model.asked.slice(before, before + MANY_CALLS + 1);
  assert.equal(asked.length, MANY_CALLS + 1, 'one request for each command, and one for the answer');
  return { 'one command': median(asked.slice(1).map((one, n) => one.at - asked[n]!.said!)) };
}

/** What a message that waits behind an answer takes, from the last word of that one. */
async function queued(side: Side, model: Model, threadId: ThreadId): Promise<Times> {
  const [one, two, ends] = [`one ${crypto.randomUUID()}`, `two ${crypto.randomUUID()}`, [] as Turn[]];
  const both = new Promise<void>((resolve) => { const off = side.client.on('turn.finished', (turn) => { if (turn.threadId === threadId && ends.push(turn) === 2) { off(); resolve(); } }); });
  const word = heard(side.client, threadId);
  await side.client.call('turns.start', { threadId, prompt: one });
  await word;
  await side.client.call('composer.enqueue', { threadId, prompt: two, clientRequestId: crypto.randomUUID() });
  await both;
  const last = model.asked.find((asked) => asked.prompt.includes(one))!.said!;
  const second = model.asked.find((asked) => asked.prompt.includes(two))!;
  return { ...await side.paces(ends[1]!.id, last), 'the model is asked': second.at - last };
}

/** From Stop to the end of the turn on screen, and to the moment the agent lets go of its model. */
async function stop(side: Side, model: Model, threadId: ThreadId): Promise<Times> {
  const word = heard(side.client, threadId);
  const end = side.client.next('turn.finished', (turn) => turn.threadId === threadId, 60_000);
  await side.client.call('turns.start', { threadId, prompt: ENDLESS });
  await word;
  await Bun.sleep(300);
  const from = Date.now();
  let last = from;
  const off = side.client.on('message.delta', (delta) => { if (delta.threadId === threadId) last = Date.now(); });
  await side.client.call('turns.stop', { threadId });
  const answered = Date.now() - from;
  const ended = await end;
  const over = Date.now() - from;
  assert.equal(ended.status, 'stopped');
  const asked: Asked = model.asked.at(-1)!;
  for (let tries = 0; asked.cut === undefined && tries < 500; tries += 1) await Bun.sleep(10);
  off();
  return { 'Stop is answered': answered, 'the last word shown': last - from, 'the model is let go': (asked.cut ?? Infinity) - from, 'the turn is over': over };
}

/** What the first, the middle and the last of many conversations wait, each counted from its own Enter. */
async function many(side: Side, model: Model): Promise<Times> {
  const threads = await Promise.all(Array.from({ length: MANY }, () => side.create()));
  const all = await Promise.all(threads.map(async (thread, n) => {
    await Bun.sleep(n * 100);
    return answer(side, model, () => thread);
  }));
  const times: Times = {};
  for (const step of ['Enter is answered', 'says: starting', 'core: free', 'core: process', 'says: waiting', 'the model is asked', 'FIRST WORD']) {
    const sorted = all.map((one) => one[step]).filter((ms) => ms !== undefined).sort((a, b) => a - b);
    if (sorted.length) Object.assign(times, { [`${step}, soonest`]: sorted[0], [`${step}, middle`]: median(sorted), [`${step}, latest`]: sorted.at(-1) });
  }
  const spoke = all.map((one, n) => n * 100 + one['FIRST WORD']!);
  times['how many a later one overtakes'] = spoke.filter((at, n) => spoke.slice(n + 1).some((later) => later < at)).length;
  return times;
}

async function run(side: Side, model: Model): Promise<Record<string, Times>> {
  const cases: Record<string, Times> = {};
  const measure = async (name: string, times: () => Promise<Times>): Promise<void> => {
    if (wanted.includes(name)) cases[name] = await times();
  };
  await side.keep(0);
  const first = await side.create();
  await measure('new', () => answer(side, model, () => side.create()));
  await answer(side, model, () => first);
  await Bun.sleep(LEAVING);
  await measure('old', () => answer(side, model, () => first));
  await Bun.sleep(LEAVING);
  await side.keep(5);
  await side.client.call('threads.focus', { threadId: first });
  await Bun.sleep(WRITING);
  await measure('shown', () => answer(side, model, () => first));
  await measure('next', () => answer(side, model, () => first));
  if (side.where.providerId === 'claude') await measure('calls', () => calls(side, model, first));
  await measure('queued', () => queued(side, model, first));
  await measure('stop', () => stop(side, model, first));
  if (wanted.includes('again')) await side.client.call('threads.focus', { threadId: first, protectedThreadIds: [first] });
  if (wanted.includes('again')) await Bun.sleep(WRITING);
  await measure('again', () => answer(side, model, () => first));
  await side.client.call('threads.focus', { threadId: null });
  await measure('typed', async () => {
    const preparationId = crypto.randomUUID();
    await side.client.call('drafts.prepare', { ...side.where, preparationId });
    await Bun.sleep(WRITING);
    return answer(side, model, () => side.create(preparationId));
  });
  await side.keep(0);
  await measure('eight', () => many(side, model));
  return cases;
}

const busy = Array.from({ length: Number(options.busy) * availableParallelism() }, () => Bun.spawn([process.execPath, '-e', 'for (;;) {}']));
process.on('exit', () => busy.forEach((one) => one.kill('SIGKILL')));
const results: Record<string, Record<string, Times>[][]> = {};
for (const agent of options.agents.split(',')) {
  if (!Bun.which(agent)) { console.log(`NOT RUN: ${agent} is not installed`); continue; }
  const model = startModel();
  const sides: Side[] = [];
  try {
    for (const path of cores) sides.push(await Side.open(path, agent, model));
    const runs = sides.map((): Record<string, Times>[] => []);
    results[agent] = runs;
    for (let pair = 0; pair < Number(options.runs); pair += 1) {
      const order = sides.map((_, side) => side);
      for (const side of pair % 2 === 0 ? order : order.reverse()) runs[side]!.push(await run(sides[side]!, model));
    }
  } catch (error) {
    console.log(`NOT RUN: ${agent}: ${error instanceof Error ? error.message : error}`);
    process.exitCode = 1;
  } finally {
    for (const [at, side] of sides.entries()) {
      for (const line of side.long()) console.log(`${agent}, ${'AB'[at]} held the journal: ${line}`);
      await side.close();
    }
    model.stop();
  }
}

console.log(`${new Date().toISOString()}, ${options.runs} runs, ${options.files} files, busy ${options.busy}, ${availableParallelism()} processors, load ${loadavg()[0]!.toFixed(1)}`);
console.log(cores.map((path, side) => `${'AB'[side]} ${path}`).join('\n'));
for (const [agent, runs] of Object.entries(results)) {
  if (runs.some((side) => side.length === 0)) continue;
  for (const name of Object.keys(runs[0]![0]!)) {
    console.log(`\n${agent}, ${name}: milliseconds, median [worst]`);
    const steps = [...new Set(runs.flatMap((side) => side.flatMap((one) => Object.keys(one[name]!))))];
    const all = (side: Record<string, Times>[], step: string): number[] => side.map((one) => one[name]![step]).filter((ms) => ms !== undefined);
    for (const step of steps.sort((a, b) => median(all(runs[0]!, a)) - median(all(runs[0]!, b)))) {
      const cells = runs.map((side) => all(side, step)).map((ms) => (ms.length ? `${median(ms).toFixed(0)} [${Math.max(...ms).toFixed(0)}]` : '-').padEnd(16));
      console.log(`  ${step.padEnd(22)} ${cells.join(' ')}`);
    }
  }
}
if (options.json) writeFileSync(options.json, JSON.stringify(results));
process.exit();
