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
