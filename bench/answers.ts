/**
 * How long a core makes a person wait, and what it holds, on the folder of somebody who uses it all day.
 *
 *   bun bench/heavy-journal.ts <boite> /tmp/heavy
 *   bun bench/answers.ts /tmp/heavy <boite> [<another boite>] [--runs 5] [--agents 16] [--only starts,reads,writes,load]
 *                        [--grep threads] [--json <file>] [--limits]
 *
 * Every question that a screen, a command or a phone asks, with what they really send: `cold`, when the system has
 * nothing of the journal in memory, and `warm`. Then every write a person makes, then the same questions while agents
 * write. All along, [another client](lib/steady-client.ts) asks for the settings every 10 ms: its longest wait is what
 * everybody else felt. Given two cores, each has a copy of the folder and they take turns at every question. The folder
 * is changed: make another one, or a copy, for the next time.
 *
 * `--limits` fails when the last core named is over [what it may take](lib/limits.ts).
 */
import { Database } from 'bun:sqlite';
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { INITIAL_MESSAGE_PAGE, INITIAL_PAGE_BYTES, READING_PAGE_BYTES, lightPageFlags, type RpcMethodName, type RpcMethods } from '../packages/contracts/src/index.ts';
import type { CoreClient } from '../packages/core/src/client.ts';
import { tooLong, tooSlow, unanswered, type Held, type Repeat } from './lib/limits.ts';
import { median } from './lib/report.ts';
import { startRustCore, type RustCore } from './lib/rust-core.ts';
import type { Wait } from './lib/steady-client.ts';

const { values: options, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    runs: { type: 'string', default: '5' }, agents: { type: 'string', default: '16' }, only: { type: 'string', default: 'starts,reads,writes,load' },
    grep: { type: 'string', default: '' }, json: { type: 'string' }, limits: { type: 'boolean', default: false },
  },
});
const [folder, ...binaries] = positionals.map((path) => resolve(path));
assert(folder && existsSync(join(folder, 'boite.db')) && binaries.length > 0, 'give the folder that heavy-journal.ts made, and one boite or two');
const runs = Number(options.runs);
const phases = new Set(options.only.split(','));

type Ask = { [M in RpcMethodName]: readonly [method: M, params: RpcMethods[M]['params'], note?: string] }[RpcMethodName];
interface Side { label: string; binary: string; dir: string; core: RustCore; client: CoreClient; connected: number; steady: Worker; answer: { at: number; bytes: number } }
/** What was measured of one case, by core. */
interface Measured { ms: number[]; bytes: number; held: number[] }

const now = (): number => performance.timeOrigin + performance.now();
const began = now();
const table = new Map<string, Map<string, Measured>>();
const problems = new Set<string>();
const spans: { side: string; what: string; from: number; until: number }[] = [];
const waits = new Map<string, Wait[]>();
const memory: string[] = [];
const repeats: (Repeat & { side: string })[] = [];
const over: string[] = [];

function keep(side: Side, what: string, ms: number, bytes: number, from: number): void {
  const row = table.get(what) ?? table.set(what, new Map()).get(what)!;
  const cell = row.get(side.label) ?? row.set(side.label, { ms: [], bytes: 0, held: [] }).get(side.label)!;
  cell.ms.push(ms);
  cell.bytes = bytes;
  spans.push({ side: side.label, what, from, until: from + ms });
}

const called = ([method, , note]: Ask): string => note ? `${method} (${note})` : method;

/** Asks one thing, and counts until its answer is here, before anybody reads it. */
async function ask(side: Side, each: Ask, when: string): Promise<unknown> {
  const from = now();
  try {
    const answer = await side.client.call(each[0], each[1]);
    keep(side, `${when} ${called(each)}`, side.answer.at - from, side.answer.bytes, from);
    return answer;
  } catch (error) {
    problems.add(`${side.label} ${called(each)}: ${error instanceof Error ? error.message : String(error)}`);
    return null;
  }
}

/** The system keeps nothing of the journal in memory. */
async function forget(side: Side): Promise<void> {
  const files = ['boite.db', 'boite.db-wal'].map((name) => join(side.dir, name)).filter(existsSync);
  for (const file of files) {
    assert.equal(await Bun.spawn(['dd', `if=${file}`, 'iflag=nocache', 'count=0'], { stdout: 'ignore', stderr: 'ignore' }).exited, 0);
  }
}

