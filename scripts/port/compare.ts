/**
 * Holds what a Rust core brought in against the journal it came from: some
 * conversations at random and the longest ones, read as any client reads them.
 *
 *     BOITE_TOKEN=<token> bun scripts/port/compare.ts <old journal.db> <url of the core> [conversations] [seed]
 *
 * The token is in `core.json`, in the data folder of that core. It prints
 * counts, and for each kind of difference how many there are and the ids of the
 * first ones, never a text. Some are no faults, for the importer
 * (`crates/core/src/import/`) means them: a turn that was queued or running
 * there is stopped here and has an end, a message that was being written is
 * complete, and a turn from before `buckets` counts its tokens as they are
 * counted now (`usage`).
 */
import { Database } from 'bun:sqlite';
import { createHash } from 'node:crypto';
import { dirname, join } from 'node:path';

type Fields = Record<string, any>;

const [journal, url, count = '300', seed = String(Date.now() % 1e6)] = process.argv.slice(2);
const token = process.env.BOITE_TOKEN;
if (!journal || !url || !token) throw new Error('BOITE_TOKEN=<token> compare.ts <old journal.db> <url> [conversations] [seed]');
/** How many of the conversations are the longest rather than any. */
const LONGEST = 10;
/** The fields of a part whose bytes are a file here. */
const FILES: Fields = { image: 'data', file: 'data', artifact: 'id' };

const old = new Database(journal, { readonly: true });
const socket = new WebSocket(`${url.replace('http', 'ws')}/rpc`);
const waiting = new Map<number, (frame: Fields) => void>();
socket.onmessage = ({ data }) => {
  const frame = JSON.parse(String(data));
  waiting.get(frame.id)?.(frame);
  waiting.delete(frame.id);
};
await new Promise((open) => (socket.onopen = open));

let asked = 0;
async function call(method: string, params: Fields): Promise<any> {
  const id = ++asked;
  const answer = new Promise<Fields>((resolve) => waiting.set(id, resolve));
  socket.send(JSON.stringify({ jsonrpc: '2.0', id, method, params }));
  const { result, error } = await answer;
  if (error) throw new Error(`${method}: ${error.code}`);
  return result;
}

const seen: Record<string, number> = {};
const see = (what: string, times = 1) => (seen[what] = (seen[what] ?? 0) + times);
const differences = new Map<string, string[]>();
function differs(kind: string, ...ids: unknown[]) {
  differences.set(kind, [...(differences.get(kind) ?? []), ids.join(' ')]);
}

const hash = (bytes: string | Uint8Array) => createHash('sha256').update(bytes).digest('hex');
const sorted = (_: string, value: unknown) =>
  value && typeof value === 'object' && !Array.isArray(value) ? Object.fromEntries(Object.entries(value).sort()) : value;
/** Two values are the same when these are, whatever the order of their fields. */
const text = (value: unknown) => (typeof value === 'string' ? hash(value) : JSON.stringify(value ?? null, sorted));

/** A random number from 0 to 1, the same ones for the same seed. */
let state = Number(seed);
function random(): number {
  state = (state + 0x6d2b79f5) | 0;
  let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
  mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
  return ((mixed ^ (mixed >>> 14)) >>> 0) / 2 ** 32;
}

/** The conversations that come in, but for those of a mochi or a council. */
function chosen(): string[] {
  const all = old
    .query<{ id: string }, []>(
      `SELECT threads.id FROM threads LEFT JOIN projects ON projects.id = project_id
       WHERE removed_at IS NULL AND threads.id NOT IN (SELECT thread_id FROM thread_deletions)
         AND team_id IS NULL AND debate_id IS NULL AND agent_session_id IS NULL AND NOT coalesce(incognito, 0)`,
    )
    .all()
    .map((row) => row.id);
  const length = old.query<{ n: number }, [string]>('SELECT count(*) AS n FROM messages WHERE thread_id = ?');
  const lengths = new Map(all.map((id) => [id, length.get(id)!.n]));
  const longest = [...all].sort((a, b) => lengths.get(b)! - lengths.get(a)!).slice(0, LONGEST);
  const others = all.filter((id) => !longest.includes(id));
  const picked = Array.from({ length: Math.min(Number(count) - LONGEST, others.length) }, () => {
    return others.splice(Math.floor(random() * others.length), 1)[0]!;
  });
  console.log(`${all.length} conversations there, ${longest.length} longest and ${picked.length} at random (seed ${seed})`);
  return [...longest, ...picked];
}

