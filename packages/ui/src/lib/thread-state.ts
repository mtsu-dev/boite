import type { ThreadState } from '@boite/contracts';

/** A thread's state and whether it needs the user: Activity's derivation, shared with the core (contracts/src/activity.ts). */
export { needsUser, threadState, type Delegated, type ThreadState } from '@boite/contracts';

/** What a folded project says for the threads it hides, most urgent first: the user's turn, a failure, work, work waiting for a slot, then news. */
const ROLLUP_ORDER: ThreadState[] = ['waiting', 'error', 'interrupted', 'working', 'delegating', 'monitoring', 'background', 'watching', 'queued', 'done'];

/** The most urgent of a project's conversation states and how many of them are in it; null when every one is at rest. */
export function projectRollup(states: readonly (ThreadState | null)[]): { kind: ThreadState; count: number } | null {
  for (const kind of ROLLUP_ORDER) {
    const count = states.filter(state => state === kind).length;
    if (count > 0) return { kind, count };
  }
  return null;
}
