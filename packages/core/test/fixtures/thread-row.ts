import type { ThreadSummary } from '@boite/contracts';

/** An idle echo thread, as the journal keeps one. */
export const threadRow = (id: string, over: Partial<ThreadSummary> = {}): ThreadSummary => ({
  id, projectId: 'project', title: id, titleSource: 'user', providerId: 'echo', accountId: 'account', model: null,
  effort: null, cwd: '/work', branch: null, permissionMode: 'default', status: 'idle', unread: false,
  archived: false, pinned: false, sessionId: null, load: null, context: null, createdAt: 1, updatedAt: 1, ...over,
});
