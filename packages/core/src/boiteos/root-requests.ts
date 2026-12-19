import { existsSync } from 'node:fs';
import { connect, type Socket } from 'node:net';
import { StringDecoder } from 'node:string_decoder';
import { ROOT_COMMAND_TOOL, type Message, type MessageId, type MessagePart, type RequestId, type ThreadId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf } from '../errors.ts';
import { newId } from '../ids.ts';

/**
 * BoiteOS's `os root`: an agent in a thread asks osd to run one command as
 * root, and osd holds it until the owner answers here. This core watches the
 * agents socket (`{"op":"root","root":{"do":"watch"}}`), draws each held
 * request as a permission card in the Boite thread whose agent asked (osd reads
 * it from the agent session it started, never from the sandbox), and sends the
 * owner's answer back. Nothing is remembered: each command asks again, and no
 * permission mode answers for the owner (`threads/cards.ts`).
 *
 * A request osd stops holding (expired, its caller gone) closes its card. A
 * lost connection closes every open card; osd sends the requests it still
 * holds again on the next one.
 */

const DEFAULT_SOCKET = '/run/boiteos/agents.sock';
/** Installed with BoiteOS: a box whose socket is missing for a moment (osd restarting) is still watched. */
const BOITEOS_SHIM = '/usr/lib/boiteos/agents/shim';
const LINE_MAX = 64 * 1024;
/** Mutable so a test can shorten them. */
export const ROOT_WATCH_TIMING = { retryMs: 1_000, retryMaxMs: 30_000, unsupportedMs: 10 * 60_000 };

/** The socket, read at each connection so a test points the core at its own. */
export function rootSocketPath(): string { return process.env.BOITEOS_AGENTS_SOCKET || DEFAULT_SOCKET; }

/** One request osd holds, as it sends it. */
export interface RootAsk {
  id: string;
  boite_thread: string;
  thread: string;
  argv: string[];
  cwd: string;
  timeout_secs: number;
  at: number;
}

interface OpenCard {
  requestId: RequestId;
  threadId: ThreadId;
  messageId: MessageId;
  part: Extract<MessagePart, { type: 'permission' }>;
}

const OSD_ID = /^r\d{1,20}$/;
const SAFE_WORD = /^[\w@%+=:,./-]+$/;

