import { turnIsNews, type ThreadId, type ThreadSummary, type Turn, type TurnId } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { TurnResult } from '../drivers/types.ts';
import { logMessageOf } from '../log-errors.ts';
import { promptCacheOf } from '../prompt-cache.ts';
import { withLoad } from './records.ts';
import { closeTurnWait } from '../journal/turn-rows.ts';
import { restingStatus } from './lifecycle.ts';
import { brainContextEnded } from './brain-context.ts';
import { coordinationGuideEnded } from './coordination-context.ts';
import type { SummaryOutcome } from './summary-compact.ts';

interface Settlement {
  queued: Turn;
  running: Turn;
  finished: Turn;
  thread: ThreadSummary;
  result: TurnResult;
  started: boolean;
  stageResume?: () => (() => void) | undefined;
  /** Background loss notices the agent received during this turn. */
  backgroundLossSent?: ReadonlySet<string>;
  /** A failed turn's result owed to its parent, staged with its terminal write (a quota resume refused before an attempt), unless a resume was planned. */
  stageResult?: () => void;
  stageImages?: () => void;
  /** The summary a compact turn wrote in place of a native compaction (`threads/summary-compact.ts`). */
  summary?: SummaryOutcome;
}
interface Completion { next: ThreadSummary | null; sameSession: boolean; threadOwned: boolean }

/** How a turn came to close: its runner settled it, it never started, or a restarted core closes what the last one left. */
export type TurnClose = 'settled' | 'never-started' | 'crashed' | 'handed-over' | 'user-stop';

/** Explicit Stop survives the gap between its acknowledgement and native settlement. */
export function userStopResultKey(turnId: TurnId): string { return `turn-user-stop-result:${turnId}`; }

interface Finished { thread: ThreadSummary | null; owned: boolean; toolsClosed: number }

/**
 * The one writer of a closed turn, inside the caller's transaction: tools the
 * turn left running close as failed, the turn row is written, and the thread
 * rests in the status the turn leaves (`restingStatus`). A newer queued or
 * running turn keeps ownership of the thread status. `patch` adds what only
 * the caller knows to the thread row, such as the session a settled turn ended in.
 * Events go out once the caller committed (`announceFinished`).
 */
export function finishTurn(core: Core, finished: Turn, cause: TurnClose, patch?: (current: ThreadSummary) => ThreadSummary): Finished {
  const threadId = finished.threadId;
  const toolsClosed = finished.status !== 'done' ? closeTools(core, threadId, finished.id) : 0;
  const type = cause !== 'settled' && finished.status === 'stopped' ? 'turn.stopped' : 'turn.finished';
  // A wait still open ends with the turn, a restarted core's close included: it was the user's time, not the agent's.
  const waited = closeTurnWait(core.journal.db, finished.id, finished.finishedAt ?? Date.now());
  if (waited) finished.waited = waited;
  core.journal.append({ type, threadId, version: 1, payload: finished }, () => core.journal.putTurn(finished));
  // A Stop stays on the turn (`Journal.requestStop`): a handoff or a cut a failed write left continues none of it.
  if (finished.status === 'stopped' && finished.startedAt !== null) core.journal.deleteSetting(userStopResultKey(finished.id));
  // In the same transaction: the next turn knows whether the brain's instructions go again.
  brainContextEnded(core, finished);
  coordinationGuideEnded(core, finished);
  const current = core.journal.getThread(threadId);
  if (current === null) return { thread: null, owned: false, toolsClosed };
  const newer = core.journal.db.query("SELECT id FROM turns WHERE thread_id = ? AND id != ? AND status IN ('queued', 'running') LIMIT 1").get(threadId, finished.id);
  if (newer) return { thread: current, owned: false, toolsClosed };
  if (finished.status === 'done' && finished.execution?.operation !== 'compact' && finished.execution?.operation !== 'keepalive') {
    core.threads.agentState.backgroundHistory.checkpoint(threadId, finished.id);
  }
  const next: ThreadSummary = { ...(patch ? patch(current) : current), status: restingStatus(finished), updatedAt: Date.now() };
  core.journal.append({ type: 'thread.finished', threadId, version: 1, payload: next }, () => core.journal.putThread(next));
  return { thread: next, owned: true, toolsClosed };
}

