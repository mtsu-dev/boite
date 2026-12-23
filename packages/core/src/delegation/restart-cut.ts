/**
 * The children a restart handoff cut, read apart from `restart.ts`: what asks
 * whether a child is still at work imports no admission or planner.
 */
import type { Turn } from '@boite/contracts';
import type { Core } from '../core.ts';
import { composerOwnsFollowUp } from '../threads/stopped-input.ts';

/** Children a restart handoff cut, by the turn it cut: the next core sends each a continuation. */
export const RESTART_CUT = 'delegation-restart-cut';
export interface RestartCut { childId: string; turnId: string }
/** What the request id of a restart's continuation starts with, the turn the restart cut after it. */
export const RESTART_REQUEST = 'restart_';
/** What the request id of a usage limit resume starts with, the turn it resumes after it (`ResumePlanner`). */
export const LIMIT_RESUME_REQUEST = 'limit-resume_';
/**
 * A receipt `r` of a continuation Boite admitted by itself, a restart's or a
 * usage limit resume's, as SQL: its queued turn stays a Stop target by exact
 * id and goes on after a restart even when no queue holds it.
 */
export const ADMITTED_RESUME_RECEIPT = `(instr(r.request_id, '${RESTART_REQUEST}') = 1 OR instr(r.request_id, '${LIMIT_RESUME_REQUEST}') = 1)`;

/** How many restarts back a continuation is followed to the turn the first of them cut. */
const SOURCE_DEPTH = 16;

/** The turn the first restart cut, when `turn` is a restart's continuation, back through its receipts; else `turn` itself. */
export function restartOrigin(core: Core, turn: Turn): Turn {
  let origin = turn;
  for (let depth = 0; depth < SOURCE_DEPTH && origin.execution?.operation === 'resume'; depth += 1) {
    const receipt = core.journal.db.query('SELECT request_id FROM turn_requests WHERE thread_id = ? AND turn_id = ? AND instr(request_id, ?) = 1')
      .get(origin.threadId, origin.id, RESTART_REQUEST) as { request_id: string } | null;
    const source = receipt && core.journal.getTurn(receipt.request_id.slice(RESTART_REQUEST.length));
    if (source?.threadId !== turn.threadId) break;
    origin = source;
  }
  return origin;
}

export function restartCuts(core: Core): RestartCut[] {
  return (core.journal.getSetting(RESTART_CUT) as RestartCut[] | undefined) ?? [];
}

/**
 * A child's turn a restart cut, whose continuation is still to be decided
 * (`resumeRestartCuts`): its stop is no result yet. A Stop, an archive or a
 * refusal ends the record, and a turn after it is the child's last instead.
 */
export function awaitingRestart(core: Core, turn: Turn): boolean {
  // A committed Stop decided already, even while a failed clearing leaves its record for the next wake or core.
  return turn.status === 'stopped' && !core.journal.stopRequested(turn.id)
    && restartCuts(core).some(cut => cut.childId === turn.threadId && cut.turnId === turn.id);
}

/** Whether a restart continues this cut turn: this core hands it on, or the next one has yet to continue it. */
export function restartContinues(core: Core, turn: Turn): boolean {
  // A committed Stop decided already, as for `awaitingRestart`.
  if (composerOwnsFollowUp(turn) || core.journal.stopRequested(turn.id)) return false;
  const handoff = core.threads.handoff;
  if (handoff.carries(turn.id) || handoff.inheritedTurns().has(turn.id)) return true;
  return restartCuts(core).some(cut => cut.childId === turn.threadId && cut.turnId === turn.id);
}
