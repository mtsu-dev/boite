/**
 * The data folder of the Boite before this one, as somebody leaves it who has worked with it all day for months: 14,500
 * conversations of which half are in the trash, 75,000 messages, 250,000 parts, 23 mochis, about 10 GB.
 *
 *   bun bench/old-journal.ts <new folder> [--scale 1] [--seed 1]
 *
 * The TypeScript core of this checkout makes one of each kind of conversation first, with the echo agent, so what is in
 * `journal.db` has the shape that this core gave it. Their rows are then written again and again under other ids, with
 * words made up from the seed: a few conversations of 5,000 messages, of which one that is old, calls whose output weighs
 * a megabyte, pictures that a person sent, archived ones, sub-agents, workflows, letters, drafts. `--scale 0.1` makes a
 * tenth of the conversations and of the bytes. In the end that core starts on it once more and says what it finds. See
 * what the next core does with it with `bench/first-hour.ts`.
 */
import { Database, type SQLQueryBindings } from 'bun:sqlite';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { TOOL_OUTPUT_PREVIEW_CHARS } from '../packages/contracts/src/index.ts';
import { connect, type CoreClient } from '../packages/core/src/client.ts';
import { startJournalCore, type RunningCore } from '../tests/e2e/lib/core.ts';

const { values: options, positionals } = parseArgs({
  allowPositionals: true,
  options: { scale: { type: 'string', default: '1' }, seed: { type: 'string', default: '1' } },
});
const folder = resolve(positionals[0] ?? '');
assert(positionals[0], 'give the path of a new folder');
const file = join(folder, 'journal.db');
assert(!existsSync(file), `${folder} has a journal already`);
const scale = Number(options.scale);
const many = (count: number): number => Math.max(1, Math.round(count * scale));

const DAY = 24 * 60 * 60 * 1000;
const PROJECTS = 40;
const MOCHIS = 23;
/** How many conversations are on the list, put away and in the trash, those they started included. */
const [OPEN, ARCHIVED, DELETED] = [many(7000), many(500), many(7000)];
/** Those that never end, when each last moved, and the messages of each. */
const LONG = [0, DAY, 20 * DAY, 170 * DAY];
const LONGEST = Math.max(50, Math.round(5000 * Math.min(1, scale * 2)));
const WORKFLOWS = many(200);
const DRAFTS = many(40);

let state = Number(options.seed) >>> 0;
/** The same numbers from the same seed, between 0 and 1. */
function random(): number {
  state = (state + 0x6d2b79f5) >>> 0;
  let mixed = Math.imul(state ^ (state >>> 15), state | 1);
  mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
  return ((mixed ^ (mixed >>> 14)) >>> 0) / 2 ** 32;
}
const below = (limit: number): number => Math.floor(random() * limit);
const pick = <T>(of: readonly T[]): T => of[below(of.length)]!;
/** Mostly small, sometimes far larger, `middle` as often passed as not. */
const uneven = (middle: number, spread: number): number =>
  middle * Math.exp(spread * Math.sqrt(-2 * Math.log(1 - random())) * Math.cos(2 * Math.PI * random()));

const SYLLABLES = 'ba be bi bo da de di do fa fi ga go ka ke ki ko la le li lo ma me mi mo na ne ni no pa pe ra re ri ro sa se si so ta te ti to va ve vi zo'.split(' ');
const WORDS = Array.from({ length: 24_000 }, () => Array.from({ length: 2 + below(3) }, () => pick(SYLLABLES)).join(''));
/** The few that everybody says all the time come first, as in any language. */
const word = (): string => WORDS[Math.floor(WORDS.length ** random()) - 1]!;
const text = (length: number): string => {
  let said = word();
  while (said.length < length) said += random() < 0.08 ? `.\n\n${word()}` : ` ${word()}`;
  return said;
};
const LETTERS = '0123456789abcdefghjkmnpqrstvwxyz';
const newId = (prefix: string): string => `${prefix}_${Array.from({ length: 20 }, () => LETTERS[below(32)]).join('')}`;

type Row = Record<string, SQLQueryBindings>;
/** The rows of one conversation or more, by table. */
type Rows = Map<string, Row[]>;

async function finished(client: CoreClient, threadId: string, prompt: string): Promise<void> {
  const over = client.next('turn.finished', (event) => event.threadId === threadId, 60_000);
  await client.call('turns.start', { threadId, prompt });
  await over;
}