/** Commit a provider result and its linked deliveries in the caller's transaction. */
export function finishProviderTurn(core: Core, finished: Turn, cause: 'settled' | 'handed-over', patch?: (current: ThreadSummary) => ThreadSummary): Finished {
  // A handoff settles before the agent runtime starts, without the wake's initial state.
  // For a live turn, recompute on every retry in case Stop superseded the answer.
  const report = cause === 'handed-over' ? 'notify' : core.agentRuntime.report(finished);
  finished.quiet = report === 'quiet' || undefined;
  if (finished.execution && (report === 'defer' || finished.execution.deferNotification)) {
    finished.execution = { ...finished.execution, deferNotification: report === 'defer' || undefined };
  }
  const done = finishTurn(core, finished, cause, current => ({
    ...(patch ? patch(current) : current),
    ...(!current.unread && turnIsNews(finished) && !core.subscribers.hasSubscribers(finished.threadId)
      ? { unread: true, firstUnreadMessageId: core.journal.db.query<{ id: string }, [string, string]>(
        "SELECT id FROM messages WHERE thread_id = ? AND turn_id = ? AND role = 'assistant' ORDER BY rowid LIMIT 1",
      ).get(finished.threadId, finished.id)?.id } : {}),
  }));
  core.delegation.submitted(finished.threadId, finished.id, finished.status === 'done');
  core.threads.spawns.stageResult(finished);
  return done;
}

/** Tells every client a turn closed outside a runner, once its transaction committed. */
export function announceFinished(core: Core, finished: Turn, { thread, owned }: Finished): void {
  core.bus.emit('turn.finished', finished);
  if (owned && thread) core.bus.emit('thread.updated', withLoad(core, thread));
}

/**
 * Finish an admitted turn before provider execution, including a held prompt. A turn that already left the queue is not this
 * writer's to close: a closed turn never transitions again. `stage` writes what the close owes (a parent's result) in its transaction.
 */
export function markQueuedStopped(core: Core, turnId: TurnId, stage?: (finished: Turn) => void): void {
  const turn = core.journal.getTurn(turnId);
  if (turn === null || turn.status !== 'queued') return;
  const next: Turn = { ...turn, status: 'stopped', queueHold: null, finishedAt: Date.now() };
  core.bus.afterCommit(() => {
    // The stop and the wake's letters going back to the inbox commit together.
    const done = core.journal.db.transaction(() => {
      const finished = finishTurn(core, next, 'never-started');
      if (turn.execution?.operation === 'coordination') core.coordination.queuedCancelled(turn.threadId, turn.id);
      stage?.(next);
      return finished;
    })();
    announceFinished(core, next, done);
  });
}

/**
 * A turn that ended without its tools ending: a stop that cut a call while the
 * agent was still typing or running it, a crashed agent, a core killed
 * mid-call. Nothing will ever answer those calls, so each card still marked
 * running is closed as failed. Left open, it keeps its spinner and its clock
 * ticking on a turn that is over, and reads as an agent still at work.
 */
export function closeTools(core: Core, threadId: ThreadId, turnId: TurnId): number {
  let closed = 0;
  // Read whole first: each close rewrites a row of the table being walked. Large
  // values stay in part_blobs until a running tool is found; only that part reads them back.
  for (const { id: messageId, parts } of [...core.journal.walkTurnMessages(threadId, turnId, { blobs: false })]) {
    parts.forEach((stored, partIndex) => {
      if (stored.type !== 'tool' || stored.status !== 'running') return;
      const part = core.journal.messagePart(messageId, partIndex)?.part;
      if (part?.type !== 'tool') return;
      closed += 1;
      const payload = { messageId, partIndex, part: { ...part, status: 'error' as const } };
      core.journal.append({ type: 'message.part', threadId, version: 1, payload }, () => core.journal.setMessagePart(messageId, partIndex, payload.part));
      core.bus.emit('message.part', { threadId, ...payload });
    });
  }
  return closed;
}

