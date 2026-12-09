import type { ThreadSummary } from '@boite/contracts';
import type { Delegated } from './thread-state';
import { rowAsks, threadRank, type RowSource } from './status-order';
import { dayHeads, type DayHead } from './day-breaks';

/** What the order reads of a thread: its pin, what its state says (lib/status-order.ts) and when the user last spoke. */
type Ordered = Pick<ThreadSummary, 'pinned' | 'status' | 'lastUserMessageAt' | 'createdAt'>
  & Partial<Pick<ThreadSummary, 'unread' | 'backgroundWork' | 'openQuestions' | 'backgroundWait' | 'pullRequestWatches'>>;

/** When the user last spoke in it. `updatedAt` moves on every event, so ordering by it makes rows jitter. */
export function lastActivity(thread: Pick<ThreadSummary, 'lastUserMessageAt' | 'createdAt'>): number {
  return thread.lastUserMessageAt ?? thread.createdAt;
}

/**
 * The lists' order, in both views and on both devices: pinned threads, then the status order (needs you, failed,
 * working, the rest), then the last message. `delegated` reads a thread's helpers, so one whose helper asks ranks as
 * needing the user; without it a thread's own state decides.
 */
export function threadOrder<T extends Ordered>(delegated: (thread: T) => Delegated = () => 0): (a: T, b: T) => number {
  return (a, b) => Number(b.pinned) - Number(a.pinned)
    || threadRank(a as unknown as ThreadSummary, delegated(a)) - threadRank(b as unknown as ThreadSummary, delegated(b))
    || lastActivity(b) - lastActivity(a);
}

/** The order without the helpers' questions, for a list that does not know them. */
export const compareThreads: (a: Ordered, b: Ordered) => number = threadOrder();

type Entry = { thread: Ordered & { id: string }; machine: { store: RowSource<Delegated> } };

/** The same order for rows of several machines: each reads its helpers through the store that holds it. */
export function compareEntries(a: Entry, b: Entry): number {
  return Number(b.thread.pinned) - Number(a.thread.pinned)
    || threadRank(a.thread as ThreadSummary, rowAsks(a.machine.store, a.thread.id)) - threadRank(b.thread as ThreadSummary, rowAsks(b.machine.store, b.thread.id))
    || lastActivity(b.thread) - lastActivity(a.thread);
}

/**
 * Recent's order, a flat history: pinned threads, then strictly the last message, newest first. Its rows keep their
 * marks (a dot, a ring), so what needs the user still shows; the cards and Activity rank by status instead.
 */
export function compareRecent(a: Pick<Entry, 'thread'>, b: Pick<Entry, 'thread'>): number {
  return Number(b.thread.pinned) - Number(a.thread.pinned) || lastActivity(b.thread) - lastActivity(a.thread);
}

/**
 * Recent's rows as drawn, on both devices: the pins on top, then each day's
 * threads under its head (Today, Yesterday, then the date), by when the user
 * last spoke in them. A list held within one day gets no head.
 */
export function recentDays<T extends { thread: Pick<ThreadSummary, 'pinned' | 'lastUserMessageAt' | 'createdAt'> }>(entries: readonly T[]): (T | DayHead)[] {
  const pinned = entries.filter(entry => entry.thread.pinned);
  return [...pinned, ...dayHeads(entries.filter(entry => !entry.thread.pinned), entry => lastActivity(entry.thread))];
}
