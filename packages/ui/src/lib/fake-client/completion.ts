import { threadActive, type ThreadId } from '@boite/contracts';
import type { FakeContext } from './context';
import { refusal } from './shared';
import { hasActiveSideQuestion, retainedFamilyIds } from './side-questions';

/** What can hold a member of the family, in the core's words, by their code. */
const HOLDS = {
  'work-turn': 'a turn is still running',
  'work-background': 'background work is still running',
  'work-move': 'a move is still in progress',
  'work-letter': 'a message is still waiting to be delivered',
  'work-workflow': 'a workflow is still running',
  'work-draft': 'unsent input is still open on a device',
  'work-aside': 'a side question is still open',
  'work-asks': 'a permission or question is still waiting for an answer',
} as const;

/** What still holds a member of the family. */
function pending(ctx: FakeContext, id: ThreadId, scheduled: Set<ThreadId>, explicit: boolean): keyof typeof HOLDS | null {
  const thread = ctx.threads.get(id)!;
  if (threadActive(thread.status) || scheduled.has(id) || ctx.inFlight.has(id)) return 'work-turn';
  if (thread.background?.length) return 'work-background';
  if (thread.pendingMove) return 'work-move';
  if (ctx.heldAnswers.get(id)?.length) return 'work-letter';
  // Done stops a paused run, as archiving does; only the expiry pass keeps it for its resume.
  if (explicit ? ctx.workflows.atWork(id) : ctx.workflows.active(id)) return 'work-workflow';
  // Unsent input protects automatic expiry, never the user's own Done action.
  if (!explicit && ctx.bus.protectedThreadIds.has(id)) return 'work-draft';
  if (hasActiveSideQuestion(ctx, id)) return 'work-aside';
  if ([...ctx.pendingPermissions.values(), ...ctx.pendingQuestions.values()].some(card => card.request.threadId === id)) return 'work-asks';
  return null;
}

/** Same final Done guard as the core, before archive changes or cancellation. */
export function assertIdleFamily(ctx: FakeContext, threadId: ThreadId, explicit = false): void {
  const scheduled = new Set([...ctx.scheduler.running, ...ctx.scheduler.queued].map(turn => turn.threadId));
  for (const id of retainedFamilyIds(ctx, threadId)) {
    const thread = ctx.threads.get(id);
    if (!thread) continue;
    const says = pending(ctx, id, scheduled, explicit);
    if (says === null) continue;
    const reason = HOLDS[says];
    const where = id === threadId ? '' : ` in "${thread.title}"`;
    throw refusal(`threadId: ${reason}${where}; expected an idle conversation family`, {
      says, name: thread.title, threadId, field: 'threadId', expected: 'an idle conversation family without pending input', activeThreadId: id, reason,
    });
  }
}