/** Compare the durable execution identity before writing a late provider result. */
function ownsTurn(owned: Turn | null, { queued, running, started }: Settlement): boolean {
  return sameTurnExecution(owned, started ? running : { ...running, status: 'queued', startedAt: queued.startedAt });
}

export function sameTurnExecution(owned: Turn | null, expected: Turn): boolean {
  if (!owned || owned.id !== expected.id || owned.threadId !== expected.threadId || owned.status !== expected.status
    || owned.startedAt !== expected.startedAt || owned.queuedAt !== expected.queuedAt) return false;
  return (['selectionVersion', 'providerId', 'accountId', 'sessionGeneration'] as const)
    .every(field => owned.execution?.[field] === expected.execution?.[field]);
}

/** A change of session or account prevents a late result from replacing it. */
export function matchesProviderSession(current: ThreadSummary, previous: Pick<ThreadSummary, 'sessionGeneration' | 'sessionId' | 'providerId' | 'accountId'>): boolean {
  return (current.sessionGeneration ?? 0) === (previous.sessionGeneration ?? 0)
    && current.sessionId === previous.sessionId && current.providerId === previous.providerId && current.accountId === previous.accountId;
}

/** The settled turn's row and its thread's: the session and the prompt cache it ended with. */
function finishThread(core: Core, { thread, finished, result, summary }: Settlement): Completion & { toolsClosed: number } {
  // A turn of the account the thread left: the session it saved there now ends with this turn.
  core.threads.accountSessions.settledElsewhere(finished, result.sessionId, thread.cwd);
  let sameSession = false;
  const done = finishProviderTurn(core, finished, 'settled', current => {
    // Changing the next picker does not grant this result access to the new session.
    sameSession = matchesProviderSession(current, thread);
    const sessionId = sameSession ? result.sessionId ?? current.sessionId : current.sessionId;
    const settled: ThreadSummary = {
      ...current, sessionId,
      sessionResumeAt: !sameSession ? current.sessionResumeAt : current.sessionResumeAt && sessionId === current.sessionId && sessionId === thread.sessionId ? current.sessionResumeAt : null,
      promptCache: sameSession ? promptCacheOf(result, thread, finished.finishedAt ?? Date.now(), current.promptCache ?? null) ?? current.promptCache ?? null : current.promptCache ?? null,
    };
    // A summary written on the session the thread still runs replaces it, in this write.
    return summary && sameSession && finished.status === 'done' ? core.threads.summaryCompaction.stage(finished, settled, summary) : settled;
  });
  return { next: done.thread, sameSession: done.owned && sameSession, threadOwned: done.owned, toolsClosed: done.toolsClosed };
}

export function reportSettlementError(core: Core, threadId: ThreadId, turnId: TurnId, phase: string, error: unknown): void {
  try {
    core.log('error', `turn ${turnId} settlement ${phase} failed: ${logMessageOf(error)}`, { source: 'scheduler', event: 'turn.settlement.retry', threadId, turnId });
  } catch { /* A diagnostic storage failure must not break persistence recovery. */ }
}

