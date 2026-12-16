import { ChangeLog, listCursorProblem, THREAD_LIST_PAGE_BYTES, ThreadListPages, type RpcEventName, type RpcEvents, type RpcParams, type ThreadListChanges, type ThreadSummary } from '@boite/contracts';
import type { EventPayload } from '../bus.ts';
import type { Core } from '../core.ts';
import { withChildQuestions } from '../delegation/members.ts';
import { invalidParams } from '../errors.ts';
import { newId } from '../ids.ts';
import { recentThreadIds } from '../journal/thread-rows.ts';
import type { Connection } from '../router.ts';
import { withLoad } from './records.ts';

/** Thread rows a full read fetches at once. */
const PAGE_READ_AHEAD = 128;

/**
 * `threads.listChanges`: the sidebar list once, then only the threads that
 * changed. Every change to a summary reaches the clients as `thread.created`,
 * `thread.updated` or `thread.removed`, so those events, counted once they
 * commit, are the change log: a reconnecting client is answered what a client
 * that stayed connected heard. Load samples are not counted; the answer
 * carries every thread with live processes instead.
 */
export class ThreadListLog {
  readonly log = new ChangeLog(newId('run_'));
  readonly #pages = new WeakMap<Connection, ThreadListPages>();

  constructor(private readonly core: Core) {
    core.bus.onCommitted((name, payload) => {
      const id = changedThread(name, payload);
      if (id !== null) this.log.note(id);
    });
  }

  readBatch<T>(read: () => T): T {
    return this.core.journal.withSettingsBatch(() => withChildQuestions(this.core, read));
  }

  answer(params: RpcParams<'threads.listChanges'>, connection: Connection): ThreadListChanges {
    const since = params?.since;
    const page = params?.page;
    if (since !== undefined) {
      const problem = listCursorProblem(since);
      if (problem) throw invalidParams(`threads.listChanges.${problem.field}: expected ${problem.expected}`, problem);
    }
    // Read with the rows, before anything else can change: nothing awaits in between.
    const cursor = this.log.cursor();
    if (typeof page === 'string') return this.#page(connection, page);
    if (page !== undefined && page !== true) throw invalidParams('threads.listChanges.page: expected true or a continuation cursor');
    const changed = since === undefined ? null : this.log.since(since);
    if (changed === null) return page ? this.#start(connection, cursor) : { kind: 'full', cursor, threads: this.core.threads.list({}) };
    const asked = new Set([...changed, ...this.core.procs.liveThreads()]);
    const threads = this.readBatch(() => this.core.journal.listThreadsIn(asked)
      .filter(thread => !thread.archived).map(thread => withLoad(this.core, thread)));
    const listed = new Set(threads.map(thread => thread.id));
    const answer: ThreadListChanges = { kind: 'changes', cursor, threads, removed: changed.filter(id => !listed.has(id)) };
    return page && Buffer.byteLength(JSON.stringify(answer)) > THREAD_LIST_PAGE_BYTES ? this.#start(connection, cursor) : answer;
  }

  #start(connection: Connection, cursor: ReturnType<ChangeLog['cursor']>): ThreadListChanges {
    const pages = new ThreadListPages();
    this.#pages.set(connection, pages);
    return this.#page(connection, pages.start(cursor, recentThreadIds(this.core.journal.db), newId('page_')));
  }

  #page(connection: Connection, token: string): ThreadListChanges {
    // One visibility query per batch, not per row. The batch ends with this page,
    // so the next one shows a thread archived, removed or renamed in between.
    let batch = new Map<string, ThreadSummary>();
    let batchEnd = 0;
    const page = this.readBatch(() => this.#pages.get(connection)?.take(token, (id, ids, offset) => {
      if (offset >= batchEnd) {
        batchEnd = offset + PAGE_READ_AHEAD;
        batch = new Map(this.core.journal.listThreadsIn(ids.slice(offset, batchEnd)).map(thread => [thread.id, thread]));
      }
      const thread = batch.get(id);
      return thread ? withLoad(this.core, thread) : null;
    }));
    if (!page) throw invalidParams('threads.listChanges.page: expected the next cursor of this connection');
    return page;
  }
}

function changedThread(name: RpcEventName, payload: EventPayload): string | null {
  if (name === 'thread.created' || name === 'thread.updated') return (payload as RpcEvents['thread.updated']).id;
  if (name === 'thread.removed') return (payload as RpcEvents['thread.removed']).threadId;
  if (name === 'thread.progress') return (payload as RpcEvents['thread.progress']).threadId;
  return null;
}
