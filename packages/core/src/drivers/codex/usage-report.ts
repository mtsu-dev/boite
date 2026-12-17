import { contextTokens, type ContextUse } from '@boite/contracts';
import type { LateUsageReports, SessionContext } from '../types.ts';
import { addCounts, countsOf, mapUsage, usageDelta, type CodexTokenCounts } from './mapping.ts';
import type { CodexTokenUsage } from './protocol.ts';
import type { CodexTurn } from './turn.ts';

/** A terminal turn update does not mark the end of its usage notifications: how long a retired process waits for them. Tests change it. */
export const USAGE_DRAIN = { ms: 250 };
/** Totals kept to recognise token info sent again: a few turns' worth of notifications. */
const SEEN_TOTALS = 32;

interface Tally {
  usageCounts: CodexTokenCounts | null;
  usageTotal: CodexTokenCounts | null;
  usageLast: CodexTokenCounts | null;
}

/**
 * Shaped like Codex's recount of a compacted history (`recompute_token_usage`):
 * every component of `last` is zero and only `totalTokens` holds the estimate.
 * A request's usage, the summary one included, always counts its input.
 */
function recountShape(last: CodexTokenUsage): boolean {
  return (last.totalTokens ?? 0) > 0 && !last.inputTokens && !last.cachedInputTokens && !last.outputTokens && !last.cacheWriteInputTokens;
}

/** One number for a cumulative total: every request billed moves it. */
function billedOf(counts: CodexTokenCounts): number {
  return counts.input + counts.cached + counts.cacheWrite + counts.output;
}

function sameCounts(a: CodexTokenCounts | null, b: CodexTokenCounts): boolean {
  return a !== null && a.input === b.input && a.cached === b.cached && a.cacheWrite === b.cacheWrite && a.output === b.output;
}

/** Usage may arrive while another turn runs. The journal holds finished tallies for this process. */
export class CodexUsageReports {
  #finished: LateUsageReports<Tally> | undefined;
  #drainUntil = 0;
  /**
   * The last context size Codex reported, a compaction divider's "before":
   * undefined before any reading (the thread's last count stands in), null
   * once a cut left it unknown.
   */
  #lastReading: number | null | undefined = undefined;
  /** When the turn of the last compaction started: a turn begun before it measured the old conversation. */
  #cutAt: number | null = null;
  /** The size before the last cut Codex did not count: until a reading is taken, Codex sending that reading again is no measure. */
  #cutBefore: number | null = null;
  /**
   * The cumulative totals seen (`billedOf`), in the order they came: token info whose total is one of them billed
   * no request since, so Codex sent an old reading again. One older than the last is never the current context.
   */
  #seenTotals: number[] = [];
  /** The thread's cumulative total at the last notification that carried one, whatever its turn. */
  #previousTotal: CodexTokenCounts | null = null;
  /** The last notification shaped like a recount that billed a request: sent again, it is still no recount. */
  #billedZero: { total: CodexTokenCounts; estimate: number } | null = null;
  /**
   * This process opened on a thread already pending after a cut it never saw: a reading shaped like a recount
   * outside a compaction item can only be the old one sent again.
   */
  #inherited = false;
  /** The total billed when that cut ended: a reading shaped like a recount carrying it is the old one, even in an item. */
  #inheritedBilled: number | null = null;