/** Asked to end, a core has all of it in its journal. */
async function stop(core: RunningCore, client: CoreClient): Promise<void> {
  client.close();
  await fetch(new URL('/shutdown', core.url), { method: 'POST', headers: { authorization: `Bearer ${core.token}` } }).catch(() => null);
  await Promise.race([core.exited, Bun.sleep(20_000)]);
  await core.stop({ keepDataDir: true });
}

/** One of each, made by the core itself. */
async function first(): Promise<Record<'plain' | 'family' | 'deleted' | 'mochi', string[]>> {
  const core = await startJournalCore({ dataDir: folder });
  const client = await connect(core.url, core.token, { requestTimeoutMs: 120_000 });
  const account = (await client.call('accounts.list', {})).find((one) => one.providerId === 'echo')!;
  const route = { providerId: 'echo', accountId: account.id };
  const projects: string[] = [];
  for (let number = 0; number < PROJECTS; number += 1) {
    const path = join(folder, 'work', `${word()}-${number}`);
    mkdirSync(path, { recursive: true });
    projects.push((await client.call('projects.add', { path })).id);
  }
  const create = async (): Promise<string> => {
    const { id } = await client.call('threads.create', { projectId: projects[0]!, ...route, title: 'one of many' });
    await finished(client, id, 'hello');
    return id;
  };
  const mochis = Array.from({ length: MOCHIS }, (_, number) => {
    const selection = { ...route, model: 'echo', effort: null, permissionMode: 'default' };
    const value = { name: `${word()} ${number}`, domain: text(40), instructions: `/slow 0\n${text(600)}`, avatar: '', status: 'active', selection };
    return client.call('agents.profile.save', { value } as never);
  });
  const [plain, parent, deleted] = await Promise.all([create(), create(), create(), ...mochis]) as [string, string, string];
  const { thread: { id: threadId } } = await client.call('delegation.spawn', { threadId: parent, task: 'look at it', requestId: 'one' });
  const plan = { name: 'look', steps: [{ id: 'one', task: 'look' }, { id: 'two', task: 'and again {{one}}', after: ['one'] }] };
  const run = await client.call('workflows.start', { threadId: parent, plan, requestId: 'two' });
  for (let look = 0; (await client.call('workflows.get', { threadId: parent, runId: run.id })).status === 'running'; look += 1) {
    assert(look < 200, 'the workflow does not end');
    await Bun.sleep(100);
  }
  const input = { text: text(300), attachments: [], queued: [], paused: false };
  await client.call('composer.put', { section: 'inputs', id: plain, value: { input }, expectedRevision: 0 });
  await client.call('threads.remove', { threadId: deleted });
  for (let look = 0; (await client.call('scheduler.get', {})).running.length > 0; look += 1) {
    assert(look < 600, 'the mochis do not end their first words');
    await Bun.sleep(100);
  }
  const mochi = (await client.call('agents.snapshot', {})).sessions.map((session) => session.threadId);
  await stop(core, client);
  return { plain: [plain], family: [parent, threadId], deleted: [deleted], mochi };
}

const started = performance.now();
const seconds = (): string => `${((performance.now() - started) / 1000).toFixed(0)} s`;
mkdirSync(folder, { recursive: true });
const made = await first();
console.log(`${seconds()}: the core made one of each`);

const db = new Database(file);
db.exec('PRAGMA journal_mode = DELETE; PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF; PRAGMA locking_mode = EXCLUSIVE; PRAGMA cache_size = -400000; PRAGMA temp_store = MEMORY');
// No routine wakes a mochi while something is measured.
db.exec("UPDATE agent_entities SET data = json_set(data, '$.enabled', json('false'), '$.nextAt', NULL) WHERE kind = 'routine'");
const rowsOf = (table: string, where: string): Row[] => db.query<Row, []>(`SELECT * FROM ${table} WHERE ${where}`).all();
const inserts = new Map<string, (row: Row) => void>();
function insert(table: string, row: Row): void {
  let write = inserts.get(table);
  if (!write) {
    const names = db.query<{ name: string }, []>(`PRAGMA table_info(${table})`).all().map(({ name }) => name);
    const statement = db.query(`INSERT INTO ${table} (${names.join(', ')}) VALUES (${names.map(() => '?').join(', ')})`);
    inserts.set(table, write = (given) => { statement.run(...names.map((name) => given[name] ?? null)); });
  }
  write(row);
}

