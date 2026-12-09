import type { Database } from 'bun:sqlite';
import type { MessageId, ThreadId, ThreadSummary, ThreadUnrewind } from '@boite/contracts';
import { threadActive } from '@boite/contracts';
import type { Core } from '../core.ts';
import { refused } from '../errors.ts';
import type { ThreadStore } from '../threads.ts';
import type { RestoredFiles } from './code-checkpoints.ts';
import { MOVE_NOTE_PREFIX } from './move.ts';
import { withLoad } from './records.ts';

type Row = Record<string, unknown>;
/**
 * The tables a cut deletes rows of by message, in the order they go back:
 * before the messages, whose search index reads `streaming_parts` as each row
 * goes in.
 */
const BY_MESSAGE = ['part_blobs', 'streaming_parts', 'media_previews', 'media_displays', 'native_agent_messages'] as const;
/** Threads whose last `/undo` the core holds at once; an older one loses its way back. */
const HELD_THREADS = 16;

/** What a cut leaves of the thread's session and folder, which a put back needs unchanged. */
type CutState = Pick<ThreadSummary, 'sessionId' | 'sessionGeneration' | 'cwd' | 'providerId' | 'accountId'>;

/** What one kept rewind removed, as the database held it, and what it changed beside the messages. */
interface Held {
  messageId: MessageId;
  messageIds: string[];
  turnIds: string[];
  /** Rows by table, oldest message first; `messages` comes after the tables of `BY_MESSAGE`. */
  rows: { table: string; rows: Row[] }[];
  /** The thread before the cut: its session, context and status come back. */
  before: ThreadSummary;
  cut: CutState;
  /** The last message the cut left, or null when it left none. */
  lastKept: string | null;
  /** The move note setting before the cut; undefined when there was none. */
  moveNote: unknown;
  files: RestoredFiles | null;
}

function cutState(thread: ThreadSummary): CutState {
  return { sessionId: thread.sessionId, sessionGeneration: thread.sessionGeneration, cwd: thread.cwd, providerId: thread.providerId, accountId: thread.accountId };
}

function sameCut(a: CutState, b: CutState): boolean {
  return a.sessionId === b.sessionId && (a.sessionGeneration ?? 0) === (b.sessionGeneration ?? 0) && a.cwd === b.cwd && a.providerId === b.providerId && a.accountId === b.accountId;
}

function insertRows(db: Database, table: string, rows: Row[], replace = false): void {
  for (const row of rows) {
    const columns = Object.keys(row);
    const values = columns.map(column => row[column]) as never[];
    db.query(`INSERT ${replace ? 'OR REPLACE ' : ''}INTO ${table} (${columns.join(', ')}) VALUES (${columns.map(() => '?').join(', ')})`).run(...values);
  }
}

/**
 * The composer's `/undo` taken back (`threads.unrewind`). A rewind with
 * `keep` copies the rows its cut deletes, the thread as it stood and the files
 * it restored; putting them back inserts the same rows at the end of the
 * thread, gives the agent its session again and writes the files as the
 * removed turns left them. Held in memory, one per thread, until the thread's
 * next turn, its next rewind or a restart of the core.
 */
export class RewindHolds {
  readonly #core: Core;
  readonly #threads: ThreadStore;
  readonly #held = new Map<ThreadId, Held>();

  constructor(core: Core, threads: ThreadStore) {
    this.#core = core;
    this.#threads = threads;
    // A new turn is the next send: what the undo removed no longer follows the thread's last message.
    core.journal.onTurnWritten(turn => {
      const held = this.#held.get(turn.threadId);
      if (held && !held.turnIds.includes(turn.id)) this.#held.delete(turn.threadId);
    });
  }

