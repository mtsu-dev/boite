/*
 * The Whip's tally of several machines as one (`components/WhipStats.svelte`),
 * and what the page reads from it: the best day and the streak. Pure, so the
 * page and its tests read the same numbers.
 */
import { WHIP_RANKING, type WhipModelCount, type WhipStats, type WhipThreadCount } from '@boite/contracts';

/** A merged tally keeps which machine named each conversation, so a click opens it there. */
export type MachineWhipStats<M> = Omit<WhipStats, 'threads'> & { threads: (WhipThreadCount & { machine: M })[] };

/** Every machine's answer over the same edges, summed: conversations stay apart per machine, models join. */
export function mergeWhipStats<M>(edges: number[], parts: readonly { machine: M; stats: WhipStats }[]): MachineWhipStats<M> {
  const buckets = edges.slice(1).map((_, index) => parts.reduce((sum, part) => sum + (part.stats.buckets[index] ?? 0), 0));
  const models = new Map<string, WhipModelCount>();
  for (const { stats } of parts) {
    for (const entry of stats.models) {
      const key = `${entry.providerId}\u0000${entry.model ?? ''}`;
      const kept = models.get(key);
      models.set(key, kept ? { ...kept, count: kept.count + entry.count } : { ...entry });
    }
  }
  const threads = parts.flatMap(({ machine, stats }) => stats.threads.map(entry => ({ ...entry, machine })))
    .sort((a, b) => b.count - a.count || b.lastAt - a.lastAt)
    .slice(0, WHIP_RANKING);
  const last = parts.map(part => part.stats.lastAt).filter((at): at is number => at !== null);
  return {
    edges,
    buckets,
    total: parts.reduce((sum, part) => sum + part.stats.total, 0),
    unattributed: parts.reduce((sum, part) => sum + part.stats.unattributed, 0),
    threads,
    models: [...models.values()].sort((a, b) => b.count - a.count).slice(0, WHIP_RANKING),
    allTime: parts.reduce((sum, part) => sum + part.stats.allTime, 0),
    lastAt: last.length > 0 ? Math.max(...last) : null,
  };
}

/** The day with the most cracks, the latest of equals; null when none has any. */
export function bestDay(edges: readonly number[], buckets: readonly number[]): { start: number; count: number } | null {
  let best: { start: number; count: number } | null = null;
  buckets.forEach((count, index) => {
    if (count > 0 && (best === null || count >= best.count)) best = { start: edges[index]!, count };
  });
  return best;
}

/**
 * The days in a row with a crack, ending today, or yesterday while today has
 * none yet: a streak is not lost before the day is over. The last bucket is
 * today.
 */
export function streak(buckets: readonly number[]): number {
  let index = buckets.length - 1;
  if (index >= 0 && buckets[index] === 0) index -= 1;
  let days = 0;
  while (index >= 0 && buckets[index]! > 0) { days += 1; index -= 1; }
  return days;
}