/** All that the journal has of these conversations but what was said in them, which is [made up](say). */
function template(threads: string[]): Rows {
  const any = `(${threads.map((id) => `'${id}'`).join(', ')})`;
  const where = {
    threads: `id IN ${any}`, thread_deletions: `thread_id IN ${any}`, delegated_agents: `thread_id IN ${any}`, delegation_messages: `root_id IN ${any}`,
    workflow_runs: `root_id IN ${any}`, composer_records: `id IN ${any}`, settings: `instr(key, ':') AND substr(key, instr(key, ':') + 1) IN ${any}`,
  };
  return new Map(Object.entries(where).map(([table, which]) => [table, rowsOf(table, which)]));
}

const SPOKEN = rowsOf('turns', `thread_id = '${made.plain[0]!}' LIMIT 1`)[0]!;
const now = Date.now();

interface Value { data: Uint8Array | string; digest: string; codec: number; preview: string | null; chars: number }
/** A long value as the core keeps it beside the message (`journal/part-blobs.ts`). */
function apart(whole: string, preview: string | null): Value {
  const data = Bun.zstdCompressSync(whole, { level: 3 });
  const [digest, chars] = [Bun.hash(whole).toString(36), whole.length];
  return data.length <= whole.length * 0.95 ? { data, digest, codec: 1, preview, chars } : { data: whole, digest, codec: 0, preview, chars };
}
/** Outputs are compressed once and used again. */
const outputs = ([[4_200, 40], [16_000, 40], [120_000, 30], [1_000_000, 24]] as const).map(([size, count]) => Array.from({ length: count }, () => {
  const whole = text(Math.max(4096, uneven(size, 0.5)));
  return apart(whole, whole.slice(0, TOOL_OUTPUT_PREVIEW_CHARS));
}));
/** What does not get smaller: a picture that an agent looked at, or that a person sent. */
const pictures = Array.from({ length: 24 }, () => {
  const noise = Uint32Array.from({ length: 225_000 }, () => random() * 2 ** 32);
  return apart(new Uint8Array(noise.buffer).toBase64(), null);
});
console.log(`${seconds()}: the words and the outputs are there`);

/** The parts of a message on their way in, with their long values apart. */
class Parts {
  readonly #all: object[] = [];
  constructor(readonly message: string, readonly thread: string) {}