async function start(label: string, binary: string, dir: string): Promise<Side> {
  const core = await startRustCore(binary, dir);
  const answer = { at: 0, bytes: 0 };
  const client = await core.connect((raw) => {
    if (/"id":/.test(raw.slice(0, 40))) Object.assign(answer, { at: now(), bytes: raw.length });
  });
  const connected = now();
  const steady = new Worker(new URL('./lib/steady-client.ts', import.meta.url).href);
  const said = Promise.withResolvers<void>();
  steady.onmessage = () => said.resolve();
  steady.postMessage({ url: core.url, token: core.token });
  await said.promise;
  return { label, binary, dir, core, client, connected, steady, answer };
}

/** What the other client waited since it was asked the last time. */
async function gather(side: Side, isLast = false): Promise<void> {
  const said = Promise.withResolvers<Wait[]>();
  side.steady.onmessage = ({ data }: MessageEvent<Wait[]>) => said.resolve(data);
  side.steady.postMessage(isLast);
  waits.set(side.label, [...waits.get(side.label) ?? [], ...await said.promise]);
}

async function stop(side: Side): Promise<void> {
  await gather(side, true);
  side.steady.terminate();
  side.client.close();
  await side.core.stop();
}

function weigh(side: Side, when: string): void {
  if (process.platform !== 'linux') return;
  const kib = (name: string): number => Number(new RegExp(`^${name}:\\s+(\\d+)`, 'm').exec(readFileSync(`/proc/${side.core.pid}/smaps_rollup`, 'utf8'))?.[1] ?? 0);
  memory.push(`| ${side.label} | ${when} | ${(kib('Private_Dirty') / 1024).toFixed(1)} | ${(kib('Rss') / 1024).toFixed(1)} |`);
}

/** What the questions are about, read out of the journal before any core has it. */
function facts(dir: string) {
  const db = new Database(join(dir, 'boite.db'), { readonly: true });
  const all = <T>(sql: string): T[] => db.query(sql).values().map(([value]) => value as T);
  const one = (sql: string): string => all<string>(sql)[0]!;
  const long = one('SELECT thread FROM messages GROUP BY thread ORDER BY count(*) DESC LIMIT 1');
  const plain = all<string>(`SELECT id FROM threads WHERE NOT archived AND parent IS NULL AND data ->> 'agentSessionId' IS NULL
    AND id NOT IN (SELECT parent FROM threads WHERE parent IS NOT NULL) AND id <> '${long}' ORDER BY updated DESC LIMIT 400`);
  const part = (which: string): { message: string; idx: number; tool: string } => db.query<{ message: string; idx: number; tool: string }, []>(
    `SELECT messages.id AS message, idx, head ->> 'toolId' AS tool FROM parts JOIN messages ON messages.seq = message
      WHERE messages.thread = '${long}' AND ${which} LIMIT 1`).get()!;
  const found = {
    long, plain,
    middle: one(`SELECT thread FROM messages WHERE thread IN (SELECT value FROM json_each('${JSON.stringify(plain)}')) GROUP BY thread ORDER BY abs(count(*) - 30) LIMIT 1`),
    parent: one('SELECT parent FROM threads WHERE parent IS NOT NULL AND NOT archived LIMIT 1'),
    mochi: one('SELECT id FROM mochis LIMIT 1'), at: one('SELECT thread FROM mochis LIMIT 1'),
    project: one('SELECT project FROM threads WHERE NOT archived AND project IS NOT NULL GROUP BY project ORDER BY count(*) DESC LIMIT 1'),
    halfway: one(`SELECT id FROM messages WHERE thread = '${long}' ORDER BY seq LIMIT 1 OFFSET (SELECT count(*) / 2 FROM messages WHERE thread = '${long}')`),
    output: part("head ->> 'outputDeferred' AND length(body) > 200000"), picture: part("head ->> 'documentsDeferred'"), thinking: part("head ->> 'textDeferred'"),
    frequent: one('SELECT term FROM vocabulary ORDER BY doc DESC LIMIT 1'),
    rare: one('SELECT term FROM vocabulary WHERE doc BETWEEN 5 AND 12 AND length(term) > 5 LIMIT 1'),
  };
  db.close();
  return found;
}
const the = facts(folder);

