import { stat } from 'node:fs/promises';
import { threadActive, ATTENTION_IDLE_MS, ATTENTION_LEASE_MS, protectedThreadIdsError, type ThreadId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { assertDriverRunnable, getDriver, releaseMoved, setThreadViewed } from '../drivers/index.ts';
import { invalidParams } from '../errors.ts';
import { logMessageOf } from '../log-errors.ts';

/** A `threads.focus` report as push sees it: the thread shown, and when the user last used it while watching. */
export interface AttentionReport { threadId: ThreadId | null; activeAt: number | null }

/**
 * How long a thread stays a connection's visible thread before its agent is
 * prepared. Arrowing through ten threads launched ten agents that lived 30 s
 * for nothing; a thread left sooner prepares nothing and leaves no grace.
 */
export const FOCUS_DWELL_MS = 1000;

/** One visible conversation per socket. Preparation never participates in turn admission. */
export class ThreadFocus {
  readonly #viewers = new Map<string, ThreadId>();
  readonly #protectedInputs = new Map<string, Set<ThreadId>>();
  readonly #protectAll = new Set<string>();
  readonly #inputReports = new Set<string>();
  readonly #prepared = new Map<ThreadId, { key: string; pending: boolean }>();
  /** Viewed threads past their dwell, or shown with intent: only these prepare. */
  readonly #settled = new Set<ThreadId>();
  /** Threads whose warm agent may run a copy a failed reload's put-back PATH no longer finds, busy with a turn when that showed: the turn lets it go. */
  readonly #stale = new Set<ThreadId>();
  /** Per connection, the thread it shows that still waits for `dwellMs`. */
  readonly #dwells = new Map<string, { threadId: ThreadId; timer: ReturnType<typeof setTimeout> }>();
  /** `FOCUS_DWELL_MS`; a test shortens it. */
  dwellMs = FOCUS_DWELL_MS;
  /** Per connection, the thread its user is looking at and until when the core believes it (`ATTENTION_LEASE_MS`). */
  readonly #attention = new Map<string, { threadId: ThreadId; until: number }>();
  readonly #attentionListeners = new Set<(report: AttentionReport) => void>();
  readonly #unlisten: () => void;
  #closed = false;

  readonly #core: Core;

  constructor(core: Core) {
    this.#core = core;
    this.#unlisten = core.bus.onCommitted((name, payload) => {
      if (name === 'thread.updated') {
        this.#refresh((payload as { id: ThreadId }).id);
      } else if (name === 'thread.removed') {
        const threadId = (payload as { threadId: ThreadId }).threadId;
        setThreadViewed(threadId, false);
        this.#prepared.delete(threadId);
        this.#settled.delete(threadId);
        for (const ids of this.#protectedInputs.values()) ids.delete(threadId);
        for (const [connectionId, viewed] of this.#viewers) {
          if (viewed === threadId) { this.#viewers.delete(connectionId); this.#cancelDwell(connectionId); }
        }
      }
    });
  }

  set(connectionId: string, threadId: ThreadId | null, protectedThreadIds?: ThreadId[], protectAllThreads?: boolean, attentive?: boolean, idleMs?: number): void {
    if (threadId !== null && (typeof threadId !== 'string' || threadId.length === 0)) {
      throw invalidParams('threadId must be a nonempty thread id or null', { field: 'threadId' });
    }
    if (attentive !== undefined && typeof attentive !== 'boolean') {
      throw invalidParams('attentive must be a boolean', { field: 'attentive', expected: 'boolean' });
    }
    if (idleMs !== undefined && (typeof idleMs !== 'number' || !Number.isFinite(idleMs) || idleMs < 0)) {
      throw invalidParams('idleMs must be a nonnegative number of milliseconds', { field: 'idleMs', expected: 'a finite number >= 0' });
    }
    const protectionError = protectedThreadIdsError(protectedThreadIds);
    if (protectionError) throw invalidParams(protectionError, { field: 'protectedThreadIds', expected: 'at most 256 nonempty thread ids' });
    if (protectAllThreads !== undefined && typeof protectAllThreads !== 'boolean') {
      throw invalidParams('protectAllThreads must be a boolean', { field: 'protectAllThreads', expected: 'boolean' });
    }
    if (this.#closed || this.#core.stopping) return;
    if (threadId !== null) this.#core.threads.require(threadId);
    // Older UIs clear parked input on archive events but cannot report it.
    if (!this.#inputReports.has(connectionId)) {
      if (protectedThreadIds !== undefined || protectAllThreads !== undefined) {
        this.#inputReports.add(connectionId);
        this.#protectAll.delete(connectionId);
      } else this.#protectAll.add(connectionId);
    }
    if (protectedThreadIds !== undefined) {
      if (protectedThreadIds.length) this.#protectedInputs.set(connectionId, new Set(protectedThreadIds));
      else this.#protectedInputs.delete(connectionId);
    }
    if (protectAllThreads === true) this.#protectAll.add(connectionId);
    else if (protectAllThreads === false) this.#protectAll.delete(connectionId);
    this.#attend(connectionId, threadId, attentive === true, idleMs);
    const previous = this.#viewers.get(connectionId);
    const sharedView = threadId !== null && previous !== threadId && this.viewed(threadId);
    if (threadId === null) this.#viewers.delete(connectionId);
    else this.#viewers.set(connectionId, threadId);
    if (previous !== threadId) this.#cancelDwell(connectionId);
    if (previous && previous !== threadId && !this.viewed(previous)) {
      setThreadViewed(previous, false);
      this.#prepared.delete(previous);
      this.#settled.delete(previous);
    }
    if (threadId !== null && !this.#settled.has(threadId)) {
      if (sharedView || this.#prepared.has(threadId) || this.#core.procs.liveCount(threadId) > 0) this.#settled.add(threadId);
      else if (!this.#dwells.has(connectionId)) {
        const timer = setTimeout(() => {
          if (this.#dwells.get(connectionId)?.timer !== timer) return;
          this.#dwells.delete(connectionId);
          this.#settle(threadId);
        }, this.dwellMs);
        timer.unref?.();
        this.#dwells.set(connectionId, { threadId, timer });
      }
    }
    // Input typed on any client is intent: a thread waiting for its dwell prepares at once.
    for (const [waiting, dwell] of this.#dwells) {
      if (this.hasReportedInput(dwell.threadId)) { this.#cancelDwell(waiting); this.#settle(dwell.threadId); }
    }
    if (threadId !== null) this.#refresh(threadId);
  }

  #settle(threadId: ThreadId): void {
    if (this.#closed || this.#core.stopping || !this.viewed(threadId)) return;
    this.#settled.add(threadId);
    for (const [connectionId, dwell] of this.#dwells) if (dwell.threadId === threadId) this.#cancelDwell(connectionId);
    this.#refresh(threadId);
  }

  #cancelDwell(connectionId: string): void {
    const dwell = this.#dwells.get(connectionId);
    if (!dwell) return;
    clearTimeout(dwell.timer);
    this.#dwells.delete(connectionId);
  }

  disconnect(connectionId: string): void {
    this.set(connectionId, null, [], false);
    this.#inputReports.delete(connectionId);
  }

  viewed(threadId: ThreadId): boolean {
    return [...this.#viewers.values()].includes(threadId);
  }

  /**
   * Until when someone counts as looking at the thread on one of their
   * clients, or 0: push about it would only repeat what the screen shows.
   */
  attendedUntil(threadId: ThreadId): number {
    const now = Date.now();
    let until = 0;
    for (const [connectionId, lease] of this.#attention) {
      if (lease.until <= now) this.#attention.delete(connectionId);
      else if (lease.threadId === threadId) until = Math.max(until, lease.until);
    }
    return until;
  }

  attended(threadId: ThreadId): boolean { return this.attendedUntil(threadId) > 0; }

  /** Hears every report once the core has taken it in, and every disconnection as a report of nothing. */
  onAttention(listener: (report: AttentionReport) => void): () => void {
    this.#attentionListeners.add(listener);
    return () => this.#attentionListeners.delete(listener);
  }

  /**
   * An attentive report renews the connection's lease; any other ends it at
   * once. A page left alone past `ATTENTION_IDLE_MS` is not believed, whatever
   * it says.
   */
  #attend(connectionId: string, threadId: ThreadId | null, attentive: boolean, idleMs: number | undefined): void {
    const now = Date.now();
    if (attentive && threadId !== null && (idleMs === undefined || idleMs < ATTENTION_IDLE_MS)) {
      this.#attention.set(connectionId, { threadId, until: now + ATTENTION_LEASE_MS });
    } else this.#attention.delete(connectionId);
    const report = { threadId, activeAt: idleMs === undefined || threadId === null ? null : now - idleMs };
    for (const listener of this.#attentionListeners) listener(report);
  }

  hasProtectedInput(threadId: ThreadId): boolean {
    return this.#protectAll.size > 0 || this.hasReportedInput(threadId);
  }

  /**
   * Input a client named on this thread. A client that cannot read its drafts
   * protects every thread for automatic passes, but it names none.
   */
  hasReportedInput(threadId: ThreadId): boolean {
    for (const ids of this.#protectedInputs.values()) if (ids.has(threadId)) return true;
    return false;
  }

  #refresh(threadId: ThreadId): void {
    if (this.#closed || this.#core.stopping || !this.viewed(threadId)) return;
    const thread = this.#core.journal.getThread(threadId);
    if (!thread || thread.archived) {
      setThreadViewed(threadId, false);
      this.#prepared.delete(threadId);
      return;
    }
    setThreadViewed(threadId, true);
    if (!this.#settled.has(threadId) || threadActive(thread.status)) return;
    const key = JSON.stringify([thread.providerId, thread.accountId, thread.selectionVersion, thread.sessionGeneration, thread.cwd, thread.sessionResumeAt]);
    const previous = this.#prepared.get(threadId);
    if (previous?.pending || previous?.key === key) return;
    const entry = { key, pending: true };
    this.#prepared.set(threadId, entry);
    void this.prepare(threadId).catch(error => {
      this.#core.log('warn', `preparing the visible conversation failed: ${logMessageOf(error)}`, { source: thread.providerId, event: 'provider.prepareFailed', threadId });
    }).finally(() => {
      entry.pending = false;
      if (this.#closed || this.#core.stopping || !this.viewed(threadId) || this.#core.journal.getThread(threadId)?.archived !== false) setThreadViewed(threadId, false);
      else if (this.#prepared.get(threadId) === entry) this.#refresh(threadId);
    });
  }

  markStale(threadId: ThreadId): void {
    this.#stale.add(threadId);
  }

  /** True once for a thread whose warm agent a reload's put-back left on the PATH no client was told of. */
  takeStale(threadId: ThreadId): boolean {
    return this.#stale.delete(threadId);
  }

  private async prepare(threadId: ThreadId): Promise<void> {
    // Warmed under the setup the clients were told of.
    while (!this.#core.providers.isPublished()) await this.#core.providers.published();
    const thread = this.#core.threads.require(threadId);
    const provider = this.#core.providers.require(thread.providerId);
    const driver = getDriver(provider.protocol);
    if (!driver.prepare || this.#core.plugins.blocksAccount(thread.accountId)) return;
    // A removed account leaves nothing to warm until the user picks another.
    if (this.#core.journal.getAccount(thread.accountId) === null) return;
    const account = this.#core.accounts.require(thread.accountId);
    assertDriverRunnable(provider.protocol, this.#core.providers.summary(provider.id), account);
    if (!await stat(thread.cwd).then(value => value.isDirectory(), () => false)) return;
    if (this.#closed || this.#core.stopping || !this.viewed(threadId)) return;
    const latest = this.#core.threads.require(threadId);
    if (latest.selectionVersion !== thread.selectionVersion || latest.sessionGeneration !== thread.sessionGeneration || latest.archived) return;
    if (threadActive(latest.status)) return;
    const protection = this.#core.sharedAccess.execution.prepare(threadId);
    if (protection) await protection;
    // Started from the descriptor published now, and only while the agent and its account still run: a reload, the
    // agent turned off or the account removed during those waits. A reload that moves the agent's copy while it warms (its
    // PATH put back, or another copy named) leaves nothing warm of the old one, and nothing stays warm of an agent
    // turned off meanwhile.
    while (!this.#core.providers.isPublished()) await this.#core.providers.published();
    const ready = this.#core.threads.require(threadId);
    const moved = this.#core.providers.copiesMoved(ready.providerId);
    if (ready.selectionVersion !== latest.selectionVersion || ready.sessionGeneration !== latest.sessionGeneration || ready.archived || threadActive(ready.status)) return;
    const current = this.#core.providers.get(ready.providerId);
    if (current?.protocol !== provider.protocol || this.#closed || this.#core.stopping) return;
    if (this.#core.plugins.blocksAccount(ready.accountId) || this.#core.journal.getAccount(ready.accountId) === null) return;
    const off = (): boolean => this.#core.providers.summary(current.id)?.enabled !== true;
    if (off()) return;
    assertDriverRunnable(current.protocol, this.#core.providers.summary(current.id), account);
    try {
      await driver.prepare(this.#core.threads.contexts.makeSessionContext(ready, current, account));
    } finally {
      if (this.#core.providers.copiesMoved(ready.providerId) !== moved || off()) {
        const now = this.#core.journal.getThread(threadId);
        if (now?.status !== undefined && threadActive(now.status)) this.#stale.add(threadId);
        else releaseMoved(threadId);
      }
    }
  }

  close(): void {
    if (this.#closed) return;
    this.#closed = true;
    this.#unlisten();
    for (const threadId of new Set(this.#viewers.values())) setThreadViewed(threadId, false);
    this.#viewers.clear();
    this.#protectedInputs.clear();
    this.#protectAll.clear();
    this.#inputReports.clear();
    this.#prepared.clear();
    this.#settled.clear();
    for (const dwell of this.#dwells.values()) clearTimeout(dwell.timer);
    this.#dwells.clear();
    this.#attention.clear();
    this.#attentionListeners.clear();
  }
}
