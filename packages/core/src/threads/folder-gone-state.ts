import type { ThreadFolderGone, ThreadId, ThreadSummary, TurnId } from '@boite/contracts';
import type { Journal } from '../journal.ts';

/** The folder a thread found gone, kept until a recovery puts it somewhere that exists. */
export const folderGoneKey = (threadId: ThreadId | string): string => `folder-gone:${threadId}`;

/**
 * What the row says while its folder is gone: the record, as long as the
 * thread still names that folder and is not put away. A thread moved since
 * then works elsewhere, and its old folder is no longer its business.
 */
export function folderGoneOf(journal: Journal, thread: Pick<ThreadSummary, 'id' | 'cwd' | 'archived'>): ThreadFolderGone | null {
  if (thread.archived) return null;
  const stored = journal.getSetting(folderGoneKey(thread.id)) as ThreadFolderGone | undefined;
  return stored !== undefined && stored.path === thread.cwd ? stored : null;
}

/**
 * Records the missing folder. A second failure on the same folder keeps the
 * first date and names the newer failed turn; a refused send names none and
 * keeps the turn an earlier failure named.
 */
export function recordFolderGone(journal: Journal, thread: ThreadSummary, worktree: boolean, turnId: TurnId | null): ThreadFolderGone {
  const earlier = folderGoneOf(journal, thread);
  const record: ThreadFolderGone = {
    path: thread.cwd,
    at: earlier?.at ?? Date.now(),
    turnId: turnId ?? earlier?.turnId ?? null,
    branch: thread.branch,
    worktree,
  };
  journal.setSetting(folderGoneKey(thread.id), record);
  return record;
}

/** Forgets the record; answers whether there was one. */
export function clearFolderGone(journal: Journal, threadId: ThreadId): boolean {
  if (journal.getSetting(folderGoneKey(threadId)) === undefined) return false;
  journal.deleteSetting(folderGoneKey(threadId));
  return true;
}
