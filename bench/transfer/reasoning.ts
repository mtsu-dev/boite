/**
 * How much of a phone's first page of a long thread is the agent's reasoning,
 * for each agent that writes it down. Real sessions are read from the agents'
 * own stores on this machine, written into the journal of a fresh test core
 * as imported threads (`threads.createImported`), then opened by a client the
 * core serves as remote, with the parameters the app sends
 * (`bench/transfer/measure.ts` `openParams`), through the relay that counts
 * bytes. Nothing from the sessions is printed or written: only sums of bytes.
 *
 *   bun bench/transfer/reasoning.ts [--claude <projects dir>] [--codex <sessions dir>] [--opencode <opencode.db>] [--threads 40] [--json out.json]
 *
 * Each source defaults to where the agent keeps it in this user's home
 * (`~/.claude/projects`, `~/.codex/sessions`,
 * `~/.local/share/opencode/opencode.db`); a missing one is skipped. Claude and
 * Codex transcripts go through the importers Boite uses (`imports/claude.ts`,
 * `imports/codex.ts`), kept when they hold at least 20 prompts, newest first.
 * OpenCode keeps its sessions in SQLite, which Boite does not import: each
 * user message there opens a turn and every step until the next one is its
 * answer, its reasoning, text and tool calls in order; a session with at least
 * one answer is kept, the ones with the most parts first, since OpenCode
 * sessions here are long single prompts.
 *
 * For each thread the first page is read as the app asks it without
 * `compactThinking`, then with it when the core has `deferredThinking`, and
 * with it once more held to the messages the first read held: a lighter page
 * holds more messages under the same byte budget. The columns are the sums over the threads: decoded bytes (the JSON the
 * client parses), the bytes of reasoning parts in it, wire bytes (deflated per
 * frame like the core's socket, `wireBytes`), and the median count of messages
 * the page holds.
 */
import { homedir } from 'node:os';
import { existsSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Database } from 'bun:sqlite';
import type { Message, MessagePart, RpcMethods, ThreadId } from '../../packages/contracts/src/index.ts';
import { HELLO_ACCEPTED, INITIAL_MESSAGE_PAGE, INITIAL_PAGE_BYTES, lightPageFlags } from '../../packages/contracts/src/index.ts';
import { connect, type CoreClient } from '../../packages/core/src/client.ts';
import { readTranscript, type TranscriptTurn } from '../../packages/core/src/imports/claude.ts';
import { readRollout } from '../../packages/core/src/imports/codex.ts';
import { startTestCore } from '../../packages/core/test/harness.ts';
import { startWire } from '../lib/wire.ts';
import { wireBytes } from './measure.ts';

const option = (name: string, fallback: string): string => {
  const at = process.argv.indexOf(`--${name}`);
  return at < 0 ? fallback : (process.argv[at + 1] ?? fallback);
};
const HOME = homedir();
const SOURCES = {
  claude: option('claude', join(HOME, '.claude', 'projects')),
  codex: option('codex', join(HOME, '.codex', 'sessions')),
  opencode: option('opencode', join(HOME, '.local', 'share', 'opencode', 'opencode.db')),
};
const THREADS = Number(option('threads', '40'));
const JSON_OUT = option('json', '');
/** A long thread: at least this many prompts. */
const MIN_TURNS = 20;
const PHONE = { headers: { host: 'phone.transfer.test' }, client: { name: 'bench' as const, version: 'reasoning' }, accepts: [...HELLO_ACCEPTED], timeoutMs: 60_000 };

type Agent = keyof typeof SOURCES;
type Turns = TranscriptTurn[];

function jsonl(dir: string): string[] {
  if (!existsSync(dir)) return [];
  const out: string[] = [];
  const walk = (at: string): void => {
    for (const entry of readdirSync(at, { withFileTypes: true })) {
      const path = join(at, entry.name);
      if (entry.isDirectory()) walk(path);
      else if (entry.name.endsWith('.jsonl')) out.push(path);
    }
  };
  walk(dir);
  return out;
}

/** The newest files of at least `minBytes`: a long session is a large one. */
function newest(files: string[], minBytes: number): string[] {
  return files.map((file) => ({ file, stat: statSync(file) })).filter(({ stat }) => stat.size >= minBytes)
    .sort((a, b) => b.stat.mtimeMs - a.stat.mtimeMs).map(({ file }) => file);
}

