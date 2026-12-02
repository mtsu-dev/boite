/**
 * The children a restart handoff cut, read apart from `restart.ts`: what asks
 * whether a child is still at work imports no admission or planner.
 */
import type { Turn } from '@boite/contracts';
import type { Core } from '../core.ts';

/** Children a restart handoff cut, by the turn it cut: the next core sends each a continuation. */
export const RESTART_CUT = 'delegation-restart-cut';
export interface RestartCut { childId: string; turnId: string }

export function restartCuts(core: Core): RestartCut[] {
  return (core.journal.getSetting(RESTART_CUT) as RestartCut[] | undefined) ?? [];
}

/**
 * A child's turn a restart cut, whose continuation is still to be decided
 * (`resumeRestartCuts`): its stop is no result yet. A Stop, an archive or a
 * refusal ends the record, and a turn after it is the child's last instead.
 */
export function awaitingRestart(core: Core, turn: Turn): boolean {
  return turn.status === 'stopped' && restartCuts(core).some(cut => cut.childId === turn.threadId && cut.turnId === turn.id);
}