/** The argv as a shell line a person reads: words quoted only where they need it. */
export function shellLine(argv: string[]): string {
  return argv.map(word => word !== '' && SAFE_WORD.test(word) ? word : `'${word.replace(/'/g, `'\\''`)}'`).join(' ');
}

/** A well-formed ask line's request, or null. */
export function rootAskOf(value: unknown): RootAsk | null {
  const ask = record(record(value)?.ask);
  if (ask === null) return null;
  const { id, boite_thread, thread, argv, cwd, timeout_secs, at } = ask;
  if (typeof id !== 'string' || !OSD_ID.test(id)) return null;
  if (typeof boite_thread !== 'string' || boite_thread === '' || typeof thread !== 'string' || typeof cwd !== 'string') return null;
  if (!Array.isArray(argv) || argv.length === 0 || !argv.every(word => typeof word === 'string')) return null;
  if (typeof timeout_secs !== 'number' || typeof at !== 'number') return null;
  return { id, boite_thread, thread, argv: argv as string[], cwd, timeout_secs, at };
}

function record(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : null;
}

export class RootRequests {
  readonly #core: Core;
  /** By osd's request id. */
  readonly #open = new Map<string, OpenCard>();
  #socket: Socket | null = null;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #retryMs = ROOT_WATCH_TIMING.retryMs;
  #closed = true;

  constructor(core: Core) {
    this.#core = core;
  }

  /** Watches on BoiteOS only, from the core's start until its close. */
  start(): void {
    // `BOITE_ROOT_REQUESTS=0`: tests, which never watch the machine they run on.
    if (!this.#closed || process.platform !== 'linux' || process.env.BOITE_ROOT_REQUESTS === '0') return;
    if (!existsSync(rootSocketPath()) && !existsSync(BOITEOS_SHIM)) return;
    this.#closed = false;
    this.#connect();
  }

  close(): void {
    if (this.#closed) return;
    this.#closed = true;
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
    this.#socket?.destroy();
    this.#socket = null;
    this.#dropAll('Boite closed before an answer');
  }

  /** How many cards wait on the owner, for tests. */
  get open(): number { return this.#open.size; }

  #connect(): void {
    if (this.#closed) return;
    const socket = connect(rootSocketPath());
    this.#socket = socket;
    const decoder = new StringDecoder('utf8');
    let buffer = '';
    let first = true;
    socket.on('connect', () => socket.write(`${JSON.stringify({ op: 'root', root: { do: 'watch' } })}\n`));
    socket.on('data', chunk => {
      buffer += decoder.write(chunk);
      for (let end = buffer.indexOf('\n'); end >= 0; end = buffer.indexOf('\n')) {
        const line = buffer.slice(0, end).trim();
        buffer = buffer.slice(end + 1);
        if (line === '') continue;
        let value: unknown;
        try { value = JSON.parse(line); } catch { socket.destroy(); return; }
        if (first) {
          first = false;
          if (record(value)?.watching === undefined) {
            // An osd from before `os root` refuses the op: look again much later, after an update.
            this.#core.logs.info('BoiteOS does not offer root requests here', { source: 'boiteos', event: 'root.unsupported', data: { answer: line.slice(0, 200) } });
            this.#retryMs = ROOT_WATCH_TIMING.unsupportedMs;
            socket.destroy();
            return;
          }
          this.#retryMs = ROOT_WATCH_TIMING.retryMs;
          this.#core.logs.info('Watching BoiteOS root requests', { source: 'boiteos', event: 'root.watching' });
        }
        this.#line(value);
      }
      if (buffer.length > LINE_MAX) socket.destroy();
    });
    socket.on('error', () => undefined);
    socket.on('close', () => {
      if (this.#socket !== socket) return;
      this.#socket = null;
      this.#dropAll('BoiteOS stopped answering');
      if (this.#closed) return;
      const wait = this.#retryMs;
      this.#retryMs = Math.min(this.#retryMs * 2, Math.max(ROOT_WATCH_TIMING.retryMaxMs, wait));
      this.#timer = setTimeout(() => { this.#timer = null; this.#connect(); }, wait);
    });
  }

  #line(value: unknown): void {
    const fields = record(value);
    if (fields === null) return;
    if ('ask' in fields) {
      const ask = rootAskOf(value);
      if (ask === null) this.#core.logs.warn('BoiteOS sent a root request this core cannot read', { source: 'boiteos', event: 'root.bad-ask' });
      else this.#ask(ask);
      return;
    }
    const settled = record(fields.settled);
    if (settled !== null && typeof settled.id === 'string') {
      const card = this.#open.get(settled.id);
      if (card === undefined) return;
      this.#open.delete(settled.id);
      const why = settled.outcome === 'expired' ? 'BoiteOS stopped waiting for an answer'
        : settled.outcome === 'left' ? 'the agent stopped waiting for it'
          : 'it was answered elsewhere';
      this.#core.threads.cards.clearPermission(card.requestId, why);
      return;
    }
    if (typeof fields.error === 'string') this.#core.logs.warn(`BoiteOS refused a root answer: ${fields.error}`, { source: 'boiteos', event: 'root.refused' });
  }

  #answer(id: string, allow: boolean): void {
    const socket = this.#socket;
    if (socket === null || socket.destroyed) return;
    socket.write(`${JSON.stringify({ answer: { id, allow } })}\n`);
  }

  #ask(ask: RootAsk): void {
    // osd sends what it holds again on a new connection, or after its watcher fell behind.
    if (this.#open.has(ask.id)) return;
    const refuse = (why: string) => {
      this.#core.logs.info(`Root request ${ask.id} refused: ${why}`, { source: 'boiteos', event: 'root.refused', data: { thread: ask.boite_thread } });
      this.#answer(ask.id, false);
    };
    const thread = this.#core.journal.getThread(ask.boite_thread);
    if (thread === null || thread.archived) return refuse('its Boite thread is gone or archived');
    try { this.#core.threads.machineMoves.assertWritable(thread.id); } catch (error) { return refuse(messageOf(error)); }
    const turn = this.#core.journal.runningTurn(thread.id) ?? this.#core.journal.lastTurn(thread.id);
    if (turn === null) return refuse('its Boite thread has no turn to ask in');
    const command = shellLine(ask.argv);
    const input = { command, argv: ask.argv, cwd: ask.cwd, timeout_secs: ask.timeout_secs, sandbox: ask.thread };
    const description = `As root on this machine, from ${ask.cwd}, for at most ${ask.timeout_secs} s. It runs once, only if you allow it.`;
    const ticket = this.#core.threads.cards.requestPermission(thread, turn, ROOT_COMMAND_TOOL, input, description);
    if (!this.#core.threads.cards.listPermissions(thread.id).some(request => request.id === ticket.requestId)) {
      // Denied without a card (a council member, a pass run apart, a conversation that runs no tool).
      void ticket.then(() => this.#answer(ask.id, false));
      return;
    }
    const part: Extract<MessagePart, { type: 'permission' }> = { type: 'permission', requestId: ticket.requestId, toolName: ROOT_COMMAND_TOOL, decision: null };
    const message: Message = { id: newId('msg_'), threadId: thread.id, turnId: turn.id, role: 'assistant', parts: [part], state: 'complete', createdAt: Date.now() };
    this.#core.journal.append({ type: 'message.started', threadId: thread.id, version: 1, payload: message }, () => this.#core.journal.putMessage(message));
    this.#core.bus.emit('message.started', message);
    this.#core.bus.emit('message.completed', { threadId: thread.id, messageId: message.id, state: 'complete' });
    this.#open.set(ask.id, { requestId: ticket.requestId, threadId: thread.id, messageId: message.id, part });
    this.#core.logs.info(`Root request ${ask.id} waits for the owner`, { source: 'boiteos', event: 'root.asked', threadId: thread.id, requestId: ticket.requestId });
    void ticket.then(decision => {
      this.#fold(thread.id, message.id, part, decision);
      // Still open: the owner answered (a closed card was settled by osd or by a lost connection).
      if (this.#open.get(ask.id)?.requestId !== ticket.requestId) return;
      this.#open.delete(ask.id);
      this.#answer(ask.id, decision === 'allow');
    });
  }

  /** The decision, written into the card's part where it was drawn. */
  #fold(threadId: ThreadId, messageId: MessageId, drawn: OpenCard['part'], decision: 'allow' | 'deny'): void {
    const part = this.#core.threads.cards.settledPart({ ...drawn, decision });
    this.#core.journal.append(
      { type: 'message.part', threadId, version: 1, payload: { messageId, partIndex: 0, part } },
      () => this.#core.journal.setMessagePart(messageId, 0, part),
    );
    this.#core.bus.emit('message.part', { threadId, messageId, partIndex: 0, part });
  }

  #dropAll(why: string): void {
    const open = [...this.#open.values()];
    this.#open.clear();
    for (const card of open) this.#core.threads.cards.clearPermission(card.requestId, why);
  }
}
