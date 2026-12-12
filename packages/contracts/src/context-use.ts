import type { Timestamp } from './ids';

/**
 * How full the agent's context is, as of the last request it made: `tokens`
 * is what that request carried (input plus cache reads and writes), `window`
 * the model's context window when the agent says it, null when it does not.
 * Null on a thread whose agent never reported it.
 */
export interface ContextUse {
  /** Disjoint counts from the last request, when the provider reports them. */
  breakdown?: { input: number; cache: number; output: number };
  tokens: number;
  window: number | null;
  at: Timestamp;
  /**
   * The agent compacted its context and has not said yet what is left: the
   * reading before the cut is gone, `tokens` is 0 and measures nothing, and
   * the meter shows it as pending until the agent's next reading replaces it.
   * Read the count through `contextTokens`, which is null then.
   */
  pending?: true;
  /**
   * While pending, the count measured before the cut, when known: a reading
   * not below it measured the old conversation, which an agent resumed in a
   * new process may send again before measuring the compacted one.
   */
  before?: number;
  /**
   * While pending, the agent's cumulative billed count when the cut ended, in
   * the driver's own unit: a reading that carries this same cumulative count
   * billed no request since, so it is an old reading sent again.
   */
  billed?: number;
}

/** What the context holds as last measured, or null when nothing measured it (no reading, or one pending after a compaction). */
export function contextTokens(context: ContextUse | null | undefined): number | null {
  return context == null || context.pending === true ? null : context.tokens;
}
