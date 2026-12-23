import { snoozeUntilRefusal, type RpcEvents, type ThreadId, type ThreadSummary, type Timestamp } from '@boite/contracts';
import type { Core } from '../core.ts';
import { refused } from '../errors.ts';
import { saveThread, withLoad } from './records.ts';

/** The journal setting holding every thread's snooze. */
const KEY = 'thread-snoozes';
/** A timer longer than 2^31 - 1 ms fires at once: a far snooze is checked again on the way. */
const LONGEST_TIMER_MS = 2_000_000_000;

interface Entry {
  until: Timestamp;
  /** When it was put off: a message the user sends after this brings it back. */
  at: Timestamp;
}

type Record_ = Record<ThreadId, Entry>;

/** How many things the row says wait for the user: a permission, and each question asked without stopping. */
function asks(thread: Pick<ThreadSummary, 'status' | 'openQuestions'>): number {
  return (thread.status === 'waiting' ? 1 : 0) + (thread.openQuestions ?? 0);
}

/**
 * Threads the owner put off until later (`threads.snooze`). Each snooze is
 * journalled so it survives a restart; when its time comes the row comes back
 * unread. It comes back early once the thread asks for the user (a permission
 * or a question it did not ask before), the user writes in it or it moves to
 * another machine, and an archive or a deletion drops it.
 */
export class ThreadSnoozes {
  readonly #core: Core;
  readonly #timers = new Map<ThreadId, ReturnType<typeof setTimeout>>();
  /** What each snoozed thread already asked the last time it was seen: only a new ask brings one back. */
  readonly #asking = new Map<ThreadId, number>();
  #cached: Record_ | null = null;
  #started = false;
  #closed = false;