  has(threadId: ThreadId): boolean { return this.#held.has(threadId); }

  forget(threadId: ThreadId): void { this.#held.delete(threadId); }

  /**
   * Inside the cut's transaction, before its delete: the rows from `fromRowid`
   * on, held once the transaction commits. `next` is the thread the cut writes.
   */
  capture(db: Database, input: { threadId: ThreadId; messageId: MessageId; fromRowid: number; removed: { messageIds: string[]; turnIds: string[] }; before: ThreadSummary; next: ThreadSummary; lastKept: string | null; files: RestoredFiles | null }): void {
    const { threadId, fromRowid, removed } = input;
    const removedIds = 'SELECT id FROM messages WHERE thread_id = ? AND rowid >= ?';
    const rows: Held['rows'] = BY_MESSAGE.map(table => ({ table, rows: db.query(`SELECT * FROM ${table} WHERE message_id IN (${removedIds})`).all(threadId, fromRowid) as Row[] }));
    rows.push({ table: 'messages', rows: db.query('SELECT * FROM messages WHERE thread_id = ? AND rowid >= ? ORDER BY rowid').all(threadId, fromRowid) as Row[] });
    rows.push({ table: 'turn_requests', rows: db.query('SELECT * FROM turn_requests WHERE thread_id = ? AND (turn_id IN (SELECT value FROM json_each(?)) OR message_id IN (SELECT value FROM json_each(?)))')
      .all(threadId, JSON.stringify(removed.turnIds), JSON.stringify(removed.messageIds)) as Row[] });
    const held: Held = {
      messageId: input.messageId, messageIds: removed.messageIds, turnIds: removed.turnIds, rows,
      before: input.before, cut: cutState(input.next), lastKept: input.lastKept,
      moveNote: this.#core.journal.getSetting(`${MOVE_NOTE_PREFIX}${threadId}`), files: input.files,
    };
    this.#core.bus.whenCommitted(() => {
      this.#held.delete(threadId);
      this.#held.set(threadId, held);
      for (const old of this.#held.keys()) {
        if (this.#held.size <= HELD_THREADS) break;
        this.#held.delete(old);
      }
    });
  }

  /** Put back what the thread's last kept rewind removed, when it removed `messageId` and nothing changed since. */
  async putBack(threadId: ThreadId, messageId: MessageId): Promise<ThreadUnrewind> {
    const held = this.#held.get(threadId);
    if (!held || held.messageId !== messageId) {
      throw refused('nothing to put back: the conversation sent another message, or the core restarted, since this undo', {
        threadId, field: 'messageId', messageId, expected: 'the message the last /undo of this conversation removed',
      });
    }
    this.#check(threadId, held);
    const thread = this.#threads.require(threadId);
    return this.#threads.codeCheckpoints.putBack(thread, held.files ?? { root: '', changes: [] }, () => {
      this.#check(threadId, held);
      const current = this.#threads.require(threadId);
      const { before } = held;
      const next: ThreadSummary = {
        ...current,
        sessionId: before.sessionId,
        sessionResumeAt: before.sessionResumeAt,
        // As a cut: nothing the session the undo left reports late lands on this one.
        sessionGeneration: (current.sessionGeneration ?? 0) + 1,
        context: before.context,
        promptCache: before.promptCache,
        status: threadActive(before.status) ? 'idle' : before.status,
        updatedAt: Date.now(),
      };
      this.#threads.releaseAgent(threadId);
      this.#core.bus.afterCommit(() => this.#core.journal.append(
        { type: 'thread.unrewound', threadId, version: 1, payload: { messageId, restoredMessageIds: held.messageIds, sessionId: next.sessionId, cutSessionId: current.sessionId } },
        db => {
          for (const { table, rows } of held.rows) {
            if (table === 'turn_requests') {
              db.query('DELETE FROM turn_requests WHERE thread_id = ? AND (turn_id IN (SELECT value FROM json_each(?)) OR message_id IN (SELECT value FROM json_each(?)))')
                .run(threadId, JSON.stringify(held.turnIds), JSON.stringify(held.messageIds));
            }
            insertRows(db, table, rows, table === 'turn_requests');
          }
          this.#core.journal.putThread(next);
          const note = `${MOVE_NOTE_PREFIX}${threadId}`;
          if (held.moveNote === undefined) this.#core.journal.deleteSetting(note);
          else this.#core.journal.setSetting(note, held.moveNote);
          this.#core.bus.emit('message.restored', { threadId, messageId });
        },
      ));
      this.#held.delete(threadId);
      this.#core.bus.emit('thread.updated', withLoad(this.#core, this.#threads.require(threadId)));
      const count = held.files?.changes.length ?? 0;
      return { thread: this.#threads.get(threadId), files: { status: count ? 'restored' as const : 'unchanged' as const, count } };
    });
  }

  /** Refuses, and lets the hold go, when the thread is no longer as the cut left it. */
  #check(threadId: ThreadId, held: Held): void {
    const thread = this.#threads.require(threadId);
    if (thread.archived) throw refused('cannot put back an exchange in an archived conversation', { threadId, field: 'threadId', expected: 'a conversation that is not archived' });
    if (this.#threads.isBusy(threadId)) {
      throw refused('this conversation has a turn running or queued; put the exchange back once it is done', { threadId, reason: 'turn-in-flight', status: thread.status, expected: 'an idle conversation' });
    }
    const last = this.#core.journal.db.query('SELECT id FROM messages WHERE thread_id = ? ORDER BY rowid DESC LIMIT 1').get(threadId) as { id: string } | null;
    if (!sameCut(cutState(thread), held.cut) || (last?.id ?? null) !== held.lastKept || held.messageIds.some(id => this.#core.journal.getMessage(id) !== null)) {
      this.#held.delete(threadId);
      throw refused('nothing to put back: the conversation changed since this undo', { threadId, field: 'messageId', messageId: held.messageId, expected: 'the conversation as the undo left it' });
    }
  }
}
