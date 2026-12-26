import type { ProjectId, ThreadId, ThreadSummary } from '@boite/contracts';
import { Glances } from '../lib/store/glances.svelte';

/** What a stand-in store says of its conversations, read as a real one reads its own. */
export function threadList(threads: readonly Partial<ThreadSummary>[]) {
  const rows = threads as readonly ThreadSummary[];
  const glances = new Glances({ threads: () => rows, hasRequest: () => false });
  return {
    threads: rows, glances,
    glancesOf: (projectId: ProjectId) => glances.listedIn(projectId),
    rowOf: (threadId: ThreadId) => rows.find(row => row.id === threadId),
    stateOf: (threadId: ThreadId) => glances.of(threadId)?.listed ?? null,
    subagents: (threadId: ThreadId) => glances.subagents(threadId, null),
  };
}
