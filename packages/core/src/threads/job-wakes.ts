import { JOB_WAKE_ID_MAX, JOB_WAKE_SEEN, JOB_WAKE_TEXT_MAX, type JobWakeResult, type ThreadId, type ThreadSummary, type Turn } from '@boite/contracts';
import type { Core } from '../core.ts';
import { invalidParams, messageOf, refused } from '../errors.ts';
import { isAgentHeld } from '../agents/runtime.ts';
import type { ThreadStore } from '../threads.ts';

/**
 * Mutable so a test can shorten them. `settleMs`: how long after a turn end a
 * pending wake waits for the thread to be free. `startDelayMs`: the least a
 * pending wake waits after a core start.
 */
export const JOB_WAKE_TIMING = { settleMs: 300, startDelayMs: 3_000 };

/** The journal setting holding every thread's pending job wakes and the job ids it took. */
const KEY = 'job-wakes';
/** The conversation's label for the turn a job wake opens (`chat.wakeJobEnded` in the UI). */
export const JOB_WAKE_LABEL = 'Job ended';
/** Jobs whose text one busy thread keeps; past it, a job is named without its text. */
const PENDING_MAX = 20;
/** A BoiteOS job id: letters, digits and `._:-`. */
const JOB_ID = /^[\w.:-]+$/;

interface Pending {
  job: string;
  text: string;
  at: number;
}

interface Entry {
  /** Ended jobs not told yet, oldest first. */
  pending: Pending[];
  /** The last `JOB_WAKE_SEEN` job ids taken, oldest first: a retry of one is a duplicate. */
  seen: string[];
}

type Record_ = Record<ThreadId, Entry>;

/**
 * Wakes for BoiteOS jobs an agent started and did not wait for. BoiteOS runs
 * `boite threads job-wake` when such a job ends; `threads.jobWake` lands here.
 * Each wake is journalled until a turn carries it, so a restart or an update
 * handoff keeps it. A free thread gets a `background` turn at once; a busy one
 * gets one turn after its turn ends, with every job that ended meanwhile.
 * What holds a scheduled wake holds this one: the user's pause or Stop drops
 * it, a machine move or an agent waiting for admission keeps it, an archive
 * or a removal drops it.
 */
export class JobWakes {
  readonly #timers = new Map<ThreadId, ReturnType<typeof setTimeout>>();
  #closed = false;
  #started = false;
  #cached: Record_ | null = null;

  readonly #core: Core;

