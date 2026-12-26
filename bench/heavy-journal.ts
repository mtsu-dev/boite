/**
 * The data folder of somebody who has worked with Boite all day for months: 14,500 conversations of which half are in the
 * trash, 72,600 messages, 250,000 parts, 23 mochis, about 10 GB.
 *
 *   bun bench/heavy-journal.ts <boite> <new folder> [--scale 1] [--seed 1]
 *
 * `boite` is the Rust core. It has one of each kind of conversation made first, by the echo agent, so what is in the
 * journal has the shape of that very build. Their rows are then written again and again under other ids, with words made
 * up from the seed: a few conversations of 5,000 messages, calls whose output weighs a megabyte, archived ones,
 * sub-agents, workflows, letters, drafts. `--scale 0.1` makes a tenth of the conversations and of the bytes. In the end the
 * core starts on it once more and says what it finds. Measure on it with `bench/answers.ts`.
 */
import { Database, type SQLQueryBindings } from 'bun:sqlite';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import type { CoreClient } from '../packages/core/src/client.ts';
import { startRustCore } from './lib/rust-core.ts';

const { values: options, positionals } = parseArgs({
  allowPositionals: true,
  options: { scale: { type: 'string', default: '1' }, seed: { type: 'string', default: '1' } },
});
const [binary, folder] = positionals.map((path) => resolve(path));
assert(binary && folder, 'give the path of boite and that of a new folder');
assert(!existsSync(join(folder, 'boite.db')), `${folder} has a journal already`);
const scale = Number(options.scale);
const many = (count: number): number => Math.max(1, Math.round(count * scale));

const DAY = 24 * 60 * 60 * 1000;
const PROJECTS = 40;
const MOCHIS = 23;
/** How many conversations are on the list, put away and in the trash, those they started included. */
const [OPEN, ARCHIVED, DELETED] = [many(7000), many(500), many(7000)];
/** Those that never end, and the messages of each. */
const [LONG, LONGEST] = [Math.min(4, many(4)), 5000];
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

/** One of each, made by the core itself. */
async function first(): Promise<Record<'plain' | 'family' | 'deleted' | 'mochi', string[]>> {
  const core = await startRustCore(binary!, folder!);
  const client = await core.connect();
  for (const { id } of (await client.call('providers.list', {})).loaded) {
    if (id !== 'echo') await client.call('providers.setEnabled', { providerId: id, enabled: false });
  }
  const account = (await client.call('accounts.list', {})).find((one) => one.providerId === 'echo')!;
  const route = { providerId: 'echo', accountId: account.id };
  const projects: string[] = [];
  for (let number = 0; number < PROJECTS; number += 1) {
    const path = join(folder!, 'work', `${word()}-${number}`);
    mkdirSync(path, { recursive: true });
    projects.push((await client.call('projects.add', { path })).id);
  }
  const create = async (): Promise<string> => {
    const { id } = await client.call('threads.create', { projectId: projects[0]!, ...route, title: 'one of many' });
    await finished(client, id, 'hello');
    return id;
  };
  const [plain, parent, deleted] = [await create(), await create(), await create()];
  const child = client.next('turn.finished', (event) => event.threadId !== parent, 60_000);
  await client.call('delegation.spawn', { threadId: parent, task: 'look at it', requestId: 'one' });
  const { threadId } = await child;
  const plan = { name: 'look', steps: [{ id: 'one', task: 'look' }, { id: 'two', task: 'and again {{one}}', after: ['one'] }] };
  const run = await client.call('workflows.start', { threadId: parent, plan, requestId: 'two' });
  for (let look = 0; (await client.call('workflows.get', { threadId: parent, runId: run.id })).status === 'running'; look += 1) {
    assert(look < 200, 'the workflow does not end');
    await Bun.sleep(100);
  }
  const input = { text: text(300), attachments: [], queued: [], paused: false };
  await client.call('composer.put', { section: 'inputs', id: plain, value: { input }, expectedRevision: 0 });
  await client.call('threads.remove', { threadId: deleted });
  for (let number = 0; number < MOCHIS; number += 1) {
    const selection = { ...route, model: 'echo', effort: null, permissionMode: 'default' };
    const value = { name: `${word()} ${number}`, domain: text(40), instructions: `/slow 0\n${text(600)}`, avatar: '', status: 'active', selection };
    const { id } = await client.call('agents.profile.save', { value } as never);
    const schedule = { kind: 'daily', time: '04:00', timezone: 'UTC' };
    const routine = { agentId: id, name: word(), prompt: text(200), schedule, enabled: false, nextAt: null, lastTurnId: null, lastScheduledAt: null, check: null };
    await client.call('agents.routine.save', { value: routine } as never);
  }
  const mochis = async () => (await client.call('agents.snapshot', {})).sessions.map((session) => session.threadId);
  for (let look = 0; (await client.call('scheduler.get', {})).running.length > 0; look += 1) {
    assert(look < 600, 'the mochis do not end their first words');
    await Bun.sleep(100);
  }
  const all = { plain: [plain], family: [parent, threadId], deleted: [deleted], mochi: await mochis() };
  client.close();
  await core.stop();
  return all;
}

