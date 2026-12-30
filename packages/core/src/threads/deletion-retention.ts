import { DEFAULT_THREAD_DELETION_RETENTION_DAYS, type DeletedThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf } from '../errors.ts';
import { readFamilyAhead } from '../journal/thread-erase.ts';
import { removeTranscripts, threadSessions, type TranscriptTarget } from './transcript-purge.ts';

/**
 * Catch up at startup and check once a minute while the core stays resident.
 * One family goes per turn of the event loop, its pages read by a Worker
 * first: a core that was off for a week may find a hundred of them. The first
 * one at startup goes at once, before the core answers anyone.
 */
export function scheduleThreadDeletionRetention(core: Core, everyMs = 60_000): () => void {
  let stopped = false, running = false;
  const pass = async (startup = false): Promise<void> => {
    if (running) return;
    running = true;
    try {
      let root = expiredFamilies(core)[0];
      for (let first = startup; root !== undefined; root = expiredFamilies(core)[0], first = false) {
        if (!first) await readFamilyAhead(core.journal, root);
        // Restored meanwhile, or no longer expired: the purge reads the trash again.
        if (stopped) return;
        const family = root;
        core.loopWatch.run('thread deletion retention', () => purgeExpiredThreads(core, family));
        await new Promise<void>(resolve => { setTimeout(resolve, 0); });
        if (stopped) return;
      }
    } catch (error) {
      core.log('error', `thread deletion retention: ${messageOf(error)}`);
    } finally { running = false; }
  };
  void pass(true);
  const timer = setInterval(() => void pass(), everyMs);
  timer.unref();
  return () => {
    stopped = true;
    clearInterval(timer);
  };
}

/**
 * The deletion date a conversation expires at, or null while none does. Once a
 * storage mode is picked, the transcript pass decides what a deleted
 * conversation becomes and when (`transcripts/engine.ts`).
 */
function expiry(core: Core): number | null {
  if (core.settings.get().transcriptStorage !== undefined) return null;
  const days = core.settings.get().threadDeletionRetentionDays ?? DEFAULT_THREAD_DELETION_RETENTION_DAYS;
  return days === 0 || !core.settings.erasesAfter(days) ? null : Date.now() - days * 86_400_000;
}

function expiredFamilies(core: Core): string[] {
  const before = expiry(core);
  return before === null ? [] : core.journal.expiredFamilies(before);
}

/** The trash as clients see it: a family that expired is out of it before the pass above comes to it. */
export function listDeletedThreads(core: Core): DeletedThreadSummary[] {
  const before = expiry(core);
  const deleted = core.journal.listDeletedThreads();
  return before === null ? deleted : deleted.filter(thread => thread.deletedAt > before);
}

/**
 * Expiry uses the deletion date. Listeners release resources after the purge
 * commits. `rootId` purges that family alone, if it expired.
 */
export function purgeExpiredThreads(core: Core, rootId?: string): void {
  const before = expiry(core);
  if (before === null) return;
  let sessions: TranscriptTarget[] = [];
  let purgedIds: string[] = [];
  const purged = core.journal.purgeDeletedThreads(before, ids => {
    sessions = threadSessions(core.journal.db, ids);
    purgedIds = ids;
  }, { rootId, historyLater: true });
  if (purged === 0) return;
  for (const threadId of purgedIds) core.bus.emit('thread.removed', { threadId });
  core.bus.emit('thread.deletionsUpdated', {});
  // Shutdown waits for this one and for the families purged just before it.
  const earlier = core.threads.transcriptPurge, own = removeTranscripts(core, sessions);
  core.threads.transcriptPurge = earlier.then(() => own);
}
