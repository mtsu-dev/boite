import { statusRank, type ThreadState, type ThreadSummary } from '@boite/contracts';

/** When the user last spoke in it. `updatedAt` moves on every event, so ordering by it makes rows jitter. */
export function lastActivity(thread: Pick<ThreadSummary, 'lastUserMessageAt' | 'createdAt'>): number {
  return thread.lastUserMessageAt ?? thread.createdAt;
}

/** What the order reads of a row: its pin, when the user last spoke in it and the state every list says of it. */
interface Placed { pinned: boolean; at: number; listed: ThreadState | null }

/**
 * The lists' order, in both views and on both devices: pinned threads, then the status order (needs you, failed,
 * working, the rest), then the last message.
 */
export function inOrder<T>(rows: readonly T[], placed: (row: T) => Placed): T[] {
  return rows.map(row => { const { pinned, at, listed } = placed(row); return { row, pinned, at, rank: statusRank(listed) }; })
    .sort((a, b) => Number(b.pinned) - Number(a.pinned) || a.rank - b.rank || b.at - a.at)
    .map(({ row }) => row);
}

/**
 * Recent's order, a flat history: pinned threads, then strictly the last message, newest first. Its rows keep their
 * marks (a dot, a ring), so what needs the user still shows; the cards and Activity rank by status instead.
 */
export function compareRecent(a: Omit<Placed, 'listed'>, b: Omit<Placed, 'listed'>): number {
  return Number(b.pinned) - Number(a.pinned) || b.at - a.at;
}
