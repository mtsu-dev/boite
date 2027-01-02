/** What a paired device is not to know of: as the core, an incognito conversation that another one started. */
import type { ThreadId } from '@boite/contracts';
import type { FakeContext } from './context';

/** Whether this client started each private conversation it ever met: one that is erased still has its last event. */
const starters = new WeakMap<FakeContext, Map<ThreadId, boolean>>();

function startersOf(ctx: FakeContext): Map<ThreadId, boolean> {
  let known = starters.get(ctx);
  if (!known) starters.set(ctx, known = new Map());
  return known;
}

/** Called for each conversation this client starts. */
export function notePrivateThread(ctx: FakeContext, threadId: ThreadId): void {
  if (ctx.bus.principal === 'session') startersOf(ctx).set(threadId, true);
}

/** One below an incognito conversation goes by the same rule as that one. */
export function hidesThread(ctx: FakeContext, threadId: ThreadId): boolean {
  if (ctx.bus.principal !== 'session') return false;
  const known = startersOf(ctx);
  const thread = ctx.threads.get(threadId);
  if (!thread) return known.get(threadId) === false;
  if (thread.parentThreadId && ctx.threads.has(thread.parentThreadId)) {
    if (hidesThread(ctx, thread.parentThreadId)) known.set(threadId, false);
  } else if ((thread.incognito || thread.incognitoParent) && !known.has(threadId)) known.set(threadId, false);
  return known.get(threadId) === false;
}

/** The hidden conversation that a request names, wherever it has it. */
export function namedHiddenThread(ctx: FakeContext, params: unknown): ThreadId | null {
  if (ctx.bus.principal !== 'session') return null;
  if (typeof params === 'string') return hidesThread(ctx, params) ? params : null;
  if (typeof params !== 'object' || params === null) return null;
  for (const [name, value] of Object.entries(params)) {
    const found = hidesThread(ctx, name) ? name : namedHiddenThread(ctx, value);
    if (found !== null) return found;
  }
  return null;
}