/** A text that begins with a byte order mark keeps it. */
const words = new TextDecoder('utf-8', { ignoreBOM: true });
const blobs = old.query<{ field: string; data: Uint8Array; codec: number }, [string, number]>(
  'SELECT field, data, codec FROM part_blobs WHERE message_id = ? AND part_index = ?',
);

/** The parts of an old message, whole. */
function partsOf(message: Fields): Fields[] {
  return JSON.parse(message.parts).map((part: Fields, index: number) => {
    if (!part.$blob) return part;
    const { $blob, ...whole } = part;
    for (const { field, data, codec } of blobs.all(message.id, index)) {
      if (!$blob.includes(field)) continue;
      const [name, place] = field.split('.');
      const bytes = words.decode(codec === 1 ? Bun.zstdDecompressSync(data) : data);
      // The picture that a tool showed is apart, by its place among the documents.
      if (place) whole[name!][place].data = bytes;
      else whole[field] = bytes;
    }
    return whole;
  });
}

/** A conversation with all that was said in it, page after page. */
async function whole(threadId: string): Promise<Fields> {
  const here = await call('threads.get', { threadId });
  const turns = [here.turns];
  for (let before = here.messagesBefore; before; ) {
    const page = await call('messages.list', { threadId, before });
    here.messages.unshift(...page.messages);
    turns.unshift(page.turns);
    before = page.before;
  }
  const once = new Map(turns.flat().map((turn: Fields) => [turn.id, turn]));
  return { ...here, turns: [...once.values()] };
}

/** The bytes of a file as the core gives them, by their hash. */
async function file(place: Fields, part: Fields): Promise<string> {
  if (part.type === 'artifact') {
    const { url: path } = await call('artifacts.read', { ...place, artifactId: part.id });
    return hash(new Uint8Array(await (await fetch(new URL(path, url))).arrayBuffer()));
  }
  return hash(Buffer.from((await call('messages.attachment', place)).data, 'base64'));
}

async function comparePart(place: Fields, there: Fields, here: Fields) {
  const ids = [place.threadId, place.messageId, place.partIndex];
  if (there.type !== here.type) return differs(`part.kind ${there.type}>${here.type}`, ...ids);
  see(`parts: ${there.type}`);
  if (here.textDeferred) here = { ...here, text: (await call('messages.thinking', place)).text };
  if (here.outputDeferred || here.inputDeferred || here.documentsDeferred) {
    here = (await call('messages.toolPart', { ...place, toolId: here.toolId })).part;
  }
  const bytes = FILES[there.type];
  for (const [name, value] of Object.entries(there)) {
    if (name !== bytes && text(value) !== text(here[name])) differs(`${there.type}.${name}`, ...ids);
  }
  if (!bytes) return;
  const kept = there.type === 'artifact' && Bun.file(join(dirname(journal!), 'artifacts', there.id));
  if (kept && !(await kept.exists())) return see('artifacts without a file there');
  try {
    const own = kept ? await kept.bytes() : Buffer.from(there.data, 'base64');
    if (hash(own) !== (await file(place, here))) differs(`${there.type}.bytes`, ...ids);
  } catch (error) {
    differs(`${there.type}.bytes unread, ${(error as Fields).code ?? (error as Error).message}`, ...ids);
  }
}