const started = performance.now();
const seconds = (): string => `${((performance.now() - started) / 1000).toFixed(0)} s`;
mkdirSync(folder, { recursive: true });
const made = await first();
console.log(`${seconds()}: the core made one of each`);

const db = new Database(join(folder, 'boite.db'));
db.exec('PRAGMA journal_mode = DELETE; PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF; PRAGMA locking_mode = EXCLUSIVE; PRAGMA cache_size = -400000; PRAGMA temp_store = MEMORY');

/** The columns of a table that are written, not read out of its document. */
const columns = (table: string): string[] =>
  db.query<{ name: string; hidden: number }, []>(`PRAGMA table_xinfo(${table})`).all().filter(({ hidden }) => hidden === 0).map(({ name }) => name);
const rowsOf = (table: string, where: string, ...given: SQLQueryBindings[]): Row[] =>
  db.query<Row, SQLQueryBindings[]>(`SELECT ${columns(table).join(', ')} FROM ${table} WHERE ${where}`).all(...given);
const inserts = new Map<string, (row: Row) => void>();
function insert(table: string, row: Row): void {
  let write = inserts.get(table);
  if (!write) {
    const names = columns(table);
    const statement = db.query(`INSERT INTO ${table} (${names.join(', ')}) VALUES (${names.map(() => '?').join(', ')})`);
    inserts.set(table, write = (given) => { statement.run(...names.map((name) => given[name] ?? null)); });
  }
  write(row);
}

/** All that the journal has of these conversations but what was said in them, which is [made up](say). */
function template(threads: string[]): Rows {
  const rows: Rows = new Map();
  const any = threads.map((id) => `'${id}'`).join(', ');
  for (const table of ['threads', 'trash', 'team', 'workflows', 'letters', 'documents', 'drafts']) {
    if (!db.query('SELECT 1 FROM sqlite_master WHERE name = ?').get(table)) continue;
    const where = {
      threads: `id IN (${any})`, trash: `id IN (${any})`, workflows: `thread IN (${any})`, letters: `reader IN (${any})`,
    }[table] ?? `id GLOB '*/thr_*' AND substr(id, instr(id, '/') + 1) IN (${any})`;
    rows.set(table, rowsOf(table, where));
  }
  return rows;
}

const SPOKEN = rowsOf('turns', 'thread = ? LIMIT 1', made.plain[0]!)[0]!;
const [ASKED, ANSWERED] = rowsOf('messages', 'thread = ? ORDER BY seq LIMIT 2', made.plain[0]!) as [Row, Row];
const CHECKPOINT = rowsOf('checkpoints', 'thread = ? LIMIT 1', made.plain[0]!)[0];
const now = Date.now();
const last = (table: string): number => db.query<{ last: number }, []>(`SELECT coalesce(max(seq), 0) AS last FROM ${table}`).get()!.last;
let [message, part, letter] = [last('messages'), last('parts'), last('letters')];

const compressed = (whole: string): Uint8Array => Bun.zstdCompressSync(whole, { level: 3 });
/** Outputs are compressed once and used again: the ends of the document they are in are compressed apart, and what is
 *  compressed can stand one after the other. */
const outputs = ([[4_000, 40], [16_000, 40], [120_000, 30], [1_000_000, 24]] as const)
  .map(([size, count]) => Array.from({ length: count }, () => compressed(JSON.stringify(text(uneven(size, 0.5))).slice(1, -1))));
/** What does not get smaller: a picture that an agent looked at. */
const pictures = Array.from({ length: 24 }, () => {
  const noise = Uint32Array.from({ length: 225_000 }, () => random() * 2 ** 32);
  return compressed(new Uint8Array(noise.buffer).toBase64());
});
const OUTPUT = '\u0001';
console.log(`${seconds()}: the words and the outputs are there`);

function put(owner: number, index: number, head: object, body: Uint8Array | null = null): void {
  insert('parts', { seq: ++part, message: owner, idx: index, head: JSON.stringify(head), body });
}