  get drainMs(): number { return Math.max(0, this.#drainUntil - performance.now()); }

  finish(turn: CodexTurn): void {
    if (turn.turnId === null || !turn.ctx.openLateUsage) return;
    // A turn that ended without its native completion expects no late usage, and leaves an earlier turn's window open.
    if (turn.nativeFinished) this.#drainUntil = performance.now() + USAGE_DRAIN.ms;
    this.#finished ??= turn.ctx.openLateUsage<Tally>();
    const { id, startedAt } = turn.ctx.turn;
    const { usageCounts, usageTotal, usageLast } = turn;
    this.#finished.save(turn.turnId, { id, startedAt, tally: { usageCounts, usageTotal, usageLast } });
  }

  /**
   * The app-server opened the thread. One still pending after a cut, its
   * meter's count before the cut and the total billed then are the reference
   * for whatever Codex sends next, a reading before the first turn included.
   */
  opened(ctx: SessionContext): void {
    const context = ctx.thread.context;
    if (this.#lastReading !== undefined || context?.pending !== true) return;
    this.#lastReading = null;
    this.#inherited = true;
    this.#cutBefore = context.before ?? null;
    this.#inheritedBilled = context.billed ?? null;
    if (context.billed !== undefined) this.#seenTotals = [context.billed];
  }

  clear(): void {
    this.#finished?.close();
    this.#finished = undefined;
  }

  /** A `contextCompaction` item began: the size before it is the last reading. */
  compactionStarted(turn: CodexTurn): void {
    turn.compaction ??= { reading: null, before: this.#before(turn) };
  }

  /** The item completed: its sizes, after the cut null when Codex counted nothing, so the meter shows pending. */
  compactionEnded(turn: CodexTurn, report?: ((use: Omit<ContextUse, 'at'>) => void) | null): { preTokens: number | null; postTokens: number | null } {
    const before = turn.compaction ? turn.compaction.before : this.#before(turn);
    const sizes = { preTokens: before, postTokens: turn.compaction?.reading ?? null };
    turn.compaction = null;
    this.#lastReading = sizes.postTokens;
    this.#inherited = false;
    // Two cuts with no reading between: the old reading is still the one Codex may send again.
    this.#cutBefore = sizes.postTokens === null ? sizes.preTokens ?? this.#cutBefore : null;
    this.#cutAt = turn.ctx.turn.startedAt;
    // The pending meter keeps the total Codex had billed, so a new process tells an old reading sent again from a new one.
    const billed = sizes.postTokens === null ? this.#seenTotals.at(-1) : undefined;
    if (billed !== undefined) report?.({ tokens: 0, window: null, pending: true, billed });
    return sizes;
  }

  #before(turn: CodexTurn): number | null {
    return this.#lastReading === undefined ? contextTokens(turn.ctx.thread.context) : this.#lastReading;
  }

  /**
   * The context reading a usage notification carries, for the meter. Inside a
   * compaction item, Codex's recount of the compacted history is the size the
   * divider names; a request's usage there (a summary written locally) is
   * billed but measured the old context, so the meter skips it. A late reading from a turn begun before the last compaction
   * still bills that turn, but measured the old conversation: the meter skips it.
   */
  update(params: Record<string, unknown>, current: CodexTurn | null): Omit<ContextUse, 'at'> | null {
    const { use, startedAt, recount, newTotal, total, stale } = this.#read(params, current);
    if (!use || stale) return null;
    if (startedAt !== null && this.#cutAt !== null && startedAt < this.#cutAt) return null;
    // A recount counts in its compaction item, or late after a cut this process saw; any other is one sent again,
    // and so is one carrying the total billed when a cut this process never saw ended.
    const counted = recount && (this.#inherited ? current?.compaction != null && (total === null || total !== this.#inheritedBilled) : true);
    if (this.#lastReading === null && !counted) {
      // Until Codex measures a cut it did not count, token info whose total billed nothing since is an old reading sent again.
      // A request billed after the cut measures the compacted context, whatever its size.
      if (newTotal === false) return null;
      // With no total to compare, an old reading is one not below the count before the cut; without any total, that count itself.
      const before = this.#cutBefore;
      if (newTotal === null && before !== null && (use.hasTotal ? use.tokens >= before : use.tokens === before)) return null;
    }
    if (current?.compaction) {
      // The summary request is billed above but measured the old context: the meter skips it.
      if (!recount) return null;
      current.compaction.reading = use.tokens;
    }
    this.#lastReading = use.tokens;
    this.#inherited = false;
    const { hasTotal: _, ...reading } = use;
    return reading;
  }

  /**
   * The reading, the start of the turn it belongs to, and whether it is the
   * recount: shaped like one and, when Codex sends the thread's cumulative
   * total, adding nothing to the last request's, since a recount bills no
   * request. A zero-shaped notification that billed one, sent again with
   * the same total and estimate, is still not a recount.
   */
  #read(params: Record<string, unknown>, current: CodexTurn | null): { use: (Omit<ContextUse, 'at'> & { hasTotal: boolean }) | null; startedAt: number | null; recount: boolean; newTotal: boolean | null; total: number | null; stale: boolean } {
    const usage = params['tokenUsage'] as { total?: CodexTokenUsage; last?: CodexTokenUsage; modelContextWindow?: number } | undefined;
    if (!usage?.last) return { use: null, startedAt: null, recount: false, newTotal: null, total: null, stale: false };
    const { last, total } = usage;
    const turnId = typeof params['turnId'] === 'string' ? params['turnId'] : null;
    const turn = turnId !== null && turnId === current?.turnId ? current : null;
    const finished = turnId !== null && !turn ? this.#finished?.load(turnId) : undefined;
    const tally = turn ?? finished?.tally;
    const cumulative = total ? countsOf(total) : null;
    // A total that moved since the last notification billed a request; with nothing to compare, the shape alone tells.
    const billed = cumulative !== null && this.#previousTotal !== null && !sameCounts(this.#previousTotal, cumulative);
    const billedTotal = cumulative ? billedOf(cumulative) : null;
    const seen = billedTotal === null ? -1 : this.#seenTotals.indexOf(billedTotal);
    const newTotal = billedTotal === null || this.#seenTotals.length === 0 ? null : seen < 0;
    // A total seen before a later one: Codex sent a reading older than the last it measured.
    const stale = seen >= 0 && seen < this.#seenTotals.length - 1;
    if (billedTotal !== null && seen < 0) this.#seenTotals = [...this.#seenTotals, billedTotal].slice(-SEEN_TOTALS);
    const estimate = last.totalTokens ?? 0;
    if (recountShape(last) && billed && cumulative) this.#billedZero = { total: cumulative, estimate };
    const repeated = cumulative !== null && this.#billedZero !== null && this.#billedZero.estimate === estimate && sameCounts(this.#billedZero.total, cumulative);
    const recount = recountShape(last) && !billed && !repeated;
    if (cumulative) this.#previousTotal = cumulative;
    if (tally) {
      const latest = countsOf(last);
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
    const breakdown = typeof last.inputTokens === 'number' && typeof last.outputTokens === 'number' && !recount
      ? { input: last.inputTokens - cache, cache, output: last.outputTokens } : undefined;
    const tokens = last.totalTokens ?? (breakdown ? breakdown.input + cache + breakdown.output : null);
    const startedAt = finished?.startedAt ?? null;
    return { use: tokens === null ? null : { tokens, window: usage.modelContextWindow ?? null, ...(breakdown ? { breakdown } : {}), hasTotal: cumulative !== null }, startedAt, recount, newTotal, total: billedTotal, stale };
  }
}