  constructor(core: Core, private readonly threads: ThreadStore) {
    this.#core = core;
    core.bus.onCommitted((name, payload) => {
      if (this.#closed) return;
      if (name === 'turn.finished') this.#soon((payload as Turn).threadId, JOB_WAKE_TIMING.settleMs);
      else if (name === 'thread.removed') this.#drop((payload as { threadId: ThreadId }).threadId, 'the thread was removed');
      else if (name === 'thread.updated') {
        const thread = payload as ThreadSummary;
        if (thread.archived) this.#drop(thread.id, 'the thread was archived');
        else if ((thread.status === 'idle' || thread.status === 'error') && this.#has(thread.id)) this.#soon(thread.id, JOB_WAKE_TIMING.settleMs);
      }
      // A handoff's stops pause nothing that belongs to the next core.
      else if (name === 'collaboration.changed' && !core.stopping) this.#paused((payload as { threadId: ThreadId }).threadId);
    });
  }

  /** Once recovery ran: the wakes a previous core kept go out again, those of threads that are gone are dropped. */
  start(): void {
    this.#started = true;
    const record = this.#load();
    let changed = false;
    for (const [threadId, entry] of Object.entries(record)) {
      const thread = this.#core.journal.getThread(threadId);
      if (thread === null || thread.archived || this.threads.machineMoves.state(threadId)?.status === 'moved') {
        delete record[threadId];
        changed = true;
        continue;
      }
      if (entry.pending.length) this.#soon(threadId, JOB_WAKE_TIMING.startDelayMs);
    }
    if (changed) this.#save(record);
  }

  close(): void {
    this.#closed = true;
    for (const timer of this.#timers.values()) clearTimeout(timer);
    this.#timers.clear();
  }

  /** The job ids waiting for the thread's next free moment, oldest first. */
  pending(threadId: ThreadId): string[] {
    return (this.#load()[threadId]?.pending ?? []).map(wake => wake.job);
  }

  /** `threads.jobWake`: takes a BoiteOS job's end for the thread, and opens its turn when the thread is free. */
  take(threadId: ThreadId, job: string, text: string): JobWakeResult {
    if (typeof threadId !== 'string' || threadId.length === 0) throw invalidParams('threadId: expected a nonempty string', { field: 'threadId' });
    if (typeof job !== 'string' || job.length === 0 || job.length > JOB_WAKE_ID_MAX || !JOB_ID.test(job)) {
      throw invalidParams(`job: expected a BoiteOS job id such as j123 (letters, digits and ._:-, at most ${JOB_WAKE_ID_MAX})`, { field: 'job', expected: 'a BoiteOS job id' });
    }
    if (typeof text !== 'string') throw invalidParams('text: expected a string', { field: 'text', expected: 'the wake text BoiteOS wrote' });
    // BoiteOS tries again later: nothing is taken while this core stops.
    if (this.#closed || this.#core.stopping || this.#core.journal.isClosed()) throw refused('the core is stopping; try again once it is back', { threadId });
    const thread = this.#core.journal.getThread(threadId);
    const ignored = (reason: string): JobWakeResult => {
      this.#log('info', threadId, `BoiteOS job ${job} ended; its wake is ignored: ${reason}`, 'ignored', job, { reason });
      return { outcome: 'ignored', reason };
    };
    if (thread === null) return ignored('unknown or deleted thread');
    if (thread.archived) return ignored('archived thread');
    // A workflow step or a reviewer answers its run once; a delegated agent's next turn answers its parent.
    if (thread.parentThreadId && !this.#core.delegation.delegated(threadId)) return ignored('a workflow step or a reviewer answers its run once');
    if (this.threads.machineMoves.state(threadId)?.status === 'moved') return ignored('the thread moved to another machine');
    if (this.#held(threadId)) return ignored('the thread is paused');
    const record = this.#load();
    const entry: Entry = record[threadId] ? { pending: [...record[threadId].pending], seen: [...record[threadId].seen] } : { pending: [], seen: [] };
    if (entry.seen.includes(job)) {
      this.#log('info', threadId, `BoiteOS job ${job} ended again; its wake was already taken`, 'duplicate', job);
      return { outcome: 'duplicate' };
    }
    const body = capped(text.trim());
    if (body.length === 0) return ignored('empty text');
    entry.seen = [...entry.seen, job].slice(-JOB_WAKE_SEEN);
    entry.pending.push({ job, text: entry.pending.length < PENDING_MAX ? body : '', at: Date.now() });
    record[threadId] = entry;
    this.#save(record);
    this.#log('info', threadId, `BoiteOS job ${job} ended; its wake is taken`, 'taken', job, { bytes: Buffer.byteLength(body) });
    const turn = this.#deliver(threadId);
    return turn ? { outcome: 'started', turnId: turn.id } : { outcome: 'queued' };
  }

  /** After a refused machine move: a pending wake gets its chance on this machine. */
  resume(threadId: ThreadId): void {
    if (this.#has(threadId)) this.#soon(threadId, JOB_WAKE_TIMING.settleMs);
  }

  #has(threadId: ThreadId): boolean {
    return (this.#load()[threadId]?.pending.length ?? 0) > 0;
  }

  #soon(threadId: ThreadId, delayMs: number): void {
    if (this.#closed || !this.#started || !this.#has(threadId)) return;
    const held = this.#timers.get(threadId);
    if (held !== undefined) clearTimeout(held);
    const timer = setTimeout(() => {
      this.#timers.delete(threadId);
      this.#deliver(threadId);
    }, delayMs);
    timer.unref?.();
    this.#timers.set(threadId, timer);
  }

  /** One turn carrying every pending wake of a free thread; null when it stays pending or was dropped. */
  #deliver(threadId: ThreadId): Turn | null {
    if (this.#closed || this.#core.stopping || this.#core.journal.isClosed()) return null;
    const entry = this.#load()[threadId];
    if (!entry?.pending.length) return null;
    const thread = this.#core.journal.getThread(threadId);
    if (thread === null || thread.archived) { this.#drop(threadId, 'the thread is gone'); return null; }
    if (this.threads.isBusy(threadId)) {
      // Its turn ended but the runner still holds it: try again shortly; otherwise `turn.finished` comes.
      if (thread.status === 'idle' || thread.status === 'error') this.#soon(threadId, JOB_WAKE_TIMING.settleMs);
      return null;
    }
    if (this.#held(threadId)) { this.#cancel(threadId, 'the thread is paused'); return null; }
    if (this.threads.machineMoves.state(threadId)?.status === 'moved') { this.#drop(threadId, 'the thread moved to another machine'); return null; }
    if (this.threads.machineMoves.blocked(threadId)) return null;
    const jobs = entry.pending.map(wake => wake.job);
    try {
      // Taken off the record in the commit that queues its turn: a core that dies under the start neither loses it nor sends it twice.
      const turn = this.threads.startTurn(threadId, { prompt: wakePrompt(entry.pending, this.#core.delegation.delegated(threadId)), display: JOB_WAKE_LABEL },
        { kind: 'background' }, { persistAdmission: () => this.#consume(threadId, jobs) });
      this.#log('info', threadId, `Turn ${turn.id} opens on ${jobs.length === 1 ? `BoiteOS job ${jobs[0]}` : `BoiteOS jobs ${jobs.join(', ')}`}`, 'started', jobs.join(','), { turnId: turn.id, jobs: jobs.length });
      return turn;
    } catch (error) {
      if (isAgentHeld(error)) {
        // Nothing was queued: the wake stays and goes once the agent is admitted again.
        this.#core.agentRuntime.whenAdmitted(threadId, 'job-wake', () => { this.#deliver(threadId); });
        this.#log('info', threadId, 'A BoiteOS job wake waits for its agent to be admitted', 'held', jobs.join(','));
      } else {
        // Nothing was queued either: the wake stays for the thread's next turn end or the next core.
        this.#log('warn', threadId, `A BoiteOS job wake could not start: ${messageOf(error)}`, 'failed', jobs.join(','));
      }
      return null;
    }
  }

  /** Inside the commit that accepts the wake's turn: the record loses the jobs it carries; the cache follows once it landed. */
  #consume(threadId: ThreadId, jobs: string[]): () => void {
    const record = this.#load();
    const entry = record[threadId];
    if (entry) record[threadId] = { pending: entry.pending.filter(wake => !jobs.includes(wake.job)), seen: entry.seen };
    this.#core.journal.setSetting(KEY, record);
    return () => { this.#cached = record; };
  }

  /** The thread's pending wakes go; the job ids it took stay, so a retry is still a duplicate. */
  #cancel(threadId: ThreadId, reason: string): void {
    const record = this.#load();
    const entry = record[threadId];
    if (!entry?.pending.length) return;
    record[threadId] = { pending: [], seen: entry.seen };
    this.#save(record);
    this.#log('info', threadId, `BoiteOS job wakes are cancelled: ${reason}`, 'cancelled', entry.pending.map(wake => wake.job).join(','));
  }

  /** The thread is over here: its pending wakes and the ids it took go. */
  #drop(threadId: ThreadId, reason: string): void {
    const record = this.#load();
    const entry = record[threadId];
    if (!entry) return;
    delete record[threadId];
    this.#save(record);
    const timer = this.#timers.get(threadId);
    if (timer !== undefined) { clearTimeout(timer); this.#timers.delete(threadId); }
    if (entry.pending.length) this.#log('info', threadId, `BoiteOS job wakes are dropped: ${reason}`, 'dropped', entry.pending.map(wake => wake.job).join(','));
  }

  /** Stop (`stop-work.ts`): the pending wakes go, and new ones are ignored until the user writes. */
  stopped(threadId: ThreadId): void {
    this.#cancel(threadId, 'the thread was stopped');
  }

  /** The owner's pause, or Stop until the user's next prompt, even with coordination off. */
  #held(threadId: ThreadId): boolean {
    return this.#core.coordination.heldByUser(threadId) || this.threads.backgroundLosses.held(threadId);
  }

  /** Stop or the owner paused the thread: its pending wakes go, and an unpause does not bring them back. */
  #paused(threadId: ThreadId): void {
    if (this.#has(threadId) && this.#core.coordination.heldByUser(threadId)) this.#cancel(threadId, 'the thread was paused');
  }

  #log(level: 'info' | 'warn', threadId: ThreadId, message: string, event: string, job: string, data: Record<string, unknown> = {}): void {
    try {
      this.#core.logs.record(level, message, { source: 'turns', event: `job-wake.${event}`, threadId, data: { job, ...data } });
    } catch { /* the wake stands without its record */ }
  }

  #load(): Record_ {
    if (this.#cached === null) {
      if (this.#core.journal.isClosed()) return {};
      const value = this.#core.journal.getSetting(KEY);
      this.#cached = value !== null && typeof value === 'object' && !Array.isArray(value) ? valid(value as Record<string, unknown>) : {};
    }
    return { ...this.#cached };
  }

  #save(record: Record_): void {
    if (this.#core.journal.isClosed()) return;
    if (Object.keys(record).length === 0) this.#core.journal.deleteSetting(KEY);
    else this.#core.journal.setSetting(KEY, record);
    this.#cached = record;
  }
}

/** The entries of a saved record that have the expected shape. */
function valid(value: Record<string, unknown>): Record_ {
  const record: Record_ = {};
  for (const [threadId, entry] of Object.entries(value)) {
    const { pending, seen } = (entry ?? {}) as Partial<Entry>;
    if (!Array.isArray(pending) || !Array.isArray(seen)) continue;
    record[threadId] = {
      pending: pending.filter((wake): wake is Pending => typeof wake?.job === 'string' && typeof wake.text === 'string' && typeof wake.at === 'number'),
      seen: seen.filter((job): job is string => typeof job === 'string'),
    };
  }
  return record;
}

/** At most `JOB_WAKE_TEXT_MAX` bytes of UTF-8, with a note on what was cut. */
export function capped(text: string): string {
  const bytes = Buffer.from(text, 'utf8');
  if (bytes.byteLength <= JOB_WAKE_TEXT_MAX) return text;
  const note = `\n[cut: ${bytes.byteLength - JOB_WAKE_TEXT_MAX} more bytes]`;
  return bytes.subarray(0, JOB_WAKE_TEXT_MAX).toString('utf8').replace(/�+$/, '') + note;
}

/** What the agent reads: one section per job, oldest first. */
export function wakePrompt(pending: readonly Pending[], delegated: boolean): string {
  const one = pending.length === 1;
  return [
    one
      ? 'A BoiteOS job this thread started ended; BoiteOS has marked it read. Act on its result, or end your turn if you already have it.'
      : `${pending.length} BoiteOS jobs this thread started ended; BoiteOS has marked them read. Act on their results, or end your turn if you already have them.`,
    ...pending.map(wake => `\nJob ${wake.job}:\n${wake.text || `(its text is left out: more than ${PENDING_MAX} jobs ended while this thread was busy)`}`),
    ...(delegated ? ['\nYour answer to this turn goes to your parent\'s conversation, as your answers to its tasks do.'] : []),
  ].join('\n');
}