async function* claudeThreads(): AsyncGenerator<Turns> {
  for (const file of newest(jsonl(SOURCES.claude), 1 << 20)) {
    const { turns } = await readTranscript(file).catch(() => ({ turns: [] as Turns }));
    if (turns.length >= MIN_TURNS) yield turns;
  }
}

async function* codexThreads(): AsyncGenerator<Turns> {
  for (const file of newest(jsonl(SOURCES.codex), 256 << 10)) {
    const rollout = await readRollout(file).catch(() => null);
    if (rollout !== null && 'turns' in rollout && rollout.turns.length >= MIN_TURNS) yield rollout.turns;
  }
}

/** OpenCode's parts as Boite's: `reasoning` is a thinking part, a tool keeps its input, output and outcome. */
function openCodePart(data: Record<string, unknown>): MessagePart | null {
  const state = (data['state'] ?? {}) as Record<string, unknown>;
  if (data['type'] === 'reasoning' && typeof data['text'] === 'string' && data['text'] !== '') return { type: 'thinking', text: data['text'] };
  if (data['type'] === 'text' && typeof data['text'] === 'string' && data['text'] !== '') return { type: 'text', text: data['text'] };
  if (data['type'] !== 'tool') return null;
  return {
    type: 'tool', toolId: String(data['callID'] ?? data['id']), name: String(data['tool']), input: state['input'] ?? {},
    output: typeof state['output'] === 'string' ? state['output'] : null, status: state['status'] === 'error' ? 'error' : 'done',
  };
}

async function* openCodeThreads(): AsyncGenerator<Turns> {
  if (!existsSync(SOURCES.opencode)) return;
  const db = new Database(SOURCES.opencode, { readonly: true });
  try {
    const sessions = db.query('SELECT session_id AS id FROM part GROUP BY session_id ORDER BY count(*) DESC').all() as { id: string }[];
    const messages = db.query("SELECT id, json_extract(data, '$.role') AS role, time_created AS at FROM message WHERE session_id = ? ORDER BY time_created, id");
    const parts = db.query('SELECT data FROM part WHERE message_id = ? ORDER BY time_created, id');
    for (const session of sessions) {
      const turns: Turns = [];
      for (const message of messages.all(session.id) as { id: string; role: string; at: number }[]) {
        const own = (parts.all(message.id) as { data: string }[]).map((row) => JSON.parse(row.data) as Record<string, unknown>);
        if (message.role === 'user') {
          const prompt = own.filter((part) => part['type'] === 'text').map((part) => String(part['text'] ?? '')).join('\n');
          turns.push({ prompt, images: [], promptAt: message.at, parts: [], answerAt: null, lastAt: message.at });
          continue;
        }
        const turn = turns.at(-1);
        if (turn === undefined) continue;
        for (const part of own) {
          const converted = openCodePart(part);
          if (converted !== null) turn.parts.push(converted);
        }
        turn.answerAt ??= message.at;
        turn.lastAt = message.at;
      }
      if (turns.some((turn) => turn.parts.length > 0)) yield turns;
    }
  } finally {
    db.close();
  }
}

const READERS: Record<Agent, () => AsyncGenerator<Turns>> = { claude: claudeThreads, codex: codexThreads, opencode: openCodeThreads };

interface Page { decoded: number; reasoning: number; wire: number; messages: number }
interface Row { agent: Agent; threads: number; light: Page; deferred: Page | null; same: Page | null; medianMessages: [number, number | null] }

const bytesOf = (value: unknown): number => Buffer.byteLength(JSON.stringify(value));

function reasoningBytes(messages: Message[]): number {
  let sum = 0;
  for (const message of messages) for (const part of message.parts) if (part.type === 'thinking') sum += bytesOf(part);
  return sum;
}

/** The app's first page, without `compactThinking` unless `deferThinking`; `limit` holds it to the messages another page held. */
async function openPage(phone: CoreClient, frames: string[], threadId: ThreadId, deferThinking: boolean, limit = INITIAL_MESSAGE_PAGE): Promise<Page> {
  frames.length = 0;
  const { compactThinking: _deferred, ...flags } = lightPageFlags(phone.core.features);
  const params = {
    threadId, limit, maxBytes: INITIAL_PAGE_BYTES, ...flags,
    ...(deferThinking ? { compactThinking: true } : {}),
  } as RpcMethods['threads.get']['params'];
  const thread = await phone.call('threads.get', params);
  const answer = frames.find((frame) => frame.includes('"result"')) ?? '';
  return { decoded: Buffer.byteLength(answer), reasoning: reasoningBytes(thread.messages), wire: wireBytes(answer), messages: thread.messages.length };
}

