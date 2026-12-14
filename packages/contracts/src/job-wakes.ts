import type { ThreadId, TurnId } from './ids';

/** The longest job id `threads.jobWake` takes. */
export const JOB_WAKE_ID_MAX = 128;
/** How many job ids a thread remembers having taken, so a retried wake is a duplicate. */
export const JOB_WAKE_SEEN = 200;
/** The most of one job's text a wake turn carries; the rest is cut with a note. */
export const JOB_WAKE_TEXT_MAX = 8 * 1024;

/**
 * What `threads.jobWake` did: `started`, a turn opened now; `queued`, the
 * thread is busy or held and wakes once it is free; `duplicate`, this job id
 * was already taken for this thread; `ignored`, with why (an unknown,
 * deleted, archived or paused thread, a workflow step, empty text).
 */
export type JobWakeResult =
  | { outcome: 'started'; turnId: TurnId }
  | { outcome: 'queued' | 'duplicate' }
  | { outcome: 'ignored'; reason: string };

/**
 * When a BoiteOS job an agent started ends with nobody waiting for it,
 * BoiteOS wakes the thread through `boite threads job-wake`
 * (docs/internals/job-wakes.md).
 */
export interface JobWakeRpcMethods {
  /**
   * Owner only: a BoiteOS job the thread started ended and nobody waited for
   * it (`boite threads job-wake`). A free thread opens a turn on `text` now; a
   * busy one keeps it for its next turn end, every pending job in one turn.
   * The last `JOB_WAKE_SEEN` job ids taken per thread are kept, so BoiteOS
   * retrying the same job gets `duplicate` (docs/internals/job-wakes.md).
   */
  'threads.jobWake': { params: { threadId: ThreadId; job: string; text: string }; result: JobWakeResult };
}
