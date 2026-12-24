import type { ProviderId, ThreadId, ThreadRetry, ThreadSummary, Turn, TurnId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { assertDriverRunnable, getDriver, releaseThread } from '../drivers/index.ts';
import type { TurnHandle, TurnResult } from '../drivers/types.ts';
import { prepareAnswerImages } from '../answer-images.ts';
import { journalLocked, messageOf, refused, RpcFailure } from '../errors.ts';
import { logMessageOf } from '../log-errors.ts';
import { reportSettlementError, settleTurn } from './turn-settlement.ts';
import type { ThreadStore } from '../threads.ts';
import { withLoad } from './records.ts';
import { markRunning } from './lifecycle.ts';
import { STOP_DEADLINE, TurnAttempts, type TurnAttemptState } from './turn-attempts.ts';
import { stderrTail } from '../drivers/stderr-tail.ts';
import { turnSwitch } from './switch-notice.ts';
import { writeTurnError } from './turn-error.ts';
import { folderBack, folderPresent, markFolderGone, restoreThreadCwd, ThreadCwdGone } from './cwd.ts';
import { abortable } from '../abortable.ts';
import { remoteWorkflow } from '../delegation/remote-wire.ts';
import { stageComposerResult } from '../delegation/composer-results.ts';
import type { QueuedInputOutcome } from './handoff.ts';
import { NO_SUMMARY, type SummaryOutcome } from './summary-compact.ts';

export { STOP_DEADLINE } from './turn-attempts.ts';

/**
 * One turn from the scheduler to its end: the driver started and awaited,
 * a lost session retried once on a fresh one, a stop that the agent
 * ignores ended by the deadline, and what the finished turn leaves behind.
 */
export class TurnRunner {
  readonly #attempts: TurnAttempts;
  readonly handles: TurnAttempts['handles'];
  readonly catalogs: TurnAttempts['catalogs'];
  readonly steering: Pick<TurnAttempts['steering'], 'has' | 'size'>;
  /**
   * Standalone messages inserted during a running answer, with their timestamps.
   * The turn's emitter starts its next segment after the latest one.
   */
  readonly answerAfter = new Map<TurnId, number>();

  readonly #core: Core;

  constructor(core: Core, private readonly threads: ThreadStore) {
    this.#core = core;
    this.#attempts = new TurnAttempts(core, threads);
    this.handles = this.#attempts.handles;
    this.catalogs = this.#attempts.catalogs;
    this.steering = this.#attempts.steering;
  }

  beginSteering(threadId: ThreadId, handle: TurnHandle) {
    return this.#attempts.beginSteering(threadId, handle);
  }

  /** Mail is a timeline boundary even when the provider has not accepted it yet. */
  noteMail(threadId: ThreadId, at: number, turnId?: TurnId): void {
    const turn = this.#core.journal.runningTurn(threadId);
    if (turn && (turnId === undefined || turn.id === turnId)) this.answerAfter.set(turn.id, Math.max(at, this.answerAfter.get(turn.id) ?? 0));
  }

  /** Asks a running turn to pause at its next tool boundary for an agent update. False when the thread runs no turn. */
  requestPause(threadId: ThreadId, providerId: ProviderId): boolean {
    return this.#attempts.requestPause(threadId, providerId);
  }

  /** Withdraws a pause not yet taken. */
  cancelPause(threadId: ThreadId): void {
    this.#attempts.cancelPause(threadId);
  }

  /** The capacity retry the thread's turn waits for, or null. */
  retryOf(threadId: ThreadId): ThreadRetry | null {
    return this.#attempts.retryOf(threadId);
  }

  /** Gives up a capacity retry: the turn fails with the refusal. False when none waits. */
  cancelRetry(threadId: ThreadId): boolean {
    return this.#attempts.cancelRetry(threadId);
  }

  /** True while the thread's turn waits for its agent's update. */
  isPaused(threadId: ThreadId): boolean {
    return this.#attempts.isPaused(threadId);
  }

  /** What a saved selection means for the turn that is running: its mode, its effort and its speed. */
  selectionChanged(before: ThreadSummary, next: ThreadSummary): void {
    this.#attempts.selectionChanged(before, next);
  }

  /**
   * A wake whose letters cannot cross stops and puts them back in the inbox: a refusal is that
   * ordinary stop, a fault also reaches the scheduler's error log.
   */
  private prepareWake(turnId: TurnId, threadId: ThreadId): boolean {
    try { return this.#core.coordination.prepareWake(threadId, turnId); } catch (error) {
      if (error instanceof RpcFailure) return false;
      // The scheduler starts it again.
      if (journalLocked(error)) throw error;
      this.threads.markQueuedStopped(turnId);
      throw error;
    }
  }

  /** A held journal lock puts a start off: the turn, still queued, begins once the lock is gone, unless a Stop comes first. */
  async #beginLater(state: TurnAttemptState, begin: () => void): Promise<void> {
    const { signal } = state.stop;
    const { promise, resolve, reject } = Promise.withResolvers<void>();
    signal.addEventListener('abort', () => resolve(), { once: true });
    this.#core.journal.unattended.run('turn start', () => {
      if (signal.aborted) return;
      try { begin(); resolve(); }
      catch (error) {
        if (journalLocked(error)) throw error;
        reject(error);
      }
    });
    await promise;
    signal.throwIfAborted();
  }

  async runTurn(turnId: TurnId, threadId: ThreadId): Promise<void> {
    const queued = this.#core.journal.getTurn(turnId);
    const selected = this.#core.journal.getThread(threadId);
    if (queued === null || selected === null) return;
    // A Stop committed while it waited holds even when its cleanup failed before the scheduler let the turn go; first, as preparing updates letters.
    if (this.#core.journal.stopRequested(turnId) || !this.#core.delegation.prepareTurn(queued)) {
      this.threads.markQueuedStopped(turnId);
      return;
    }
    if (queued.execution?.operation === 'coordination' && !this.prepareWake(turnId, threadId)) {
      this.threads.markQueuedStopped(turnId);
      return;
    }
    // A usage limit resume stays queued through its preparation, up to its launch guard (`#quotaLaunch`).
    const quota = this.threads.limitResumes.claim(queued);
    const state: TurnAttemptState = {
      threadId, turnId,
      stop: new AbortController(), finishing: false,
      thread: { ...selected, ...queued.execution, permissionMode: selected.permissionMode },
      running: quota ? { ...queued } : { ...queued, status: 'running', startedAt: Date.now() },
    };
    // What changed since the transcript last stated a selection: the turn's divider (`threads/switch-notice.ts`).
    const switched = turnSwitch(this.#core, state.running);
    if (switched) state.running.switched = switched;
    const permissions = this.#attempts.open(state);

    let result: TurnResult;
    // When the agent answered, before the settlement: a usage limit's reset is compared with it (`LimitResumes`),
    // not with the end of the settlement, which a file checkpoint can hold past a reset still ahead then.
    let answeredAt: number | undefined;
    let started = false;
    /** A quota resume stopped before its launch: still queued, never settled as a run. */
    let unlaunched = false;
    // Commit the running state before a driver can spawn or stream output.
    const begin = (): void => {
      // In place: a quota resume's context, prepared while it was queued, holds this object.
      state.running.status = 'running';
      state.running.startedAt = Date.now();
      this.threads.progress.begin(threadId, turnId);
      this.#core.bus.afterCommit(() => this.#core.journal.db.transaction(() => {
        this.#core.journal.append({ type: 'turn.started', threadId, version: 1, payload: state.running }, () => {
          this.#core.journal.putTurn(state.running);
        });
        this.#core.bus.emit('turn.started', state.running);
        markRunning(this.#core, threadId);
      })());
      started = true;
    };
    try {
      if (quota) state.quota = this.#quotaLaunch(state, queued, quota, begin);
      else {
        try { begin(); }
        catch (error) {
          if (!journalLocked(error)) throw error;
          await this.#beginLater(state, begin);
        }
      }
      // A delegated agent with a worktree of its own: made from its parent's HEAD before the agent starts in it.
      const entering = this.#core.delegation.worktrees.enter(threadId, () => {
        if (state.stop.signal.aborted) throw refused('worktree preparation was stopped');
      });
      if (entering) { if (state.quota) state.quota.waited = true; await entering; }
      // Turns Boite starts by itself (a subagent's result, a resume) skip `turns.start`, which does this too.
      else {
        const restoring = restoreThreadCwd(this.#core, state.thread);
        if (restoring) { if (state.quota) state.quota.waited = true; await restoring; }
      }
      // The folder is there: a wait for its recovery recorded by an earlier turn ends.
      folderBack(this.#core, threadId);
      // Any conversation in a checkout under its project's .boite, perhaps made by an older core, gets the marker.
      const project = state.thread.projectId === null ? null : this.#core.journal.getProject(state.thread.projectId);
      if (project !== null) this.#core.worktrees.markReused(project, state.thread.cwd);
      this.#core.workforce.resident.assertThreadRoute(threadId, state.thread);
      const provider = this.#core.providers.require(state.thread.providerId);
      const account = this.#core.accounts.require(state.thread.accountId);
      assertDriverRunnable(provider.protocol, this.#core.providers.summary(provider.id), account);
      const driver = getDriver(provider.protocol);
      result = await this.#attempts.run(queued, state, { provider, account, driver }, permissions);
      answeredAt = Date.now();
      if (state.running.execution?.operation === 'coordination' && result.status === 'done') this.#core.coordination.submitted(threadId, turnId);
    } catch (error) {
      unlaunched = quota !== null && !started && state.stop.signal.aborted;
      result = state.stop.signal.aborted
        ? { status: 'stopped', sessionId: state.thread.sessionId, usage: null }
        : { status: 'error', sessionId: state.thread.sessionId, usage: null, error: messageOf(error), diagnosticError: logMessageOf(error) };
    } finally {
      state.finishing = true;
      try { this.#attempts.finishAttempts(threadId); }
      catch (error) { reportSettlementError(this.#core, threadId, turnId, 'attempt cleanup', error); }
      this.answerAfter.delete(turnId);
    }
    // A compaction by summary: an answer without one compacted nothing (`threads/summary-compact.ts`).
    const collected = this.threads.summaryCompaction.take(turnId);
    if (collected !== null && result.status === 'done' && !collected.summary) {
      result = { ...result, status: 'error', error: NO_SUMMARY };
    }
    const summary: SummaryOutcome | undefined = collected?.summary ? collected : undefined;

    // Stopped before its launch, a quota resume is still queued: carried by a
    // handoff or shutdown unless a durable Stop overrides it, else stopped
    // once as a queued turn. Its preparation's checkpoint closes either way.
    if (unlaunched) {
      const carried = this.#cutByRestart(state);
      if (!this.#core.journal.isClosed()) {
        try { await this.#finishCheckpoint(state); }
        catch (error) { reportSettlementError(this.#core, threadId, turnId, 'checkpoint', error); }
        if (!carried) this.threads.markQueuedStopped(turnId);
      }
      this.#attempts.close(threadId);
      return;
    }

    const { thread, running } = state;
    const queuedInput = result.queuedInputCancelled && result.sessionId !== null
      ? { queuedInputSession: result.sessionId }
      : result.queuedInputInterrupted ? { queuedInputInterrupted: true as const } : undefined;
    const outcome = result.status === 'done' && result.queuedInputCompleted
      ? { queuedInputInterrupted: true as const, queuedInputCompleted: true as const } : queuedInput;
    const accounting = { usage: result.usage, sessionId: result.sessionId ?? undefined, cwd: thread.cwd };
    const handoffOutcome: QueuedInputOutcome | undefined = outcome && { ...outcome, ...accounting };
    // The handoff can expire while a filesystem check or checkpoint is still pending.
    if (running.execution && handoffOutcome) this.threads.handoff.recordQueuedInputOutcome(turnId, handoffOutcome);
    if (result.status === 'stopped') this.threads.handoff.recordStoppedResult(running, accounting);

    // Read after the failure, so a turn that starts well never waits on the disk.
    if (result.status === 'error' && !result.refusal && !(await folderPresent(state.thread.cwd))) {
      const gone = new ThreadCwdGone(threadId, state.thread.cwd);
      result = { ...result, error: gone.message, diagnosticError: `${gone.message}; the agent said: ${result.diagnosticError ?? result.error ?? 'nothing'}`, cwdGone: true };
      // The thread waits for someone to choose where it goes on: each later turn would fail the same way.
      try { await markFolderGone(this.#core, threadId, turnId); }
      catch (error) { reportSettlementError(this.#core, threadId, turnId, 'missing folder', error); }
    }
    if (!this.#core.journal.isClosed()) {
      // A failure no driver wrote (route check, worktree, checkpoint, preparation) still says why, else the turn only reads "failed". A gone folder has its own notice.
      if ((started || quota) && result.status === 'error' && !result.cwdGone && !this.#saidWhy(threadId, turnId)) {
        try { writeTurnError(this.#core, running, result.error ?? 'unknown error'); }
        catch (error) { reportSettlementError(this.#core, threadId, turnId, 'error message', error); }
      }
      try { await this.#finishCheckpoint(state); }
      catch (error) { reportSettlementError(this.#core, threadId, turnId, 'checkpoint', error); }
    }
    const remoteParent = this.#core.delegation.remote.parentOf(threadId);
    let gallery: Awaited<ReturnType<typeof prepareAnswerImages>>;
    if (result.status === 'done' && !summary && !remoteParent && !thread.incognito && !thread.parentThreadId
      && !thread.councilId && !this.#core.journal.isClosed()) {
      try { gallery = await prepareAnswerImages(this.#core, running); }
      catch (error) { reportSettlementError(this.#core, threadId, turnId, 'answer images', error); }
    }
    const finished: Turn = {
      ...running,
      status: result.status === 'done' ? 'done' : result.status,
      finishedAt: Date.now(),
      usage: result.usage,
      error: result.error ?? null,
      ...(running.execution && queuedInput ? { execution: { ...running.execution, ...queuedInput } } : {}),
      ...(result.checkpoint ? { checkpoint: result.checkpoint } : {}),
      ...(result.agentTotals ? { agentTotals: result.agentTotals } : {}),
    };
    const keepalive = queued.execution?.operation === 'keepalive';
    const mayResumeLimit = !keepalive && !queued.execution?.backgroundRecovery;
    const child = !!thread.parentThreadId || (remoteParent !== undefined && !remoteWorkflow(remoteParent));
    const planChild = child && result.status === 'error' && !result.queuedInputInterrupted && mayResumeLimit && result.refusal?.kind === 'usage-limit'
      ? await this.threads.limitResumes.prepareChild(thread, finished, { ...result.refusal, reportedAt: answeredAt }, state.stop.signal) : undefined;
    // A quota resume refused before its agent, or before a later attempt: its parent's result commits with the failure, for the results recovery to send.
    const stageResult = child && quota && (!started || state.quota?.refused) && result.status === 'error' ? () => stageComposerResult(this.#core, finished) : undefined;
    const settlement = { queued, running, thread, result, started, finished, stageResume: planChild, stageImages: gallery?.stage, stageResult, backgroundLossSent: state.backgroundLossSent, summary };
    const completion = await settleTurn(this.#core, settlement).finally(() => {
      if (handoffOutcome) this.threads.handoff.releaseQueuedInputOutcome(turnId);
      this.#attempts.close(threadId);
      return gallery?.discard();
    });
    // No in-memory events or after-finish effects run before the transaction
    // commits. Even a failure in the thread write cannot publish completion twice.
    if (completion === null) {
      // An abandoned result still owns its old progress, but a newer turn does not.
      if (!this.#core.journal.isClosed()) this.threads.progress.end(threadId, turnId);
      return;
    }
    result = settlement.result;
    const { sameSession, threadOwned } = completion;
    let { next } = completion;
    this.threads.progress.end(threadId, turnId);
    if (threadOwned) {
      try {
        this.threads.cards.clearPermissionsOf(threadId);
        this.threads.cards.clearQuestionsOf(threadId);
      } catch (error) { reportSettlementError(this.#core, threadId, turnId, 'card cleanup', error); }
    }
    const queuedInputInterrupted = result.queuedInputInterrupted === true;
    const limit = result.status === 'error' && !queuedInputInterrupted && mayResumeLimit && result.refusal?.kind === 'usage-limit' ? { ...result.refusal, reportedAt: answeredAt } : null;
    this.#core.bus.emit('turn.finished', finished);
    if (result.status === 'error') {
      this.#core.log('error', `turn ${turnId} failed: ${result.diagnosticError ?? result.error ?? 'unknown error'}`, { source: thread.providerId, event: 'turn.failed', threadId, turnId });
      // The agent's own last words are usually the cause; provider output is otherwise never persisted.
      // Only this turn's: a quick retry must not blame the previous turn's lines on it.
      // After settlement: a diagnostic failure must not skip the moves, wakes and flushes below.
      try {
        const tail = stderrTail(threadId, undefined, undefined, running.startedAt ?? 0);
        if (tail !== null) this.#core.logs.warn(`The agent's last ${tail.length} characters on stderr before turn ${turnId} failed are in data.stderrTail and stay on this machine`, { source: thread.providerId, event: 'turn.failed.stderr', threadId, turnId, data: { stderrTail: tail } });
      } catch { /* the turn's own record above already says it failed */ }
    }
    if (!next) return;
    if (!threadOwned) {
      // This completion still belongs to its parent, even if the child thread
      // now names a newer execution. Do not run work against that execution.
      await this.threads.spawns.sendResult(threadId);
      return;
    }
    if (next.archived) releaseThread(threadId);
    // Expose the interrupted turn before any asynchronous work can let the user
    // change the selection or stop it. Reading the reset can finish later.
    if (limit && !child && !next.archived) {
      const failed = next;
      this.#core.journal.unattended.run('usage limit', () => {
        void this.threads.limitResumes.turnFailed(failed, finished, limit).catch(error => this.#core.log('warn', `thread ${threadId}: its usage limit was not recorded: ${messageOf(error)}`));
      });
    }
    this.#core.bus.emit('thread.updated', withLoad(this.#core, next));
    // After committed events, before any wake. A changed picker belongs to the next turn.
    if (this.threads.agentState.models.finished(threadId)) next = this.threads.require(threadId);
    await this.threads.machineMoves.applyWaiting(threadId);
    if (this.threads.machineMoves.blocked(threadId)) return;
    // A move the agent asked for during the turn happens now that no process
    // works in the old folder, before any wake or held answer starts the next.
    await this.threads.moves.applyWaiting(threadId);
    // Done the agent asked for during the turn, now that its answer is written. A move asked in the same turn went first.
    this.threads.agentDone.applyWaiting(threadId);
    // A thread an agent started answers it before a failure pauses its coordination.
    await this.threads.spawns.sendResult(threadId);
    // A Stop pauses coordination until the user's next message. Failures and queued follow-ups leave it available.
    // A keepalive was only waiting, and a restart or shutdown is no Stop of the user's.
    if (result.status === 'stopped' && !keepalive && !this.#cutByRestart(state) && !result.queuedInputCancelled && !queuedInputInterrupted) this.#core.coordination.pause(threadId);
    // Any other stop before the answer resumes by itself, twice in a row at most (`threads/auto-continue.ts`).
    this.threads.autoContinue.turnFinished(next, finished, result);
    if (result.status === 'done' && sameSession && !queued.execution?.operation) this.threads.titles.autoRefine(threadId);
    // Compaction plans from the conversation's own turns; a keepalive is not one.
    if (sameSession && !keepalive) this.threads.autoCompact.turnFinished(next, finished);
    if (sameSession) this.threads.cacheKeepalive.turnFinished(next, finished);
    if (sameSession) this.threads.accountSessions.turnFinished(next, finished);
    // The settlement moved the thread to a fresh session: the old one's process and plans go.
    if (summary) this.threads.summaryCompaction.applied(threadId, summary);
    // A mochi's new conversation asked during the turn (`agents/new-session.ts`): last of what reads the
    // session this turn ended on, before a wake or held answer starts the next turn on a fresh one.
    this.#core.workforce.newSessions.applyWaiting(threadId, turnId);
    const { pendingWakes } = this.threads.deferred;
    if (next.archived) pendingWakes.delete(threadId);
    // First, so the output the agent wrote by itself goes before any held answer.
    else if (pendingWakes.has(threadId)) setTimeout(() => this.threads.deferred.wakePending(threadId), 0);
    // Answers that came in while this turn could not take them go out now. A
    // stopped or failed turn keeps them for the next prompt the user sends.
    if (result.status === 'done' && !next.archived && this.threads.deferred.deferredAnswers.has(threadId)) {
      setTimeout(() => this.#core.journal.unattended.run('held answers', () => this.threads.deferred.flushDeferred(threadId)), 0);
    }
  }

  /**
   * The launch guard of a quota resume (`TurnAttempts.run`), the turn still
   * queued through its preparation. `authorize`, once the preparation is
   * done (history images included), keeps the room of an admission proof
   * taken in the same tick that still stands, asks a remote parent again if
   * the preparation waited, and otherwise reads and asks again; it keeps the
   * proof it accepted. `start`, synchronous, in the step that then builds the
   * context and starts the driver, refuses a proof changed since, or carries
   * a turn a handoff or shutdown took over, and otherwise commits it running.
   *
   * Every later attempt of the same running turn (a capacity retry, a lost
   * session) goes by the proof accepted last: one that still stands, with no
   * newer reading against it, goes on with no read or question; any other
   * confirms room again, never on a reset, and asks a remote parent again,
   * then is checked once more right before the driver. A refusal there ends
   * the turn, its result owed as for a refusal before its first launch.
   */
  #quotaLaunch(state: TurnAttemptState, queued: Turn, claim: { proof?: string }, begin: () => void): NonNullable<TurnAttemptState['quota']> {
    const limits = this.threads.limitResumes;
    const { threadId, turnId } = state;
    let accepted: string | undefined;
    const refuse = (reason: string) => {
      if (!launch.queued) launch.refused = true;
      return refused(reason, { threadId, turnId });
    };
    const launch: NonNullable<TurnAttemptState['quota']> = {
      waited: false, queued: true, refused: false,
      authorize: async () => {
        if (!launch.queued && accepted !== undefined && limits.launchRefusal(state.thread, queued, accepted) === null) return;
        const outcome = await limits.authorize(state.thread, queued, launch.queued ? claim : {}, launch.queued ? launch.waited : true, state.stop.signal, !launch.queued);
        if ('refusal' in outcome) throw refuse(outcome.refusal);
        accepted = outcome.proof;
      },
      start: () => {
        state.stop.signal.throwIfAborted();
        if (!launch.queued) {
          const refusal = limits.launchRefusal(state.thread, queued, accepted!);
          if (refusal !== null) throw refuse(refusal);
          return;
        }
        // A handoff or shutdown begun during the guard's reads has the turn as queued: it goes on with the next core.
        if (this.#core.stopping || this.#core.draining || this.threads.handoff.active) {
          state.stopReason = 'restart';
          state.stop.abort(new Error('the restart handoff took the turn over before it started'));
          state.stop.signal.throwIfAborted();
        }
        // Settled meanwhile by someone else (a Stop, a discard): it is no longer this run's to start.
        if (this.#core.journal.getTurn(turnId)?.status !== 'queued') {
          state.stop.abort(new Error('the queued turn was settled before it started'));
          state.stop.signal.throwIfAborted();
        }
        const refusal = accepted === undefined ? 'the resume was not authorized' : limits.launchRefusal(state.thread, queued, accepted);
        if (refusal !== null) throw refused(refusal, { threadId, turnId });
        begin();
        launch.queued = false;
      },
    };
    return launch;
  }

  /** The core stopped this turn to restart or close, and no Stop of the user's came on top. */
  #cutByRestart(state: TurnAttemptState): boolean {
    return (state.stopReason === 'restart' || this.#core.stopping || this.#core.draining) && !this.#core.journal.stopRequested(state.turnId);
  }

  stopRunning(threadId: ThreadId, reason?: 'restart'): boolean {
    return this.#attempts.stopRunning(threadId, reason);
  }

  async #finishCheckpoint(state: TurnAttemptState): Promise<void> {
    const { stop, threadId, turnId } = state;
    const capture = new AbortController();
    const checkpoint = this.threads.codeCheckpoints.end(turnId, capture.signal);
    if (!checkpoint) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const onStop = () => {
      timer = setTimeout(() => capture.abort(new Error('file checkpoint did not finish within the Stop deadline')), STOP_DEADLINE.forceMs);
    };
    if (stop.signal.aborted) onStop();
    else stop.signal.addEventListener('abort', onStop, { once: true });
    try { await abortable(checkpoint, capture.signal); }
    catch (error) {
      if (!capture.signal.aborted) throw error;
      this.#core.logs.warn(messageOf(error), { source: 'turns', event: 'turn.checkpoint.stop-timeout', threadId, turnId });
    } finally {
      clearTimeout(timer);
      stop.signal.removeEventListener('abort', onStop);
    }
  }

  /** Whether the turn's transcript already holds an error part, as a driver writes one. */
  #saidWhy(threadId: ThreadId, turnId: TurnId): boolean {
    for (const message of this.#core.journal.walkTurnMessages(threadId, turnId, { blobs: false })) {
      if (message.parts.some(part => part.type === 'error')) return true;
    }
    return false;
  }
}