const DAY = 24 * 60 * 60 * 1000;
const midnight = Math.ceil(Date.now() / DAY) * DAY;
const days = (count: number): number[] => Array.from({ length: count + 1 }, (_, day) => midnight - (count - day) * DAY);

/** What the interface asks as it starts, in one go: `connection.svelte.ts`. */
const first: Ask[] = [
  ['projects.list', {}], ['threads.listChanges', { page: true }], ['providers.list', {}], ['accounts.list', {}], ['settings.get', {}], ['permissions.list', {}],
  ['questions.list', {}], ['secrets.pending', {}], ['projects.categories', {}], ['scheduler.get', {}], ['accounts.logins', {}], ['keybindings.get', {}],
  ['secrets.held', {}], ['policy.get', {}], ['group.get', {}], ['resources.memoryStatus', {}], ['composer.listPage', {}], ['agents.snapshot', {}],
];

async function questions({ client }: Side): Promise<Ask[]> {
  const light = lightPageFlags(client.core.features);
  const opening = { limit: INITIAL_MESSAGE_PAGE, maxBytes: INITIAL_PAGE_BYTES, ...light };
  const reading = { limit: INITIAL_MESSAGE_PAGE, maxBytes: READING_PAGE_BYTES, ...light };
  const { cursor } = await client.call('threads.listChanges', {});
  const [id, middle, parent, mochi, projectId] = [the.long, the.middle, the.parent, the.mochi, the.project];
  const of = (threadId: string, note?: string): Ask[] => [
    ['threads.get', { threadId, ...opening }, note], ['threads.stats', { threadId }, note], ['delegation.get', { threadId }, note], ['collaboration.get', { threadId }, note],
    ['terminals.list', { threadId }, note], ['workflows.list', { threadId }, note], ['threads.tasks.get', { threadId }, note], ['council.list', { threadId }, note],
  ];
  return [
    ...first, ['threads.list', {}], ['threads.list', { projectId }, 'one project'], ['threads.list', { includeArchived: true }, 'archived too'], ['threads.archived', {}],
    ['threads.listChanges', { page: true, since: cursor }, 'nothing moved'], ['threads.listChanges', { page: true, since: { ...cursor, seq: cursor.seq - 200 } }, '200 moved'],
    ['composer.list', {}], ['threads.deleted', {}], ...of(id, '5,000 messages'), ...of(middle), ...of(parent, 'with children'), ...of(the.at, 'a mochi'),
    ['threads.get', { threadId: id }, '5,000 messages, whole parts'], ['messages.list', { threadId: id, before: the.halfway, ...reading }], ['messages.list', { threadId: id, from: 0, ...reading }, 'from the first'],
    ['messages.toolOutput', { threadId: id, messageId: the.output.message, toolId: the.output.tool }], ['messages.toolPart', { threadId: id, messageId: the.output.message, toolId: the.output.tool }],
    ['messages.toolOutput', { threadId: id, messageId: the.picture.message, toolId: the.picture.tool }, 'a picture'], ['messages.thinking', { threadId: id, messageId: the.thinking.message, partIndex: the.thinking.idx }],
    ['threads.search', { query: the.frequent }, 'a word said everywhere'], ['threads.search', { query: the.rare }, 'a rare word'], ['threads.search', { query: `${the.rare} ${the.frequent}` }, 'two words'],
    ['threads.search', { query: the.rare.slice(1, 5) }, 'the middle of a word'], ['threads.search', { query: the.frequent[0]! }, 'one letter'],
    ['usage.history', { edges: days(30) }, '30 days'], ['usage.history', { edges: days(365) }, 'a year'], ['usage.history', { edges: days(30), projectId }, '30 days of a project'],
    ['usage.get', {}], ['usage.get', { threadId: id }, '5,000 messages'], ['usage.thread', { threadId: id, edges: days(30) }, '5,000 messages'], ['whips.stats', { edges: days(30) }],
    ['threads.agentShape', { threadId: id }], ['collaboration.directory', { threadId: id }], ['collaboration.contacts', { threadId: id }], ['collaboration.identity', {}], ['collaboration.peers', {}],
    ['trace.get', { threadId: id }, '5,000 messages'], ['todos.list', { threadId: id }], ['panelApps.list', { threadId: id }], ['workflows.templates.list', { threadId: id }],
    ['agents.runtime.get', { agentId: mochi }], ['agents.brain.get', { agentId: mochi }], ['agents.domains.list', { agentId: mochi }], ['agents.notebooks.list', { agentId: mochi }],
    ['incidents.list', { projectId }], ['projects.icon', { projectId }], ['projects.files', { projectId, query: '' }], ['worktrees.list', { projectId }], ['files.list', { threadId: id }], ['git.status', { threadId: id }],
    ['contacts.get', {}], ['sessions.list', {}], ['announcements.list', {}], ['push.status', {}], ['mcp.list', {}], ['plugins.list', {}], ['plugins.ui', {}], ['quotas.list', {}], ['secrets.list', { threadId: id }],
    ['resources.list', {}], ['core.logs', { since: 0, limit: 200 }], ['diagnostics.summary', {}],
  ];
}

