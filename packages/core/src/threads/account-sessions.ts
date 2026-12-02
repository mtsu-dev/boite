/*
 * One native session per account of a thread. Moving a thread to another
 * account starts a new session there, but the session it leaves still holds
 * everything up to the switch. It is kept, so a switch back resumes it and its
 * next prompt carries only the exchanges it missed (`switchBackInput`), rather
 * than starting fresh with excerpts of the whole conversation
 * (`continuationInput`).
 *
 * One journal setting per thread holds them, erased with the thread. A switch
 * back takes the saved session when it ran on the same provider in the same
 * folder, the turn it ended on is still in the journal (an edit before it
 * removes it) and what came since fits `RECENT_LIMIT`; otherwise the thread
 * starts fresh as before. A resumed session gets a new session generation, so
 * every guard on a late result of the account left in between still holds.
 *
 * An agent that no longer has the session (pruned transcript, deleted
 * rollout) answers the turn as a lost session, and the core retries it on a
 * fresh one with the whole history (`TurnAttempts`). An agent that cannot
 * reopen a session at all opens a new one and takes the context's
 * `continuation`, the same whole history.
 */

import { threadActive, type AccountId, type ContextUse, type ProviderId, type ThreadId, type ThreadSummary, type Turn, type TurnId } from '@boite/contracts';
import { plannedFileReference } from '../attachments.ts';
import { switchGapFits, type TailAnchor } from '../continuation.ts';
import type { Core } from '../core.ts';
import { compactionTail } from './background-compact.ts';
import { nextContext } from './agent-state.ts';

/** The journal setting holding a thread's saved sessions, erased with the thread (`Journal.deleteThreads`). */
const ACCOUNT_SESSIONS_PREFIX = 'account-sessions:';

/** A native session the thread left on an account, as a switch back finds it. */
export interface SavedSession {
  providerId: ProviderId;
  sessionId: string;
  resumeAt: string | null;
  /** Where the session's own history ends: after this turn, or inside it. */
  after: TailAnchor;
  cwd: string;
  /** The session generations it ran on, newest first: its usage is theirs together. */
  generations: number[];
  /** Its last context reading, shown again once it is resumed. */
  context: ContextUse | null;
  /** The model that reading's window belongs to; absent on a session saved before it was kept. */
  model?: string | null;
  savedAt: number;
}

/** The thread's current generation resumed a saved session. */
export interface ResumedSession {
  generation: number;
  /** The generations the session ran on before this one. */
  earlier: number[];
  /** The exchanges after this point go with the next prompt; null once a turn carried them. */
  after: TailAnchor | null;
}

interface Stored { saved: Partial<Record<AccountId, SavedSession>>; resumed?: ResumedSession }

/** What a switch back puts on the thread. */
export interface Restored { sessionId: string; resumeAt: string | null; context: ContextUse | null }

/**
 * Why a switch back to `to` cannot resume `saved`, or null when it can: the
 * one place that decides between resuming and starting fresh.
 */
function resumeRefusal(core: Core, thread: ThreadSummary, to: { providerId: ProviderId }, saved: SavedSession): string | null {
  if (saved.providerId !== to.providerId) return 'it ran on another provider';
  if (saved.cwd !== thread.cwd) return 'the thread moved to another folder since';
  // Measured as the prompt will carry it, files as the paths of their copies.
  if (!switchGapFits(core.journal, thread.id, saved.after, file => plannedFileReference(core.dataDir, file))) return 'what came since is past the bound or no longer in the conversation';
  return null;
}

export class AccountSessions {
  readonly #core: Core;
  /** The turn whose prompt carries the missed exchanges, per thread. */
  readonly #carrying = new Map<ThreadId, TurnId>();
  /** By thread, the session each account switch since this core started left, in order. */
  readonly #left = new Map<ThreadId, (string | null)[]>();

  /** How many times the thread changed account since this core started. */
  switches(threadId: ThreadId): number {
    return this.#left.get(threadId)?.length ?? 0;
  }

  /**
   * Whether the thread runs, now, the session it ran when it had changed
   * account `count` times: true when it never changed since, or took that
   * same session back.
   */
  stillOn(thread: ThreadSummary, count: number): boolean {
    const left = this.#left.get(thread.id) ?? [];
    return left.length === count || (thread.sessionId !== null && left[count] === thread.sessionId);
  }

  /**
   * A turn of `thread`'s account `accountId`, begun before the thread had
   * changed account `count` times, read `use` on `model` after the thread
   * left its session: the meter saved with that session moves, so a switch
   * back shows it. Nothing moves once the session is no longer saved.
   */
  noteLeft(threadId: ThreadId, accountId: AccountId, count: number, model: string | null, use: Omit<ContextUse, 'at'>): void {
    const sessionId = this.#left.get(threadId)?.[count];
    const stored = this.#read(threadId);
    const saved = stored.saved[accountId];
    if (!sessionId || saved?.sessionId !== sessionId) return;
    const context = nextContext(saved.context, saved.model !== undefined && saved.model !== model ? { ...use, window: null } : use);
    if (context === undefined) return;
    stored.saved[accountId] = { ...saved, context };
    this.#write(threadId, stored);
  }