const TOOLS = ['Bash', 'Read', 'Edit', 'Grep', 'Write', 'WebFetch'];
function call(owner: number, index: number, at: number): void {
  const name = random() < 0.01 ? 'Task' : pick(TOOLS);
  const input = name === 'Edit'
    ? { file_path: `src/${word()}/${word()}.ts`, old_string: text(uneven(300, 1)), new_string: text(uneven(400, 1)) }
    : name === 'Write' ? { file_path: `src/${word()}.ts`, content: text(Math.min(15_000, uneven(1500, 1))) } : { command: `${word()} --${word()} ${word()}`, description: text(40) };
  const tool = { type: 'tool', toolId: newId('toolu'), name, input, output: '', status: random() < 0.05 ? 'error' : 'done', startedAt: at, finishedAt: at + below(20_000), deed: name === 'Read' ? 'read' : 'other' };
  const size = random();
  if (size < 0.4) return put(owner, index, { ...tool, output: text(uneven(80, 0.5)).slice(0, 250) });
  const isPicture = size > 0.93;
  const kind = size < 0.66 ? 0 : size < 0.82 ? 1 : size < 0.897 ? 2 : 3;
  const documents = isPicture ? { documents: [{ kind: 'image', mimeType: 'image/png', data: OUTPUT }], output: 'one picture' } : { output: OUTPUT };
  const [before, after] = JSON.stringify({ ...tool, ...documents }).split(JSON.stringify(OUTPUT).slice(1, -1)) as [string, string];
  const body = Buffer.concat([compressed(before), pick(isPicture ? pictures : outputs[kind]!), compressed(after)]);
  const light = isPicture
    ? { documents: [{ kind: 'image', mimeType: 'image/png', data: '' }], output: 'one picture', documentsDeferred: true }
    : { output: tool.status === 'error' ? text(900) : '', outputDeferred: true };
  put(owner, index, { ...tool, ...light }, body);
}

function thought(owner: number, index: number, at: number): void {
  const thinking = { type: 'thinking', text: text(uneven(600, 0.8)), startedAt: at, finishedAt: at + 900 };
  if (thinking.text.length < 700) return put(owner, index, thinking);
  put(owner, index, { ...thinking, text: thinking.text.slice(0, 200), title: thinking.text.slice(0, 60), textDeferred: true }, compressed(JSON.stringify(thinking)));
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
    const known = JSON.parse(SPOKEN.data as string);
    const usage = { ...known.usage, inputTokens: below(9000), outputTokens: below(5000), cacheReadTokens: below(400_000), cacheWriteTokens: below(30_000) };
    const data = { ...known, id, threadId: thread, queuedAt: at, startedAt: at + 5, finishedAt: at + 60_000 + below(600_000), usage, execution: { ...known.execution, providerId, model } };
    insert('turns', { ...SPOKEN, id, data: JSON.stringify(data) });
    // The core keeps those of the last 50 (`checkpoints/mod.rs`).
    if (CHECKPOINT && turn <= 50) insert('checkpoints', { ...CHECKPOINT, id, data: JSON.stringify({ ...JSON.parse(CHECKPOINT.data as string), turn: id, thread }) });
    for (const [row, isAnswer] of [[ASKED, false], [ANSWERED, true]] as const) {
      const head = { ...JSON.parse(row.data as string), id: newId('msg'), threadId: thread, turnId: id, createdAt: isAnswer ? at + 2000 : at };
      insert('messages', { ...row, seq: ++message, data: JSON.stringify(head) });
      if (!isAnswer) {
        put(message, 0, { type: 'text', text: text(uneven(160, 1)) });
        continue;
      }
      const parts = Math.max(1, Math.round(uneven(4.4, 0.75)));
      for (let index = 0; index < parts; index += 1) {
        const kind = random();
        if (index === parts - 1 || kind < 0.2) put(message, index, { type: 'text', text: text(uneven(500, 0.9)) });
        else if (kind < 0.35) thought(message, index, at + 2000 + index * 1000);
        else call(message, index, at + 2000 + index * 1000);
      }
    }
  }
}

