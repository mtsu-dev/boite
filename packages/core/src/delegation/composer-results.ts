import type { Turn } from '@boite/contracts';
import type { Core } from '../core.ts';
import { followUpEndKey, maintenanceTurn, pendingComposerFollowUp, pendingQuotaResume, taskTurn } from './completion.ts';
import { userStopKey } from '../threads/turn-settlement.ts';
import { RESTART_REQUEST, restartContinues } from './restart-cut.ts';
import { sentBack } from '../workflows/follow-up.ts';

const PREFIX = 'delegation-composer-result:';

/** Record the Stop and its result policy before its caller ends any live work. */
export function stageChildStop(core: Core, threadId: string, reportResult: boolean, coreOwned: boolean): Turn | null {
  const target = stopTarget(core, threadId);
  const turn = core.journal.runningTurn(threadId) ?? (target ? core.journal.getTurn(target) : null);
  if (turn?.status === 'running' || turn?.status === 'queued') {
    core.threads.handoff.recordUserStop(turn.id);
    if (!maintenanceTurn(turn) && (!coreOwned || sentBack(core, threadId, turn))) stageComposerResult(core, turn, reportResult);
  }
  const last = taskTurn(core, threadId);
  // A targeted Stop owes the result of a cut that was still waiting to resume, from its own cut or the general handoff.
  // Its marker commits with the result policy, so no admission continues the cut even if clearing it fails after this.
  if (last?.status === 'stopped' && restartContinues(core, last)) {
    core.threads.handoff.recordUserStop(last.id);
    stageComposerResult(core, last, reportResult);
    return last;
  }
  if (last && pendingQuotaResume(core, last)) {
    core.threads.handoff.recordUserStop(last.id);
    stageComposerResult(core, last, reportResult);
    return null; // Cancelling the plan settles this result.
  }
  if (!last || !pendingComposerFollowUp(core, last)) return null;
  stageComposerResult(core, last, reportResult);
  return last;
}

/** The turn a Stop of the thread ends: the scheduler's, else a restart continuation it never took (`turns.stop` `expectedTurnId` names the same one). */
export function stopTarget(core: Core, threadId: string): string | undefined {
  return core.scheduler.stopTarget(threadId) ?? unscheduledRestartTurn(core, threadId)?.id;
}

/** A continuation a restart admitted whose dispatch failed (`resumeRestartCuts`): queued, its receipt committed, in no scheduler queue. */
function unscheduledRestartTurn(core: Core, threadId: string): Turn | null {
  if (core.scheduler.stopTarget(threadId) !== undefined) return null;
  const row = core.journal.db.query(`SELECT t.id FROM turns t JOIN turn_requests r ON r.thread_id = t.thread_id AND r.turn_id = t.id
    WHERE t.thread_id = ? AND t.status = 'queued' AND json_extract(t.execution, '$.operation') = 'resume'
    AND instr(r.request_id, ?) = 1 ORDER BY t.rowid DESC LIMIT 1`)
    .get(threadId, RESTART_REQUEST) as { id: string } | null;
  return row ? core.journal.getTurn(row.id) : null;
}

/** A Stop of a conversation commits on that continuation before any cleanup, as on a running turn; a subagent's commits through `stageChildStop`. */
export function recordUnscheduledStop(core: Core, threadId: string): void {
  const turn = unscheduledRestartTurn(core, threadId);
  if (turn) core.threads.handoff.recordUserStop(turn.id);
}

/** Settles that continuation once its Stop committed: no queue holds it, so no scheduler stop does. Its `turn.finished` delivers the result once. */
export function stopUnscheduled(core: Core, threadId: string): boolean {
  const turn = unscheduledRestartTurn(core, threadId);
  if (turn === null || core.journal.getSetting(userStopKey(turn.id)) !== true) return false;
  core.threads.markQueuedStopped(turn.id);
  return true;
}

/** Mark the wait ended and keep the result deliverable across worktree cleanup and shutdown. */
export function stageComposerResult(core: Core, turn: Turn, reportResult = true): void {
  const parentId = core.journal.getThread(turn.threadId)?.parentThreadId;
  const config = parentId ? core.delegation.config(parentId) : null;
  const workflow = core.workflows.owns(turn.threadId);
  core.journal.db.transaction(() => {
    core.journal.setSetting(followUpEndKey(turn.threadId), turn.id);
    if ((!config || config.enabled) && (!workflow || sentBack(core, turn.threadId, turn))) {
      const key = `${PREFIX}${turn.id}`;
      // A team Stop suppresses new results and preserves a result already owed.
      if (reportResult || core.journal.getSetting(key) !== true) core.journal.setSetting(key, reportResult);
    }
  })();
}

export function hasComposerResult(core: Core, turnId: string): boolean {
  return core.journal.getSetting(`${PREFIX}${turnId}`) === true;
}

export function composerResultSuppressed(core: Core, turnId: string): boolean {
  return core.journal.getSetting(`${PREFIX}${turnId}`) === false;
}

export function clearComposerResult(core: Core, turnId: string): void {
  core.journal.deleteSetting(`${PREFIX}${turnId}`);
}

export function pendingComposerResults(core: Core): Turn[] {
  const rows = core.journal.db.query('SELECT key, value FROM settings WHERE key GLOB ?').all(`${PREFIX}*`) as { key: string; value: string }[];
  return rows.flatMap(({ key, value }) => {
    const turn = core.journal.getTurn(key.slice(PREFIX.length));
    if (!turn || (value === 'false' && turn.finishedAt !== null)) core.journal.deleteSetting(key);
    else if (value === 'true' && turn.finishedAt !== null) return [turn];
    return [];
  });
}