  put(part: object, field?: string, value?: Value): void {
    if (field && value) insert('part_blobs', { message_id: this.message, part_index: this.#all.length, field, thread_id: this.thread, ...value });
    this.#all.push(field ? { ...part, $blob: [field] } : part);
  }

  json(): string {
    return JSON.stringify(this.#all);
  }
}

const TOOLS = ['Bash', 'Read', 'Edit', 'Grep', 'Write', 'WebFetch'];
function call(parts: Parts, at: number): void {
  const name = random() < 0.01 ? 'Task' : pick(TOOLS);
  const input = name === 'Edit'
    ? { file_path: `src/${word()}/${word()}.ts`, old_string: text(uneven(300, 1)), new_string: text(uneven(400, 1)) }
    : name === 'Write' ? { file_path: `src/${word()}.ts`, content: text(Math.min(15_000, uneven(1500, 1))) } : { command: `${word()} --${word()} ${word()}`, description: text(40) };
  const tool = { type: 'tool', toolId: newId('toolu'), name, input, output: '', status: random() < 0.05 ? 'error' : 'done', startedAt: at, finishedAt: at + below(20_000) };
  const size = random();
  if (size < 0.4) return parts.put({ ...tool, output: text(uneven(80, 0.5)).slice(0, 250) });
  if (size > 0.93) {
    const documents = [{ kind: 'image', mimeType: 'image/png', data: '' }];
    return parts.put({ ...tool, output: 'one picture', documents }, 'documents.0', { ...pick(pictures), preview: null });
  }
  parts.put(tool, 'output', pick(outputs[size < 0.66 ? 0 : size < 0.82 ? 1 : size < 0.897 ? 2 : 3]!));
}

const MODELS = [['claude', 'large-1'], ['claude', 'small-1'], ['codex', 'long-2'], ['echo', 'echo']] as const;
/** What was said in a conversation: `count` messages, a question and its answer in turn, until `until`. */
function say(thread: string, count: number, until: number): void {
  const turns = Math.max(1, Math.round(count / 2));
  const pace = Math.min(DAY / 2, (120 * DAY) / turns);
  for (let turn = turns; turn > 0; turn -= 1) {
    const at = Math.round(until - turn * pace * (0.5 + random() / 2));
    const id = newId('trn');
    const [providerId, model] = pick(MODELS);
    const usage = { ...JSON.parse(SPOKEN.usage as string), inputTokens: below(9000), outputTokens: below(5000), cacheReadTokens: below(400_000), cacheWriteTokens: below(30_000) };
    const execution = { ...JSON.parse(SPOKEN.execution as string), providerId, model };
    insert('turns', {
      ...SPOKEN, id, thread_id: thread, queued_at: at, started_at: at + 5, finished_at: at + 60_000 + below(600_000), usage: JSON.stringify(usage), execution: JSON.stringify(execution),
    });
    for (const role of ['user', 'assistant']) {
      const [message, isAnswer] = [newId('msg'), role === 'assistant'];
      const parts = new Parts(message, thread);
      if (!isAnswer) {
        parts.put({ type: 'text', text: text(uneven(160, 1)) });
        if (random() < 0.02) parts.put({ type: 'image', mimeType: 'image/png', data: '', alt: `${word()}.png` }, 'data', { ...pick(pictures), preview: '{}' });
      }
      const length = isAnswer ? Math.max(1, Math.round(uneven(4.4, 0.75))) : 0;
      for (let index = 0; index < length; index += 1) {
        const [kind, moment] = [random(), at + 2000 + index * 1000];
        if (index === length - 1 || kind < 0.2) parts.put({ type: 'text', text: text(uneven(500, 0.9)) });
        else if (kind < 0.35) parts.put({ type: 'thinking', text: text(uneven(600, 0.8)), startedAt: moment, finishedAt: moment + 900 });
        else call(parts, moment);
      }
      insert('messages', { id: message, thread_id: thread, turn_id: id, role, parts: parts.json(), state: 'complete', created_at: isAnswer ? at + 2000 : at });
    }
  }
}

const ID = /\b(thr|trn|msg|wfr|ltr|let|req)_[0-9a-z]{20}\b/g;
const LETTER = /\b[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\b/g;
/** Writes the rows of a template under other ids, `ago` before now, `change` made to each conversation. Gives their ids. */
function copy(rows: Rows, projects: string[], ago: number, change: Row = {}, without: string[] = []): string[] {
  const [ids, project] = [new Map<string, string>(), pick(projects)];
  const other = (id: string, make: () => string): string => ids.get(id) ?? ids.set(id, make()).get(id)!;
  const renamed = (whole: string): string => whole
    .replace(ID, (id, prefix: string) => other(id, () => newId(prefix)))
    .replace(LETTER, (id) => other(id, () => `${newId('').slice(1).replace(/[^0-9a-f]/g, '0').padEnd(32, '1').replace(/^(.{8})(.{4})(.{4})(.{4})(.{12}).*$/, '$1-$2-$3-$4-$5')}`))
    .replace(/\bprj_[0-9a-z]{20}\b/g, project)
    .replace(/\b1[789]\d{11}\b/g, (at) => String(Number(at) - ago));
  const threads: string[] = [];
  for (const [table, all] of rows) {
    if (without.includes(table)) continue;
    for (const row of all) {
      const next: Row = Object.fromEntries(Object.entries(row).map(([name, value]) =>
        [name, typeof value === 'string' ? renamed(value) : typeof value === 'number' && value > 1.7e12 ? value - ago : value]));
      if (table === 'threads') {
        Object.assign(next, { title: text(12 + below(40)).replaceAll('\n', ' '), first_unread_message_id: null }, change);
        threads.push(next.id as string);
      }
      insert(table, next);
    }
  }
  return threads;
}

const projects = db.query<{ id: string }, []>('SELECT id FROM projects').all().map(({ id }) => id);
const [plain, family, deleted] = [template(made.plain), template(made.family), template(made.deleted)];
/** How long ago one last moved: many this week, some half a year away. */
const age = (longest: number): number => Math.round(60_000 + longest * random() ** 3);
/** The messages of one that ends one day. */
const length = (): number => Math.min(400, Math.max(2, uneven(2.35, 0.8)));
/** On the list, or put away. */
const listed = (): Row => ({ archived: 0, archived_at: null, done_at: null, unread: random() < 0.05 ? 1 : 0, pinned: random() < 0.003 ? 1 : 0 });

const jobs: (() => void)[] = [];
const long = LONG.map((ago) => ({ id: copy(plain, projects, ago, listed(), ['composer_records'])[0]!, until: now - ago }));
for (const { id, until } of long) jobs.push(() => say(id, LONGEST, until));
for (const mochi of made.mochi) jobs.push(() => say(mochi, Math.round(160 * Math.min(1, scale * 2)), now));
let [drafts, workflows] = [DRAFTS, WORKFLOWS];
for (let count = LONG.length; count < OPEN;) {
  const isFamily = random() < 0.08;
  count += isFamily ? 2 : 1;
  jobs.push(() => {
    const ago = age(180 * DAY);
    const without = [...(drafts-- > 0 ? [] : ['composer_records']), ...(isFamily && workflows-- > 0 ? [] : ['workflow_runs'])];
    for (const id of copy(isFamily ? family : plain, projects, ago, listed(), without)) say(id, length(), now - ago);
  });
}
for (let number = 0; number < ARCHIVED; number += 1) {
  jobs.push(() => {
    const ago = age(180 * DAY);
    for (const id of copy(plain, projects, ago, { archived: 1, archived_at: now - ago }, ['composer_records'])) say(id, length(), now - ago);
  });
}
for (let number = 0; number < DELETED; number += 1) {
  // That core forgets one after 30 days: none of them leaves while something is measured.
  jobs.push(() => {
    const ago = Math.round(DAY * (1 + 24 * random()));
    for (const id of copy(deleted, projects, ago)) say(id, length(), now - ago);
  });
}
// In no order: the rows of one conversation lie between those of others, as they do when many are at work.
for (let at = jobs.length - 1; at > 0; at -= 1) {
  const other = below(at + 1);
  [jobs[at], jobs[other]] = [jobs[other]!, jobs[at]!];
}
for (let at = 0; at < jobs.length; at += 250) db.transaction(() => jobs.slice(at, at + 250).forEach((job) => job()))();
db.exec('PRAGMA journal_mode = WAL');
const count = (what: string): number => db.query<{ count: number }, []>(`SELECT count(*) AS count FROM ${what}`).get()!.count;
const gone = 'thread_id IN (SELECT thread_id FROM thread_deletions)';
const parts = db.query<{ parts: number }, []>('SELECT sum(json_array_length(parts)) AS parts FROM messages').get()!.parts;
const bytes = (which: string): string => (db.query<{ bytes: number }, []>(
  `SELECT (SELECT coalesce(sum(length(parts)), 0) FROM messages WHERE ${which}) + (SELECT coalesce(sum(length(data)), 0) FROM part_blobs WHERE ${which}) AS bytes`).get()!.bytes / 1e9).toFixed(1);
const written = { conversations: count('threads'), deleted: count('thread_deletions'), turns: count('turns'), messages: count('messages'), parts };
const listedNow = count('threads WHERE NOT archived AND id NOT IN (SELECT thread_id FROM thread_deletions)');
console.log(`${seconds()}: ${JSON.stringify(written)}, ${bytes(`NOT ${gone}`)} GB said in those that live, ${bytes(gone)} GB in the trash`);
db.close();
console.log(`${seconds()}: ${(statSync(file).size / 1e9).toFixed(1)} GB`);

const core = await startJournalCore({ dataDir: folder });
const client = await connect(core.url, core.token, { requestTimeoutMs: 120_000 });
const list = await client.call('threads.list', {});
assert.equal(list.length, listedNow, 'the core lists them all');
assert.equal((await client.call('threads.deleted', {})).length, written.deleted, 'and those in the trash');
const threadId = long[0]!.id;
const opened = await client.call('threads.get', { threadId, limit: 60, compactToolParts: true });
const [messageId, folded] = opened.messages.flatMap((one) => one.parts.map((it) => [one.id, it] as const)).find(([, it]) => it.type === 'tool' && it.outputDeferred === true)!;
assert(folded.type === 'tool');
const { output } = await client.call('messages.toolOutput', { threadId, messageId, toolId: folded.toolId });
assert(output!.length > 256, 'an output that is folded opens');
const found = await client.call('threads.search', { query: WORDS[0]! });
console.log(`${seconds()}: the core lists ${list.length}, opens one with ${opened.messages.length} messages from ${opened.messageOffset}, and finds ${JSON.stringify(found).length} bytes for "${WORDS[0]}"`);
await stop(core, client);
process.exit(0);
