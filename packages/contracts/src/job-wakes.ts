import type { ThreadId, TurnId } from './ids';

/** The longest job id `threads.jobWake` takes. */
export const JOB_WAKE_ID_MAX = 128;
/** How many job ids a thread remembers having taken, so a retried wake is a duplicate. */
export const JOB_WAKE_SEEN = 200;
/** The most of one job's text a wake turn carries; the rest is cut with a note. */
export const JOB_WAKE_TEXT_MAX = 8 * 1024;
/** Jobs whose text one busy thread keeps; past it, a job is named without its text. */
export const JOB_WAKE_PENDING_MAX = 20;

/** UTF-8 bytes of one code point (a lone surrogate counts as its 3-byte replacement). */
function utf8Bytes(point: number): number {
  return point < 0x80 ? 1 : point < 0x800 ? 2 : point < 0x10000 ? 3 : 4;
}

/** At most `JOB_WAKE_TEXT_MAX` bytes of UTF-8, cut on a character, with a note on what was cut. */
export function jobWakeText(text: string): string {
  let total = 0;
  let end = -1;
  for (let index = 0; index < text.length;) {
    const point = text.codePointAt(index)!;
    total += utf8Bytes(point);
    if (end < 0 && total > JOB_WAKE_TEXT_MAX) end = index;
    index += point > 0xffff ? 2 : 1;
  }
  if (end < 0) return text;
  return `${text.slice(0, end)}\n[cut: ${total - JOB_WAKE_TEXT_MAX} more bytes]`;
}

/** What the agent reads: one section per job, oldest first; a job past `JOB_WAKE_PENDING_MAX` has empty text. */
export function jobWakePrompt(pending: readonly { job: string; text: string }[], delegated: boolean): string {
  const one = pending.length === 1;
  return [
    one
      ? 'A BoiteOS job this thread started ended; BoiteOS has marked it read. Act on its result, or end your turn if you already have it.'
      : `${pending.length} BoiteOS jobs this thread started ended; BoiteOS has marked them read. Act on their results, or end your turn if you already have them.`,
    ...pending.map(wake => `\nJob ${wake.job}:\n${wake.text || `(its text is left out: more than ${JOB_WAKE_PENDING_MAX} jobs ended while this thread was busy)`}`),
    ...(delegated ? ['\nYour answer to this turn goes to your parent\'s conversation, as your answers to its tasks do.'] : []),
  ].join('\n');
}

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