/** Retry local persistence only, retaining the scheduler slot and the original provider result. */
export async function settleTurn(core: Core, state: Settlement): Promise<Completion | null> {
  const { running, finished } = state;
  let retry = 0;
  const settleAt = performance.now();
  for (;;) {
    if (core.journal.isClosed()) return null;
    try {
      // releaseTurn drops its buffer after writing. Commit it independently so
      // a later terminal rollback cannot lose the streamed answer.
      core.journal.releaseTurn(running.id);
      // Logged once the transaction commits: a rollback must not leave a record of what did not
      // happen, and a diagnostic storage failure must not abort or retry the settlement.
      const notes: (() => void)[] = [];
      const settled = core.bus.afterCommit(() => core.journal.db.transaction(() => {
        const owned = core.journal.getTurn(running.id);
        if (!ownsTurn(owned, state)) {
          notes.push(() => core.logs.warn(`Turn result ${state.result.status} discarded: the journal holds the turn as ${owned?.status ?? 'missing'} with another execution, so a newer run owns it`, {
            source: 'turns', event: 'turn.settlement.abandoned', threadId: running.threadId, turnId: running.id, data: { result: state.result.status, journalStatus: owned?.status ?? null },
          }));
          return null;
        }
        // Stop can arrive after the driver has returned, even between persistence attempts.
        if (core.journal.stopRequested(running.id)) {
          const error = state.result.status === 'stopped' ? state.result.error : undefined;
          state.result = {
            ...state.result,
            status: 'stopped',
            error,
            queuedInputCancelled: undefined,
            queuedInputInterrupted: undefined,
            queuedInputCompleted: undefined,
          };
          finished.status = 'stopped';
          finished.error = error ?? null;
          finished.execution = running.execution;
        }
        // A driver can revise its usage after returning while the same execution is still settling.
        finished.usage = owned!.usage ?? finished.usage;
        // Only the answer that settles here clears them: a Stop or a rollback leaves them for the next prompt.
        const { result } = state;
        if (state.backgroundLossSent && finished.status === 'done' && !result.queuedInputCancelled && !result.queuedInputInterrupted) {
          core.threads.backgroundLosses.acknowledge(running.threadId, state.backgroundLossSent);
        }
        if (finished.status === 'done' && state.stageImages) {
          // Roll back a failed gallery with its events, then retry the turn without it.
          try { state.stageImages(); }
          catch (error) { delete state.stageImages; throw error; }
        }
        let announceResume: (() => void) | undefined;
        // Committed observers of tool and mail changes must already see the resume.
        if (state.stageResume) core.bus.whenCommitted(() => announceResume?.());
        const { toolsClosed, ...completion } = finishThread(core, state);
        // A resume planned in this write is the continuation: no result is owed for it.
        if (completion.threadOwned && finished.status === 'error') { announceResume = state.stageResume?.(); if (!announceResume) state.stageResult?.(); }
        if (toolsClosed > 0) notes.push(() => core.logs.info(`${toolsClosed} tool calls still running were marked failed because the turn ended ${state.result.status}`, { source: 'turns', event: 'turn.tools-closed', threadId: running.threadId, turnId: running.id, data: { tools: toolsClosed, status: state.result.status } }));
        const attempts = retry;
        if (attempts > 0) notes.push(() => core.logs.info(`Turn settled after ${attempts} failed persistence attempts`, { source: 'turns', event: 'turn.settlement.recovered', threadId: running.threadId, turnId: running.id, durationMs: performance.now() - settleAt, data: { retries: attempts } }));
        if (!completion.threadOwned) notes.push(() => core.logs.debug('Turn settled, but a newer turn owns the thread status', { source: 'turns', event: 'turn.settlement.not-owner', threadId: running.threadId, turnId: running.id }));
        return completion;
      })());
      for (const note of notes) {
        try { note(); } catch { /* A diagnostic storage failure must not break a committed settlement. */ }
      }
      return settled;
    } catch (error) {
      reportSettlementError(core, running.threadId, running.id, `persistence attempt ${++retry}`, error);
      // A restart handoff closes admission before it waits for terminal writes.
      if (core.draining || core.journal.isClosed()) return null;
      const delay = Math.min(100 * 2 ** Math.min(retry - 1, 6), 5000);
      const until = Date.now() + delay;
      while (Date.now() < until) {
        await new Promise<void>(resolve => setTimeout(resolve, Math.min(100, until - Date.now())));
        if (core.draining || core.journal.isClosed()) return null;
      }
    }
  }
}