/** Every field of a row there is the same here. A state is named, of anything else only its type is told. */
function compareFields(kind: string, there: Fields, here: Fields, ...ids: string[]) {
  for (const [name, value] of Object.entries(there)) {
    if (text(value) === text(here[name])) continue;
    // SQLite writes a cost back with 15 digits.
    if (typeof value === 'number' && Math.abs(value - here[name]) < 1e-9) continue;
    const told = (it: unknown) => (it == null || name === 'status' || name === 'state' ? it : typeof it);
    differs(`${kind}.${name} ${told(value)}>${told(here[name])}`, ...ids);
  }
}

const threadRow = old.query<Fields, [string]>(
  `SELECT title, provider_id AS providerId, model, effort, parent_thread_id AS parentThreadId, session_id AS sessionId,
     archived, pinned, done_at AS doneAt, created_at AS createdAt, updated_at AS updatedAt FROM threads WHERE id = ?`,
);
const turnRows = old.query<Fields, [string]>(
  `SELECT id, status, queued_at AS queuedAt, started_at AS startedAt, finished_at AS finishedAt, error, usage FROM turns
   WHERE thread_id = ?1 AND id IN (SELECT turn_id FROM messages WHERE thread_id = ?1) ORDER BY queued_at, rowid`,
);
const messageRows = old.query<Fields, [string]>(
  `SELECT id, turn_id AS turnId, role, state, created_at AS createdAt, parts FROM messages WHERE thread_id = ? ORDER BY rowid`,
);

async function compare(id: string) {
  let here: Fields;
  try {
    here = await whole(id);
  } catch {
    return differs('conversation that is not here', id);
  }
  see('conversations');
  const row = threadRow.get(id)!;
  compareFields('conversation', { ...row, archived: !!row.archived, pinned: !!row.pinned }, here, id);

  const turns = turnRows.all(id);
  see('turns', turns.length);
  if (text(turns.map((turn) => turn.id)) !== text(here.turns.map((turn: Fields) => turn.id))) differs('turns in another order', id);
  for (const { usage, ...turn } of turns) {
    const other = here.turns.find((other: Fields) => other.id === turn.id);
    if (!other) {
      differs('turn that is not here', id, turn.id);
      continue;
    }
    compareFields('turn', turn, other, id, turn.id);
    const { buckets, ...used } = JSON.parse(usage) ?? {};
    compareFields('usage', used, other.usage ?? {}, id, turn.id);
  }

  const messages = messageRows.all(id);
  see('messages', messages.length);
  if (text(messages.map((message) => message.id)) !== text(here.messages.map((message: Fields) => message.id))) {
    return differs('messages in another order, or not the same', id);
  }
  for (const [index, { parts: _, ...message }] of messages.entries()) {
    const other = here.messages[index];
    compareFields('message', message, other, id, message.id);
    const parts = partsOf(messages[index]!);
    if (parts.length !== other.parts.length) {
      differs('message with other parts', id, message.id);
      continue;
    }
    const place = { threadId: id, messageId: message.id };
    await Promise.all(parts.map((part, partIndex) => comparePart({ ...place, partIndex }, part, other.parts[partIndex])));
  }
}

await call('hello', { token, protocolVersion: 2, client: { name: 'compare', version: '0' } });
const ids = chosen();
await Promise.all(
  Array.from({ length: 16 }, async () => {
    for (let id = ids.shift(); id; id = ids.shift()) await compare(id);
  }),
);
for (const what of Object.keys(seen).sort()) console.log(`${String(seen[what]).padStart(8)}  ${what}`);
console.log(differences.size ? '\ndifferences' : '\nno difference');
for (const [kind, all] of [...differences].sort()) {
  console.log(`${String(all.length).padStart(8)}  ${kind}`);
  for (const ids of all.slice(0, 3)) console.log(`${' '.repeat(12)}${ids}`);
}
process.exit(0);