const median = (values: number[]): number => [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)] ?? 0;
const add = (a: Page, b: Page): Page => ({ decoded: a.decoded + b.decoded, reasoning: a.reasoning + b.reasoning, wire: a.wire + b.wire, messages: a.messages + b.messages });
const ZERO: Page = { decoded: 0, reasoning: 0, wire: 0, messages: 0 };

async function measure(agent: Agent): Promise<Row | null> {
  const harness = await startTestCore({ loadSampling: false });
  const relay = startWire(harness.server.port);
  const frames: string[] = [];
  const clients: CoreClient[] = [];
  try {
    const owner = await harness.connect();
    clients.push(owner);
    const project = await owner.call('projects.add', { path: harness.dataDir, name: 'reasoning' });
    const account = (await owner.call('accounts.list', {})).find((entry) => entry.providerId === 'echo');
    if (account === undefined) throw new Error('the test core has no echo account');
    const ids: ThreadId[] = [];
    for await (const turns of READERS[agent]()) {
      const summary = harness.core.threads.createImported(
        { projectId: project.id, providerId: 'echo', accountId: account.id, title: `${agent} ${ids.length}` },
        { sessionId: `bench-${agent}-${ids.length}`, model: null, titleSource: 'prompt', turns },
      );
      ids.push(summary.id);
      if (ids.length >= THREADS) break;
    }
    if (ids.length === 0) return null;
    const phone = await connect(relay.url, harness.token, { ...PHONE, onFrame: (raw) => frames.push(raw) });
    clients.push(phone);
    const deferring = phone.core.features?.deferredThinking === true;
    let light = ZERO, deferred: Page | null = deferring ? ZERO : null, same: Page | null = deferring ? ZERO : null;
    const counts: number[] = [], deferredCounts: number[] = [];
    for (const id of ids) {
      const page = await openPage(phone, frames, id, false);
      light = add(light, page);
      counts.push(page.messages);
      if (deferred !== null) {
        const smaller = await openPage(phone, frames, id, true);
        deferred = add(deferred, smaller);
        deferredCounts.push(smaller.messages);
        same = add(same!, await openPage(phone, frames, id, true, page.messages));
      }
    }
    return { agent, threads: ids.length, light, deferred, same, medianMessages: [median(counts), deferred === null ? null : median(deferredCounts)] };
  } finally {
    for (const client of clients) client.close();
    relay.stop();
    await harness.stop();
  }
}

const percent = (part: number, whole: number): string => whole === 0 ? '-' : `${(part / whole * 100).toFixed(1)} %`;
const rows: Row[] = [];
for (const agent of Object.keys(SOURCES) as Agent[]) {
  const row = await measure(agent);
  if (row === null) { console.log(`${agent}: no long session found, skipped`); continue; }
  rows.push(row);
  const { light, deferred } = row;
  console.log(`${agent}: ${row.threads} threads, first page ${light.decoded} B decoded, ${light.wire} B on the wire, reasoning ${light.reasoning} B (${percent(light.reasoning, light.decoded)}), median ${row.medianMessages[0]} messages`);
  if (deferred !== null) {
    console.log(`${agent} deferred: ${deferred.decoded} B decoded (${percent(deferred.decoded - light.decoded, light.decoded)}), ${deferred.wire} B on the wire (${percent(deferred.wire - light.wire, light.wire)}), reasoning ${deferred.reasoning} B, median ${row.medianMessages[1]} messages`);
    const same = row.same!;
    console.log(`${agent} deferred, same messages: ${same.decoded} B decoded (${percent(same.decoded - light.decoded, light.decoded)}), ${same.wire} B on the wire (${percent(same.wire - light.wire, light.wire)}), reasoning ${same.reasoning} B`);
  }
}
if (JSON_OUT) writeFileSync(JSON_OUT, `${JSON.stringify(rows, null, 2)}\n`);
process.exit(0);
