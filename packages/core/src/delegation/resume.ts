import type { Core } from '../core.ts';
import { withLoad } from '../threads/records.ts';
import { taskTurn, unwoken } from './completion.ts';
import { childBusy } from './members.ts';

/**
 * The continuation `Delegation.resume` sends a child whose last turn stopped,
 * failed or lost its wait, or null when it has nothing to go on with or one is
 * already on its way. One per stopped turn, whoever asks: a second resume finds
 * it on its way; one a Stop rejected goes again.
 */
export function continuation(core: Core, rootId: string, childId: string): { requestId: string; text: string } | null {
  const child = core.journal.getThread(childId);
  const turn = taskTurn(core, childId);
  if (!child || child.archived || !turn || childBusy(core, child)) return null;
  const lost = withLoad(core, child).backgroundWait?.state === 'interrupted' || unwoken(core, child.id) !== null;
  if (turn.status === 'done' && !lost) return null;
  const why = turn.status === 'done' ? 'its background work ended without waking it' : `it ended ${turn.status}${turn.error ? `: ${turn.error.slice(0, 1000)}` : ''}`;
  const requestId = `resume:${turn.id}`;
  const sent = core.journal.db.query('SELECT status FROM delegation_messages WHERE sender_id = ? AND (request_id = ? OR substr(request_id, 1, ?) = ?)').all(rootId, requestId, requestId.length + 1, `${requestId}:`) as { status: string }[];
  if (sent.some(row => row.status !== 'rejected')) return null;
  return {
    requestId: sent.length ? `${requestId}:${sent.length}` : requestId,
    text: `Continue your task from where your last turn stopped (${why}). Check what is already done before redoing anything, then finish and end with your result.`.slice(0, 4000),
  };
}

/**
 * Sends each listed child its continuation and returns the ids it went to. A
 * model change waiting for this resume applies first
 * (`AgentModelRequests.resuming`), then the continuation goes.
 */
export function resumeChildren(core: Core, rootId: string, childIds: string[], send: (childId: string, next: { requestId: string; text: string }) => void): string[] {
  const resumed: string[] = [];
  for (const childId of childIds) {
    const next = continuation(core, rootId, childId);
    if (!next) continue;
    const deliver = () => send(childId, next);
    if (!core.threads.agentState.models.resuming(childId, deliver)) deliver();
    resumed.push(childId);
  }
  return resumed;
}
