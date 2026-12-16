import { describe, expect, test } from 'vitest';
import type { WhipStats } from '@boite/contracts';
import { bestDay, mergeWhipStats, streak } from './stats';

const DAY = 86_400_000;
const EDGES = [0, DAY, 2 * DAY, 3 * DAY];

function stats(partial: Partial<WhipStats>): WhipStats {
  return { edges: EDGES, buckets: [0, 0, 0], total: 0, unattributed: 0, threads: [], models: [], allTime: 0, lastAt: null, ...partial };
}

describe('the Whip tally of every machine', () => {
  test('sums the days, joins the models and keeps each conversation with its machine', () => {
    const merged = mergeWhipStats(EDGES, [
      { machine: 'desk', stats: stats({ buckets: [1, 0, 4], total: 5, unattributed: 1, allTime: 9, lastAt: 50,
        threads: [{ threadId: 'thr_a', title: 'Alpha', projectId: null, providerId: 'claude', model: 'opus', count: 4, lastAt: 40 }],
        models: [{ providerId: 'claude', model: 'opus', count: 4 }] }) },
      { machine: 'nas', stats: stats({ buckets: [2, 2, 0], total: 4, allTime: 4, lastAt: 70,
        threads: [{ threadId: 'thr_a', title: 'Other alpha', projectId: null, providerId: 'codex', model: null, count: 4, lastAt: 60 }],
        models: [{ providerId: 'claude', model: 'opus', count: 1 }, { providerId: 'codex', model: null, count: 3 }] }) },
    ]);
    expect(merged.buckets).toEqual([3, 2, 4]);
    expect([merged.total, merged.unattributed, merged.allTime, merged.lastAt]).toEqual([9, 1, 13, 70]);
    // Same id on two machines: two conversations, the latest crack first among equals.
    expect(merged.threads.map(entry => [entry.machine, entry.title])).toEqual([['nas', 'Other alpha'], ['desk', 'Alpha']]);
    expect(merged.models).toEqual([{ providerId: 'claude', model: 'opus', count: 5 }, { providerId: 'codex', model: null, count: 3 }]);
  });

  test('a streak survives a today without cracks yet, and the best day is the latest of equals', () => {
    expect(streak([1, 0, 2, 3, 0])).toBe(2);
    expect(streak([1, 1, 1])).toBe(3);
    expect(streak([1, 0, 0])).toBe(0);
    expect(bestDay(EDGES, [3, 1, 3])).toEqual({ start: 2 * DAY, count: 3 });
    expect(bestDay(EDGES, [0, 0, 0])).toBeNull();
  });
});
