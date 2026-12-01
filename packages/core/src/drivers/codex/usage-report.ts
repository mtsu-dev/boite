import { contextTokens, type ContextUse } from '@boite/contracts';
import type { LateUsageReports } from '../types.ts';
import { addCounts, countsOf, mapUsage, usageDelta, type CodexTokenCounts } from './mapping.ts';
import type { CodexTokenUsage } from './protocol.ts';
import type { CodexTurn } from './turn.ts';

/** A terminal turn update does not mark the end of its usage notifications. */
const USAGE_DRAIN_MS = 250;

interface Tally {
  usageCounts: CodexTokenCounts | null;
  usageTotal: CodexTokenCounts | null;
  usageLast: CodexTokenCounts | null;
}

function sameCounts(a: CodexTokenCounts | null, b: CodexTokenCounts): boolean {
  return a !== null && a.input === b.input && a.cached === b.cached && a.cacheWrite === b.cacheWrite && a.output === b.output;
}

/** Usage may arrive while another turn runs. The journal holds finished tallies for this process. */
export class CodexUsageReports {
  #finished: LateUsageReports<Tally> | undefined;
  #drainUntil = 0;
  /** The thread's cumulative `total` in the last usage notification, as JSON. */
  #lastTotal: string | null = null;
  /** The last context size Codex reported, a compaction divider's "before". */
  #lastReading: number | null = null;

  get drainMs(): number { return Math.max(0, this.#drainUntil - performance.now()); }

  finish(turn: CodexTurn): void {
    if (turn.turnId === null || !turn.ctx.openLateUsage) return;
    // A turn that ended without its native completion expects no late usage, and leaves an earlier turn's window open.
    if (turn.nativeFinished) this.#drainUntil = performance.now() + USAGE_DRAIN_MS;
    this.#finished ??= turn.ctx.openLateUsage<Tally>();
    const { id, startedAt } = turn.ctx.turn;
    const { usageCounts, usageTotal, usageLast } = turn;
    this.#finished.save(turn.turnId, { id, startedAt, tally: { usageCounts, usageTotal, usageLast } });
  }

  clear(): void {
    this.#finished?.close();
    this.#finished = undefined;
  }

  /** A `contextCompaction` item began: the size before it is the last reading. */
  compactionStarted(turn: CodexTurn): void {
    turn.compaction ??= { reading: null, before: this.#lastReading ?? contextTokens(turn.ctx.thread.context) };
  }

  /** The item completed: its sizes, after the cut null when Codex counted nothing, so the meter shows pending. */
  compactionEnded(turn: CodexTurn): { preTokens: number | null; postTokens: number | null } {
    const before = turn.compaction ? turn.compaction.before : this.#lastReading ?? contextTokens(turn.ctx.thread.context);
    const sizes = { preTokens: before, postTokens: turn.compaction?.reading ?? null };
    turn.compaction = null;
    return sizes;
  }

  /**
   * Inside a compaction item, Codex 0.172 counts the compacted history and
   * sends that count as a reading whose thread total did not move, the last
   * before the item completes: the size the divider names. A reading whose
   * total grew is a request (a summary written locally), the old context.
   */
  update(params: Record<string, unknown>, current: CodexTurn | null): Omit<ContextUse, 'at'> | null {
    const use = this.#read(params, current);
    const total = JSON.stringify((params['tokenUsage'] as { total?: unknown } | undefined)?.total ?? null);
    const known = this.#lastTotal;
    this.#lastTotal = total;
    if (use && current?.compaction) current.compaction.reading = known === null || total === 'null' || total === known ? use.tokens : null;
    if (use) this.#lastReading = use.tokens;
    return use;
  }

  #read(params: Record<string, unknown>, current: CodexTurn | null): Omit<ContextUse, 'at'> | null {
    const usage = params['tokenUsage'] as { total?: CodexTokenUsage; last?: CodexTokenUsage; modelContextWindow?: number } | undefined;
    if (!usage?.last) return null;
    const { last, total } = usage;
    const turnId = typeof params['turnId'] === 'string' ? params['turnId'] : null;
    const turn = turnId !== null && turnId === current?.turnId ? current : null;
    const finished = turnId !== null && !turn ? this.#finished?.load(turnId) : undefined;
    const tally = turn ?? finished?.tally;
    if (tally) {
      const latest = countsOf(last);
      const cumulative = total ? countsOf(total) : null;
      // Without a cumulative total, a late replay repeats the last snapshot.
      const replay = cumulative ? sameCounts(tally.usageTotal, cumulative) : finished && sameCounts(tally.usageLast, latest);
      if (!replay) {
        const delta = usageDelta(tally.usageTotal, total, last);
        tally.usageCounts = tally.usageCounts ? addCounts(tally.usageCounts, delta) : delta;
        tally.usageTotal = cumulative;
        tally.usageLast = latest;
        const measured = mapUsage(tally.usageCounts);
        if (turn) turn.usage = measured;
        else if (finished && turnId !== null) this.#finished?.save(turnId, finished, measured);
      }
    }
    const cache = last.cachedInputTokens ?? 0;
    const breakdown = typeof last.inputTokens === 'number' && typeof last.outputTokens === 'number'
      ? { input: last.inputTokens - cache, cache, output: last.outputTokens } : undefined;
    const tokens = last.totalTokens ?? (breakdown ? breakdown.input + cache + breakdown.output : null);
    return tokens === null ? null : { tokens, window: usage.modelContextWindow ?? null, ...(breakdown ? { breakdown } : {}) };
  }
}
