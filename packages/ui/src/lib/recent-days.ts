// Kept out of thread-order.ts, which the stress tests load outside Svelte: the day heads read the app's language.
import type { ThreadSummary } from '@boite/contracts';
import { dayHeads, type DayHead } from './day-breaks';
import { lastActivity } from './thread-order';

/**
 * Recent's rows as drawn, on both devices: the pins on top, then each day's
 * threads under its head (Today, Yesterday, then the date), by when the user
 * last spoke in them. A list held within one day gets no head.
 */
export function recentDays<T extends { thread: Pick<ThreadSummary, 'pinned' | 'lastUserMessageAt' | 'createdAt'> }>(entries: readonly T[]): (T | DayHead)[] {
  const pinned = entries.filter(entry => entry.thread.pinned);
  return [...pinned, ...dayHeads(entries.filter(entry => !entry.thread.pinned), entry => lastActivity(entry.thread))];
}