const ID = /\b(thr|trn|msg|wfr|ltr|let|req)_[0-9a-z]{20}\b/g;
/** Writes the rows of a template under other ids, `ago` before now. Gives the conversations. */
function copy(rows: Rows, projects: string[], ago: number, change: (thread: Record<string, unknown>, at: number) => void, without: string[] = []): string[] {
  const [ids, project] = [new Map<string, string>(), pick(projects)];
  const renamed = (whole: string): string => whole
    .replace(ID, (id, prefix: string) => ids.get(id) ?? ids.set(id, newId(prefix)).get(id)!)
    .replace(/\bprj_[0-9a-z]{20}\b/g, project)
    .replace(/\b1[789]\d{11}\b/g, (at) => String(Number(at) - ago));
  const threads: string[] = [];
  for (const [table, all] of rows) {
    if (without.includes(table)) continue;
    for (const row of all) {
      const next: Row = Object.fromEntries(Object.entries(row).map(([name, value]) => [name, typeof value === 'string' ? renamed(value) : value]));
      if (table === 'threads' || table === 'trash') {
        const thread = JSON.parse(next.data as string);
        thread.title = text(12 + below(40)).replaceAll('\n', ' ');
        change(thread, now - ago);
        next.data = JSON.stringify(thread);
        threads.push(thread.id);
      }
      if (table === 'letters') Object.assign(next, { seq: ++letter, message: null });
      if (typeof next.at === 'number') next.at = now - ago;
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

const jobs: (() => void)[] = [];
for (let number = 0; number < LONG; number += 1) {
  jobs.push(() => say(copy(plain, projects, number * 60_000, () => {}, ['drafts'])[0]!, Math.max(50, Math.round(LONGEST * Math.min(1, scale * 2))), now - number * 60_000));
}
for (const mochi of made.mochi) jobs.push(() => say(mochi, 160, now));
let drafts = DRAFTS;
let workflows = WORKFLOWS;
let children = 0;
for (let listed = LONG; listed < OPEN;) {
  const isFamily = random() < 0.08;
  // The child of one that is open is put away when its parent has read it, or on the list with it.
  listed += isFamily ? 2 : 1;
  children += isFamily ? 1 : 0;
  jobs.push(() => {
    const ago = age(180 * DAY);
    const without = [...(drafts-- > 0 ? [] : ['drafts']), ...(isFamily && workflows-- > 0 ? [] : ['workflows'])];
    const change = (thread: Record<string, unknown>): void => {
      Object.assign(thread, { archived: false, archivedAt: null, doneAt: null, unread: random() < 0.05, pinned: random() < 0.003 });
    };
    for (const id of copy(isFamily ? family : plain, projects, ago, change, without)) say(id, length(), now - ago);
  });
}
for (let number = 0; number < ARCHIVED; number += 1) {
  jobs.push(() => {
    const ago = age(180 * DAY);
    const change = (thread: Record<string, unknown>, at: number): void => { Object.assign(thread, { archived: true, archivedAt: at }); };
    for (const id of copy(plain, projects, ago, change, ['drafts'])) say(id, length(), now - ago);
  });
}
for (let number = 0; number < DELETED; number += 1) {
  // The core forgets one after 30 days: none of them leaves while something is measured.
  jobs.push(() => {
    const ago = Math.round(DAY * (1 + 24 * random()));
    for (const id of copy(deleted, projects, ago, () => {})) say(id, length(), now - ago);
  });
}
// In no order: the rows of one conversation lie between those of others, as they do when many are at work.
const own = jobs.splice(0, LONG + made.mochi.length);
for (let at = jobs.length - 1; at > 0; at -= 1) {
  const other = below(at + 1);
  [jobs[at], jobs[other]] = [jobs[other]!, jobs[at]!];
}
jobs.push(...own);
for (let at = 0; at < jobs.length; at += 250) db.transaction(() => jobs.slice(at, at + 250).forEach((job) => job()))();
db.exec('PRAGMA journal_mode = WAL');
const count = (what: string): number => db.query<{ count: number }, []>(`SELECT count(*) AS count FROM ${what}`).get()!.count;
const written = { conversations: count('threads'), listed: count('threads WHERE NOT archived'), deleted: count('trash'), turns: count('turns'), messages: count('messages'), parts: count('parts') };
db.close();
console.log(`${seconds()}: ${JSON.stringify(written)}, ${children} families, ${(statSync(join(folder, 'boite.db')).size / 1e9).toFixed(1)} GB`);

const core = await startRustCore(binary, folder);
const client = await core.connect();
const listed = await client.call('threads.list', {});
assert.equal(listed.length, written.listed, 'the core lists them all');
assert.equal((await client.call('threads.deleted', {})).length, written.deleted, 'and those in the trash');
// The newest one that shows a call whose output is folded: those the echo agent made have none.
const open = (threadId: string) => client.call('threads.get', { threadId, limit: 60, compactToolParts: true });
let [shown, opened] = [listed[0]!, await open(listed[0]!.id)];
const foldedIn = () => opened.messages.flatMap((one) => one.parts.map((it) => [one.id, it] as const)).find(([, it]) => it.type === 'tool' && it.outputDeferred === true);
for (const next of listed.slice(1, 50)) {
  if (foldedIn()) break;
  [shown, opened] = [next, await open(next.id)];
}
const [messageId, folded] = foldedIn()!;
assert(folded.type === 'tool');
const { output } = await client.call('messages.toolOutput', { threadId: shown.id, messageId, toolId: folded.toolId });
assert(output!.length > 256, 'an output that is folded opens');
const found = await client.call('threads.search', { query: WORDS[0]! });
console.log(`${seconds()}: the core lists ${listed.length}, opens ${shown.id} with ${opened.messages.length} messages from ${opened.messageOffset}, and finds ${JSON.stringify(found).length} bytes for "${WORDS[0]}"`);
client.close();
await core.stop();
process.exit(0);