const chosen = (asks: Ask[]): Ask[] => asks.filter(([method, , note]) => `${method} (${note ?? ''})`.includes(options.grep));

/** What a person does, one after the other, each time to other conversations. */
async function writes(side: Side, run: number): Promise<void> {
  const own = the.plain.slice(20 + run * 12, 32 + run * 12);
  const one = (at: number): string => own[at]!;
  const say = async (threadId: string, note?: string): Promise<void> => {
    const over = side.client.next('turn.finished', (event) => event.threadId === threadId, 60_000);
    await ask(side, ['turns.start', { threadId, prompt: 'hello' }, note], 'write');
    await over;
  };
  // What a person writes in is open before them.
  for (const threadId of [...own, the.long, the.parent]) await side.client.call('threads.get', { threadId, limit: INITIAL_MESSAGE_PAGE });
  const { revision = 0 } = await side.client.call('composer.get', { section: 'inputs', id: one(0) }) ?? {};
  for (let key = 0; key < 10; key += 1) {
    const input = { text: 'w'.repeat(300 + key), attachments: [], queued: [], paused: false };
    await ask(side, ['composer.put', { section: 'inputs', id: one(0), value: { input }, expectedRevision: revision + key }, 'one more letter'], 'write');
  }
  const after: Ask[] = [
    ['threads.update', { threadId: one(1), title: `renamed ${run}` }], ['threads.pin', { threadId: one(1) }], ['threads.markRead', { threadId: one(2) }],
    ['threads.focus', { threadId: one(2), protectedThreadIds: [], protectAllThreads: false }], ['threads.archive', { threadId: one(3) }], ['threads.archive', { threadId: one(3), archived: false }, 'back'],
    ['threads.archive', { threadId: the.parent }, 'with children'], ['threads.archive', { threadId: the.parent, archived: false }, 'with children, back'],
    ['threads.snooze', { threadId: one(4), until: Date.now() + DAY }], ['threads.remove', { threadId: one(5) }], ['threads.restore', { threadId: one(5) }],
    ['settings.set', { warmProcessMinutes: 3 + run }], ['projects.rename', { projectId: the.project, name: `project ${run}` }], ['todos.add', { threadId: one(6), text: 'look at it' }],
    ['whips.record', { threadId: one(6) }],
  ];
  for (const each of chosen(after)) await ask(side, each, 'write');
  await say(one(7));
  await say(the.long, '5,000 messages');
  // The conversations a person deleted a month ago leave with the first thing put away in a day: about as many as they
  // delete in one.
  const db = new Database(join(side.dir, 'boite.db'));
  db.exec('PRAGMA busy_timeout = 5000');
  db.query('UPDATE trash SET at = ? WHERE root IN (SELECT id FROM trash WHERE id = root ORDER BY at LIMIT ?)').run(Date.now() - 31 * DAY, Math.round(the.plain.length / 2));
  db.close();
  await ask(side, ['threads.archive', { threadId: one(8) }, 'the first of a day'], 'write');
}

