/**
 * `threads.recoverFolder` on a machine's Store: the way out of a thread whose
 * folder is gone, asked of the core that owns the thread. Kept beside the
 * Store rather than in it; the row it answers lands like `threads.move`'s.
 */
import type { ProjectId, ThreadFolderAction, ThreadId, ThreadSummary } from '@boite/contracts';
import type { Store } from '../store.svelte';
import { patchFields, patchRow } from '../thread-rows';

/**
 * Looks again, works in project `projectId`'s folder, or in a fresh worktree
 * of its project. The answered row, `folderGone` still set when the folder is
 * still missing, or null when refused (the store's banner says why) or
 * answered by a client since replaced. Every client also hears it through
 * `thread.updated`; the row is patched here too, so the caller reads it at once.
 */
export async function recoverFolder(store: Store, threadId: ThreadId, action: ThreadFolderAction, projectId?: ProjectId): Promise<ThreadSummary | null> {
  const client = store.client;
  const generation = store.clientGeneration;
  if (!client) return null;
  const current = () => store.client === client && store.clientGeneration === generation;
  try {
    const row = await client.call('threads.recoverFolder', { threadId, action, ...(projectId === undefined ? {} : { projectId }) });
    if (!current()) return null;
    const held = store.threads.find((thread) => thread.id === threadId);
    if (held) patchRow(held, row);
    if (store.openThread?.id === threadId) patchFields(store.openThread, row);
    return row;
  } catch (error) {
    if (current()) store.reportError(error);
    return null;
  }
}
