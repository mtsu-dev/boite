import type { ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';

/** Why this thread's agent cannot compact, or null. */
export function compactRefusal(core: Core, thread: ThreadSummary): string | null {
  // A provider Boite no longer has, `providers/retired.ts`, runs nothing: there is nothing to compact.
  const protocol = core.providers.get(thread.providerId)?.protocol;
  if (protocol === undefined) return 'this thread\'s provider is not installed';
  if (!thread.sessionId) return 'this thread has no native session to compact';
  // An ACP agent says which commands it has once its session is ready: one without `compact` is compacted by a summary (`threads/summary-compact.ts`).
  if (protocol === 'acp' && core.threads.agentState.commands.get(thread.id) === undefined) return 'this agent has not listed its commands yet';
  return null;
}