/** Agents that write all the while, each to a conversation of its own, until the function given back is called. */
async function crowd(side: Side): Promise<() => Promise<void>> {
  let goes = true;
  const threads = the.plain.slice(200, 200 + Number(options.agents));
  const prompt = `/slow 15\n/tool ${'output '.repeat(600)}\n${'words that an agent says while a person reads '.repeat(60)}`;
  const say = (threadId: string): Promise<unknown> => side.client.call('turns.start', { threadId, prompt }).catch((error: Error) => problems.add(`${side.label} an agent: ${error.message}`));
  const off = side.client.on('turn.finished', ({ threadId }) => { if (goes && threads.includes(threadId)) void say(threadId); });
  await Promise.all(threads.map(say));
  await Bun.sleep(1500);
  return async () => {
    goes = false;
    off();
    await Promise.all(threads.map((threadId) => side.client.call('turns.stop', { threadId }).catch(() => null)));
    await Bun.sleep(300);
  };
}

const labels = binaries.length > 1 ? ['before', 'after'] : ['core'];
const dirs = labels.map((_, number) => number === 0 ? folder : `${folder}.${number}`);
for (const dir of dirs.slice(1)) {
  assert.equal(await Bun.spawn(['cp', '-a', '--reflink=auto', folder, dir], { stderr: 'inherit' }).exited, 0);
}
let sides: Side[] = [];
if (phases.has('starts')) {
  for (let run = 0; run < Math.min(runs, 5); run += 1) {
    for (const [number, label] of labels.entries()) {
      const shell = { label, dir: dirs[number]! } as Side;
      await forget(shell);
      const from = now();
      const side = await start(label, binaries[number]!, shell.dir);
      keep(side, 'start to the first connection', side.connected - from, 0, from);
      const asked = now();
      await Promise.all(first.map(async ([method, params]) => {
        await side.client.call(method as 'settings.get', params as Record<string, never>);
        keep(side, `start ${method}`, side.answer.at - asked, side.answer.bytes, asked);
      }));
      keep(side, 'start, all it asks at once', now() - asked, 0, asked);
      if (run === 0) weigh(side, 'after its start and the first screen');
      await stop(side);
      repeats.push({ side: label, phase: 'starts', from, until: now() });
    }
  }
}
for (const [number, label] of labels.entries()) sides.push(await start(label, binaries[number]!, dirs[number]!));
const asks = chosen(await questions(sides[0]!));
if (phases.has('reads')) {
  for (let run = 0; run < runs; run += 1) {
    for (const each of asks) {
      for (const side of sides) {
        await forget(side);
        await ask(side, each, 'cold');
      }
    }
  }
  for (const each of asks) {
    for (const side of sides) await side.client.call(each[0], each[1] as never).catch(() => null);
    for (let run = 0; run < runs; run += 1) for (const side of sides) {
      const from = now();
      await ask(side, each, 'warm');
      repeats.push({ side: side.label, phase: `warm ${called(each)}`, from, until: now() });
    }
  }
  sides.forEach((side) => weigh(side, 'after every question'));
}
if (phases.has('writes')) {
  for (let run = 0; run < runs; run += 1) for (const side of sides) {
    const from = now();
    await writes(side, run);
    repeats.push({ side: side.label, phase: 'writes', from, until: now() });
  }
  sides.forEach((side) => weigh(side, 'after the writes of a person'));
}
if (phases.has('load')) {
  for (let run = 0; run < runs; run += 1) {
    for (const side of sides) {
      const from = now();
      const quiet = await crowd(side);
      for (const each of asks) await ask(side, each, 'crowd');
      await quiet();
      repeats.push({ side: side.label, phase: 'load', from, until: now() });
    }
  }
  sides.forEach((side) => weigh(side, `after ${options.agents} agents at work`));
}
for (const side of sides) await side.client.call('threads.search', { query: the.frequent });
sides.forEach((side) => weigh(side, 'after a search for a word said everywhere'));
await Bun.sleep(15_000);
sides.forEach((side) => weigh(side, 'a quarter of a minute later'));
for (const side of sides) await stop(side);

/** What everybody else waited while each case was asked. */
for (const { side, what, from, until } of spans) {
  const cell = table.get(what)!.get(side)!;
  cell.held.push(Math.max(0, ...waits.get(side)!.filter(({ at, ms }) => at + ms > from && at < until).map(({ ms }) => ms)));
}
const show = (value: number): string => value < 10 ? value.toFixed(1) : value.toFixed(0);
const cells = (cell?: Measured): string => cell
  ? `${show(median(cell.ms))} | ${show(Math.max(...cell.ms))} | ${show(Math.max(0, ...cell.held))} | ${(cell.bytes / 1024).toFixed(0)}` : ' | | | ';
