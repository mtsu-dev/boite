import { MESSAGE_PAGE, MESSAGE_PAGE_MAX, type RpcParams } from '@boite/contracts';
import type { SQLQueryBindings } from 'bun:sqlite';
import type { Core } from '../core.ts';
import { heldResume } from '../threads/snapshot.ts';
import type { ServerConnection } from './connection.ts';

/** A request that held the event loop this long waited on the disk, not on its own work. */
const SLOW_MS = 250;

type Read = [sql: string, ...params: SQLQueryBindings[]];

/** Reads the messages `rows` picks, their turns and what sits beside them, down to the last page of each. */
const messages = (rows: string, blob = 'b.chars'): string => `SELECT total(unicode(m.parts)), max(m.created_at),
    total((SELECT total(${blob}) FROM part_blobs b WHERE b.message_id = m.id)), total((SELECT unicode(t.usage) FROM turns t WHERE t.id = m.turn_id))
  FROM messages m WHERE m.rowid IN (SELECT rowid FROM messages WHERE thread_id = ?1 ${rows})`;
const AT = '(SELECT rowid FROM messages WHERE id = ?2 AND thread_id = ?1)';
const NEWEST = messages('ORDER BY rowid DESC LIMIT ?2');
const BEFORE = messages(`AND rowid < ${AT} ORDER BY rowid DESC LIMIT ?3`);
const FROM = messages(`AND rowid >= ${AT} ORDER BY rowid LIMIT ?3`);
const POSITION = messages('ORDER BY rowid LIMIT ?3 OFFSET ?2');
const COPIED = messages(`AND rowid <= ${AT}`, 'unicode(b.data)');
const WHOLE = messages('', 'unicode(b.data)');
/** What `threadStats` has not counted yet, and the prompts it reads each time. */
const COUNTED = messages(`AND (role = 'user' OR NOT EXISTS (SELECT 1 FROM message_compactions c WHERE c.message_id = messages.id))`);
/** The messages `nativeAgents` parses. */
const AGENTS = messages('AND id IN (SELECT message_id FROM native_agent_messages WHERE thread_id = ?1)');

/** The answers whose tool calls say what a thread changed (`agent-changes.ts`). */
const ANSWERS = messages("AND role = 'assistant'");

/** One row past the page: the one that says whether more remain. */
const rowsOf = (limit: unknown): number =>
  (typeof limit === 'number' && Number.isFinite(limit) ? Math.min(Math.max(1, Math.trunc(limit)), MESSAGE_PAGE_MAX) : MESSAGE_PAGE) + 1;

/** What each request reads of a conversation. Their parameters are not checked yet: a wrong one reads nothing. */
const READS: Record<string, (core: Core, threadId: string, params: never) => Read[]> = {
  'threads.get': (core, id, { after, around, limit, ...options }: RpcParams<'threads.get'>) => {
    if (after === undefined) return around === undefined ? [[NEWEST, id, rowsOf(limit)]] : [[BEFORE, id, around, rowsOf(limit)], [FROM, id, around, rowsOf(limit)]];
    // Nothing changed since the page the client holds: the answer reads no message.
    if (heldResume(core, id, after, { ...options, limit }) !== undefined) return [];
    const prefix = typeof options.sync === 'object' ? options.sync?.prefix?.count : undefined;
    return [[FROM, id, after, rowsOf(limit)], ...(prefix ? [[BEFORE, id, after, rowsOf(prefix)] as Read] : [])];
  },
  'messages.list': (_core, id, { before, after, from, limit }: RpcParams<'messages.list'>) =>
    before !== undefined ? [[BEFORE, id, before, rowsOf(limit)]] : after !== undefined ? [[FROM, id, after, rowsOf(limit) + 1]]
      : from !== undefined ? [[POSITION, id, from, rowsOf(limit)]] : [],
  'threads.stats': (_core, id) => [[COUNTED, id]],
  'delegation.get': (_core, id) => [[AGENTS, id]],
  'files.changes': (_core, id) => [[ANSWERS, id]],
  'files.changeDiff': (_core, id) => [[ANSWERS, id]],
  'threads.fork': (_core, id, { messageId }: RpcParams<'threads.fork'>) => [[COPIED, id, messageId]],
  'threads.rewind': (_core, id) => [[WHOLE, id]],
};
/** Those that change something: a client that left still gets them done. */
const WRITES = new Set(['threads.fork', 'threads.rewind']);

/**
 * Keeps the reads of a conversation off the event loop on a machine whose disk
 * is slow. The handlers stay synchronous, since a snapshot leaves in the tick
 * it is read in, with the text still in memory: a Worker reads the same rows
 * first (`journal/read-ahead.ts`), and the handler finds their pages in the
 * system's cache. A machine that never held a request for `slowMs` skips all
 * of it, and its requests wait for no Worker.
 */
export class ColdReads {
  #slow = false;
  /** The wait each connection's next frame comes after. */
  readonly #waits = new WeakMap<ServerConnection, Promise<unknown>>();

  constructor(private readonly core: Core, private readonly slowMs = SLOW_MS) {}

  /** `method` held the event loop for `ms`. */
  held(method: string, ms: number): void {
    if (ms >= this.slowMs && method in READS) this.#slow = true;
  }

  /**
   * What a frame waits for before it runs: its own pages and the frames sent
   * before it on `connection`, which run first as they always did. Null when it
   * runs now; false once the client that would have read the answer left.
   */
  before(connection: ServerConnection, method: string, params: unknown, signal?: AbortSignal): Promise<boolean> | null {
    const reads = this.#slow ? this.#reads(method, params) : [];
    const earlier = this.#waits.get(connection);
    if (reads.length === 0 && earlier === undefined) return null;
    const ready = Promise.all([earlier, ...reads.map(read => this.core.journal.pages.rows(...read))]);
    this.#waits.set(connection, ready);
    const left = new Promise<void>(resolve => signal?.addEventListener('abort', () => resolve(), { once: true }));
    return Promise.race([ready, left]).then(() => {
      if (this.#waits.get(connection) === ready) this.#waits.delete(connection);
      return !(signal?.aborted === true && reads.length > 0 && !WRITES.has(method));
    });
  }

  #reads(method: string, params: unknown): Read[] {
    const threadId = (params as { threadId?: unknown } | null | undefined)?.threadId;
    if (!Object.hasOwn(READS, method) || typeof threadId !== 'string' || !this.core.journal.pages.available) return [];
    return READS[method]!(this.core, threadId, params as never).filter(read => read.every(value => typeof value === 'string' || Number.isSafeInteger(value)));
  }
}
