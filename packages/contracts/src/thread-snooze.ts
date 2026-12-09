import type { ThreadId, Timestamp } from './ids';
import type { ThreadSummary } from './threads';

/** The farthest a thread can be put off: a year and a day, so "next year" on the same date still fits. */
export const SNOOZE_MAX_MS = 366 * 24 * 3_600_000;

/**
 * Why `until` cannot hide a thread, in words that name the field and what it
 * expects; null when it can. `now` is the deciding machine's clock.
 */
export function snoozeUntilRefusal(until: unknown, now: number): string | null {
  if (until === null) return null;
  if (typeof until !== 'number' || !Number.isFinite(until)) return 'threads.snooze.until must be a timestamp in milliseconds or null';
  if (until <= now) return 'threads.snooze.until must be in the future';
  if (until > now + SNOOZE_MAX_MS) return 'threads.snooze.until must be within a year';
  return null;
}

/**
 * Whether a row hides from the thread lists: put off until later. The core
 * clears `snoozedUntil` when that time comes, so a list follows its events
 * rather than a clock of its own.
 */
export function threadSnoozed(thread: Pick<ThreadSummary, 'snoozedUntil' | 'archived'>): boolean {
  return !thread.archived && thread.snoozedUntil != null;
}

export interface ThreadSnoozeRpcMethods {
  /**
   * Hide a thread from the thread lists until `until`, or bring it back now
   * with `until: null`. When that time comes the core brings the row back
   * unread (`snoozedUntil: null`, `unread: true`), and every client hears it
   * with `thread.updated`. It comes back before then once a permission or a
   * question of its agent waits for the user, or the user sends a message in
   * it; archiving it drops the snooze. Kept across core restarts. Refused,
   * naming the field, for an archived or incognito thread and an `until` in
   * the past or more than a year ahead (`SNOOZE_MAX_MS`), and while the
   * thread moves to another machine. Setting the same time again changes
   * nothing.
   */
  'threads.snooze': { params: { threadId: ThreadId; until: Timestamp | null }; result: ThreadSummary };
}