const worst = (row: Map<string, Measured>): number => median(row.get(labels[0]!)?.ms ?? [0]);
console.log(`| case | ${labels.map((label) => `${label}: median ms | worst | another client | KiB`).join(' | ')} |\n|---|${labels.map(() => '--:|--:|--:|--:|').join('')}`);
for (const [what, row] of [...table].sort(([, one], [, other]) => worst(other) - worst(one))) {
  console.log(`| ${what} | ${labels.map((label) => cells(row.get(label))).join(' | ')} |`);
}
console.log(`\n| core | when | its own memory, MiB | all it has mapped, MiB |\n|---|---|--:|--:|\n${memory.join('\n')}`);
if (options.json) await Bun.write(options.json, JSON.stringify({ table: [...table].map(([what, row]) => [what, Object.fromEntries(row)]), memory }));

for (const [number, label] of labels.entries()) {
  const logs = join(dirs[number]!, 'logs');
  const lines = readdirSync(logs).filter((name) => name.endsWith('.ndjson')).flatMap((name) => readFileSync(join(logs, name), 'utf8').split('\n'));
  const told = lines.filter(Boolean).map((line) => JSON.parse(line) as { at: number; message: string }).filter(({ at }) => at >= began);
  /** What this client asked between two moments, and what the core said it did. */
  const during = (from: number, until: number): string => {
    const asked = spans.filter((span) => span.side === label && span.from < until && span.until > from).map(({ what }) => what);
    const said = told.filter(({ at }) => at > from - 2 && at < until + 2).map(({ message }) => `"${message.slice(0, 120)}"`);
    return [...new Set([...asked, ...said])].slice(0, 4).join(', ') || 'nothing that is known';
  };
  const longest = waits.get(label)!.sort((one, other) => other.ms - one.ms);
  console.log(`\n${label}: ${longest.length} questions of the other client, ${longest.filter(({ ms }) => ms > 20).length} over 20 ms. The longest:`);
  for (const { at, ms } of longest.slice(0, 12)) console.log(`- ${ms.toFixed(1)} ms during ${during(at, at + ms)}`);
  // The core names each change that every other one waited over 10 ms for.
  const held: Held[] = told.flatMap(({ at, message }) => {
    const [, place, time, unit] = /the change at (\S+) held the journal for ([\d.]+)(m?s)/.exec(message) ?? [];
    return place ? [{ at, place, ms: Number(time) * (unit === 's' ? 1000 : 1) }] : [];
  });
  if (number === labels.length - 1) over.push(...tooLong(held.map(({ at, place, ms }) => {
    // Every write that a client asks for is one place in the router, so what was asked says which it is.
    const middle = at - ms / 2;
    const asked = place.includes('router.rs') ? spans.find((span) => span.side === label && span.what.startsWith('write ') && span.from <= middle && span.until >= middle) : undefined;
    return { place: asked ? `${place}, ${asked.what},` : place, ms, at: middle };
  }), repeats.filter(({ side }) => side === label)));
  console.log(`\n${label}: ${held.length} changes held the journal over 10 ms. The longest:`);
  for (const { at, place, ms } of held.sort((one, other) => other.ms - one.ms).slice(0, 12)) console.log(`- ${ms.toFixed(1)} ms at ${place} during ${during(at - ms, at)}`);
}
if (problems.size > 0) console.log(`\nNot answered:\n${[...problems].map((problem) => `- ${problem}`).join('\n')}`);
if (options.limits) {
  over.push(...tooSlow([...table].map(([what, row]) => ({ what, ms: row.get(labels.at(-1)!)?.ms ?? [] }))), ...unanswered([...problems].filter((problem) => problem.startsWith(`${labels.at(-1)} `))));
  console.log(over.length > 0 ? `\nOver the limits:\n${over.map((what) => `- ${what}`).join('\n')}` : '\nWithin the limits.');
}
process.exit(options.limits && over.length > 0 ? 1 : 0);