  constructor(core: Core) {
    this.#core = core;
    core.bus.onCommitted((name, payload) => {
      if (this.#closed) return;
      if (name === 'thread.updated') this.#updated(payload as RpcEvents['thread.updated']);
      else if (name === 'thread.removed') this.#drop((payload as RpcEvents['thread.removed']).threadId);
    });
  }

  /** Once recovery ran: the snoozes a previous core kept are armed again, a past one at once; those of threads gone are dropped. */
  start(): void {
    this.#started = true;
    const record = this.#load();
    let changed = false;
    for (const [threadId, entry] of Object.entries(record)) {
      const thread = this.#core.journal.getThread(threadId);
      if (thread === null || thread.archived) {
        delete record[threadId];
        changed = true;
        continue;
      }
      this.#asking.set(threadId, asks(withLoad(this.#core, thread)));
      this.#arm(threadId, entry.until - Date.now());
    }
    if (changed) this.#save(record);
  }

  close(): void {
    this.#closed = true;
    for (const timer of this.#timers.values()) clearTimeout(timer);
    this.#timers.clear();
  }

  /** When the thread comes back, or null when it is listed. */
  of(threadId: ThreadId): Timestamp | null {
    return this.#load()[threadId]?.until ?? null;
  }

  /** `threads.snooze`: put the thread off until `until`, or bring it back now with null. */
  set(threadId: ThreadId, until: Timestamp | null): ThreadSummary {
    this.#core.threads.machineMoves.assertManageable(threadId);
    const thread = this.#core.threads.require(threadId);
    const why = snoozeUntilRefusal(until, Date.now());
    if (why !== null) throw refused(why, { threadId, field: 'until', expected: 'a future timestamp within a year, or null' });
    if (until !== null && thread.incognito) throw refused(`threadId: ${threadId} is an incognito conversation, which no list shows`, { threadId, field: 'threadId', expected: 'a thread that is not incognito' });
    if (until !== null && thread.archived) throw refused(`threadId: ${threadId} is archived; restore it before putting it off`, { threadId, field: 'threadId', expected: 'a thread that is not archived' });
    const record = this.#load();
    if ((record[threadId]?.until ?? null) === until) return withLoad(this.#core, thread);
    if (until === null) {
      this.#forget(record, threadId);
    } else {
      record[threadId] = { until, at: Date.now() };
      this.#save(record);
      this.#asking.set(threadId, asks(withLoad(this.#core, thread)));
      this.#arm(threadId, until - Date.now());
    }
    this.#log(threadId, until === null ? 'The thread is listed again' : `The thread is put off until ${new Date(until).toISOString()}`, until === null ? 'shown' : 'snoozed', until);
    return this.#announce(threadId) ?? withLoad(this.#core, thread);
  }

  #updated(thread: ThreadSummary): void {
    const entry = this.#load()[thread.id];
    if (!entry) return;
    if (thread.archived) { this.#drop(thread.id); return; }
    // The row that wakes it goes out after the event being delivered, which still carries the snooze.
    const wake = (reason: string) => { this.#asking.delete(thread.id); queueMicrotask(() => this.#core.journal.unattended.run('snooze', () => this.#wake(thread.id, reason, false))); };
    // Moving to another machine: the copy there starts listed, so the source does too.
    if (thread.machineMove?.status === 'moving' || thread.machineMove?.status === 'confirming') { wake('it moves to another machine'); return; }
    if ((thread.lastUserMessageAt ?? 0) > entry.at) { wake('the user wrote in it'); return; }
    const now = asks(thread);
    if (now > (this.#asking.get(thread.id) ?? 0)) { wake('it asks for the user'); return; }
    this.#asking.set(thread.id, now);
  }

  /** A row archived or deleted: its snooze goes with it, quietly, since the row is already off the lists. */
  #drop(threadId: ThreadId): void {
    const record = this.#load();
    if (!record[threadId]) return;
    this.#forget(record, threadId);
  }

  #forget(record: Record_, threadId: ThreadId): void {
    delete record[threadId];
    this.#save(record);
    this.#disarm(threadId);
    this.#asking.delete(threadId);
  }

  /** The thread is listed again; `due`: its time came, so it comes back unread, to be seen. */
  #wake(threadId: ThreadId, reason: string, due: boolean): void {
    const record = this.#load();
    const entry = record[threadId];
    if (!entry) return;
    this.#forget(record, threadId);
    this.#log(threadId, `The thread is listed again: ${reason}`, due ? 'due' : 'woken', entry.until);
    const thread = this.#core.journal.getThread(threadId);
    if (thread === null) return;
    if (due && !thread.unread) saveThread(this.#core, { ...thread, unread: true }, 'thread.updated');
    else this.#announce(threadId);
  }

  #arm(threadId: ThreadId, delayMs: number): void {
    this.#disarm(threadId);
    if (this.#closed || !this.#started) return;
    const timer = setTimeout(() => {
      this.#timers.delete(threadId);
      this.#core.journal.unattended.run('snooze', () => this.#fire(threadId));
    }, Math.max(0, Math.min(delayMs, LONGEST_TIMER_MS)));
    timer.unref?.();
    this.#timers.set(threadId, timer);
  }

  #disarm(threadId: ThreadId): void {
    const timer = this.#timers.get(threadId);
    if (timer === undefined) return;
    clearTimeout(timer);
    this.#timers.delete(threadId);
  }

  #fire(threadId: ThreadId): void {
    if (this.#closed || this.#core.journal.isClosed()) return;
    const entry = this.#load()[threadId];
    if (!entry) return;
    if (entry.until > Date.now()) { this.#arm(threadId, entry.until - Date.now()); return; }
    this.#wake(threadId, 'its time came', true);
  }

  #log(threadId: ThreadId, message: string, event: string, until: Timestamp | null): void {
    try {
      this.#core.logs.record('info', message, { source: 'threads', event: `snooze.${event}`, threadId, data: until === null ? {} : { until } });
    } catch { /* the snooze stands without its record */ }
  }

  #load(): Record_ {
    if (this.#cached === null) {
      if (this.#core.journal.isClosed()) return {};
      const value = this.#core.journal.getSetting(KEY);
      this.#cached = value !== null && typeof value === 'object' && !Array.isArray(value) ? value as Record_ : {};
    }
    return { ...this.#cached };
  }

  #save(record: Record_): void {
    if (this.#core.journal.isClosed()) return;
    if (Object.keys(record).length === 0) this.#core.journal.deleteSetting(KEY);
    else this.#core.journal.setSetting(KEY, record);
    this.#cached = record;
  }

  #announce(threadId: ThreadId): ThreadSummary | null {
    if (this.#core.journal.isClosed()) return null;
    const thread = this.#core.journal.getThread(threadId);
    if (thread === null) return null;
    const summary = withLoad(this.#core, thread);
    this.#core.bus.emit('thread.updated', summary);
    return summary;
  }
}