  constructor(core: Core) { this.#core = core; }

  #read(threadId: ThreadId): Stored {
    const value = this.#core.journal.getSetting(`${ACCOUNT_SESSIONS_PREFIX}${threadId}`) as Stored | undefined;
    return value ?? { saved: {} };
  }

  #write(threadId: ThreadId, stored: Stored): void {
    const key = `${ACCOUNT_SESSIONS_PREFIX}${threadId}`;
    if (Object.keys(stored.saved).length === 0 && stored.resumed === undefined) this.#core.journal.deleteSetting(key);
    else this.#core.journal.setSetting(key, stored);
  }

  /** The saved session of `accountId`, for a test or a log. */
  saved(threadId: ThreadId, accountId: AccountId): SavedSession | null {
    return this.#read(threadId).saved[accountId] ?? null;
  }

  canResume(thread: ThreadSummary, to: { id: AccountId; providerId: ProviderId }): boolean {
    const saved = this.saved(thread.id, to.id);
    return saved !== null && resumeRefusal(this.#core, thread, to, saved) === null;
  }

  /** The resumed session's record when it is the thread's current generation. */
  #resumed(thread: ThreadSummary, stored = this.#read(thread.id)): ResumedSession | null {
    return stored.resumed !== undefined && stored.resumed.generation === (thread.sessionGeneration ?? 0) ? stored.resumed : null;
  }

  /** The generations the thread's current session ran on, its current one first. */
  generations(thread: ThreadSummary): number[] {
    const generation = thread.sessionGeneration ?? 0;
    return [generation, ...this.#resumed(thread)?.earlier ?? []];
  }

  /** Where the history of the session the thread runs on now ends, or null when no turn of it is known. */
  #end(thread: ThreadSummary, resumed: ResumedSession | null): TailAnchor | null {
    // A swapped-in summary ends before the turns its tail still has to carry.
    const tail = compactionTail(this.#core, thread);
    if (tail !== null) return { turnId: tail.after, afterPart: tail.afterPart ?? null };
    // Missed exchanges no turn has carried yet are still missing from it.
    if (resumed?.after) return resumed.after;
    // The last answered turn: a stopped or failed one may be missing from the session, so it goes with the missed exchanges.
    const row = this.#core.journal.db.query(`SELECT id FROM turns WHERE thread_id = ? AND status = 'done'
      AND json_extract(execution, '$.accountId') = ? AND json_extract(execution, '$.sessionGeneration') = ?
      ORDER BY rowid DESC LIMIT 1`).get(thread.id, thread.accountId, thread.sessionGeneration ?? 0) as { id: TurnId } | null;
    return row === null ? null : { turnId: row.id, afterPart: null };
  }

  /**
   * `thread` moves to the account `next` names: what the account left still
   * runs for it stops, its commands go, and `save` writes `next` in the
   * transaction that saves the session left and takes back the one the new
   * account left before, when it can be resumed.
   */
  switched(thread: ThreadSummary, next: ThreadSummary, save: () => ThreadSummary): ThreadSummary {
    const threads = this.#core.threads;
    this.#left.set(thread.id, [...this.#left.get(thread.id) ?? [], thread.sessionId]);
    threads.agentState.cancelBackground(thread.id);
    if (!threadActive(thread.status)) {
      threads.releaseAgent(thread.id);
      threads.agentState.noteBackground(thread.id, []);
    }
    threads.agentState.commands.delete(thread.id);
    this.#core.bus.emit('thread.commands', { threadId: thread.id, commands: [] });
    return this.#core.bus.afterCommit(() => this.#core.journal.db.transaction(() => {
      const restored = this.switching(thread, { providerId: next.providerId, accountId: next.accountId, model: next.model }, next.sessionGeneration ?? 0);
      if (restored !== null) Object.assign(next, { sessionId: restored.sessionId, sessionResumeAt: restored.resumeAt, context: restored.context });
      return save();
    })());
  }

  /**
   * The thread leaves its account for `to`, on session generation
   * `generation`: the session it leaves is saved, and the one `to` left
   * before, when it can be resumed, is taken back. Null: the thread starts
   * fresh. Runs in the transaction that saves the thread.
   */
  switching(thread: ThreadSummary, to: { providerId: ProviderId; accountId: AccountId; model?: string | null }, generation: number): Restored | null {
    const stored = this.#read(thread.id);
    const resumed = this.#resumed(thread, stored);
    const end = thread.sessionId === null ? null : this.#end(thread, resumed);
    if (thread.sessionId !== null && end !== null) {
      stored.saved[thread.accountId] = {
        providerId: thread.providerId, sessionId: thread.sessionId, resumeAt: thread.sessionResumeAt ?? null, after: end, cwd: thread.cwd,
        generations: this.generations(thread), context: thread.context, model: thread.model, savedAt: Date.now(),
      };
    } else delete stored.saved[thread.accountId];
    const saved = stored.saved[to.accountId];
    delete stored.saved[to.accountId];
    delete stored.resumed;
    this.#carrying.delete(thread.id);
    const refusal = saved === undefined ? null : resumeRefusal(this.#core, thread, to, saved);
    if (saved !== undefined && refusal === null) stored.resumed = { generation, earlier: saved.generations, after: saved.after };
    this.#write(thread.id, stored);
    if (saved === undefined) return null;
    if (refusal !== null) {
      this.#core.logs.info(`The thread starts a fresh session on account ${to.accountId} instead of resuming ${saved.sessionId}: ${refusal}`, {
        source: 'turns', event: 'thread.session-not-resumed', threadId: thread.id, data: { accountId: to.accountId, reason: refusal },
      });
      return null;
    }
    this.#core.logs.info(`The thread resumes its session ${saved.sessionId} on account ${to.accountId}; the next prompt carries what came since`, {
      source: 'turns', event: 'thread.session-resumed', threadId: thread.id, data: { accountId: to.accountId, after: saved.after.turnId },
    });
    // Its window was the model's it ran on: back under another one, the meter keeps the count and waits for the new window.
    const otherModel = saved.model !== undefined && to.model !== undefined && saved.model !== to.model;
    return { sessionId: saved.sessionId, resumeAt: saved.resumeAt, context: saved.context && otherModel ? { ...saved.context, window: null } : saved.context };
  }

  /** The point after which the next prompt carries the missed exchanges, or null. */
  gap(thread: ThreadSummary): TailAnchor | null {
    return thread.sessionId === null ? null : this.#resumed(thread)?.after ?? null;
  }

  /** The prompt of `turnId` carries the missed exchanges; they are cleared once that turn is done. */
  carried(threadId: ThreadId, turnId: TurnId): void {
    this.#carrying.set(threadId, turnId);
  }

  /** The turn whose prompt carries the missed exchanges, if any. */
  carrying(threadId: ThreadId): TurnId | undefined {
    return this.#carrying.get(threadId);
  }

  /** A turn of the thread's current session ended. */
  turnFinished(thread: ThreadSummary, turn: Turn): void {
    if (this.#carrying.get(thread.id) !== turn.id) return;
    this.#carrying.delete(thread.id);
    if (turn.status !== 'done') return;
    const stored = this.#read(thread.id);
    const resumed = this.#resumed(thread, stored);
    if (resumed === null || resumed.after === null) return;
    stored.resumed = { ...resumed, after: null };
    this.#write(thread.id, stored);
  }

  /**
   * A turn accepted before the thread changed account settled after it, on
   * the session the thread left: that session now ends with it, even if the
   * thread has already switched back. Runs in the transaction that settles the turn.
   */
  settledElsewhere(finished: Turn, sessionId: string | null, ranIn?: string): void {
    const execution = finished.execution;
    // Only an answered turn is sure to be in the session; the saved end stays before any other.
    if (!execution || sessionId === null || finished.status !== 'done') return;
    const current = this.#core.journal.getThread(finished.threadId);
    if (current === null) return;
    const sameAccount = current.accountId === execution.accountId;
    if (sameAccount && ((current.sessionGeneration ?? 0) === execution.sessionGeneration
      || current.providerId !== execution.providerId || current.sessionId !== sessionId)) return;
    const stored = this.#read(finished.threadId);
    const after: TailAnchor = { turnId: finished.id, afterPart: null };
    if (sameAccount) {
      const resumed = this.#resumed(current, stored);
      if (!resumed?.after || !resumed.earlier.includes(execution.sessionGeneration)) return;
      if (!this.#advances(resumed.after, finished)) return;
      stored.resumed = { ...resumed, after };
      this.#write(finished.threadId, stored);
      return;
    }
    const saved = stored.saved[execution.accountId];
    if (saved && (saved.providerId !== execution.providerId || !this.#advances(saved.after, finished)
      || (saved.generations[0] !== execution.sessionGeneration
        && (saved.sessionId !== sessionId || !saved.generations.includes(execution.sessionGeneration))))) return;
    const cwd = saved?.cwd ?? ranIn;
    if (cwd === undefined) return;
    stored.saved[execution.accountId] = {
      providerId: execution.providerId, sessionId, resumeAt: null, after,
      cwd, generations: saved?.generations ?? [execution.sessionGeneration], context: saved?.context ?? null,
      model: saved ? saved.model : execution.model, savedAt: Date.now(),
    };
    this.#write(finished.threadId, stored);
  }

  #advances(previous: TailAnchor, finished: Turn): boolean {
    // Use admission time first because terminal writes replace the turn row.
    return this.#core.journal.db.query(`SELECT 1 FROM turns a JOIN turns b ON b.thread_id = a.thread_id
      WHERE a.id = ? AND b.id = ? AND (a.queued_at, a.rowid) <= (b.queued_at, b.rowid)`)
      .get(previous.turnId, finished.id) !== null;
  }
}
