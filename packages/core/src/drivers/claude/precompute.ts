/**
 * Claude Code's own background compaction, its "precomputed compact": CLI
 * 2.1.346 carries it (`tengu_precomputed_compact_*`, "Precomputed compact
 * blocked by PreCompact hook: aborted before the summary ran") but did not run
 * it in SDK mode when probed on 2026-12-14. Boite watches for the day it does.
 * A precompute runs the `PreCompact` hook ahead of the CLI's threshold, which
 * Boite sets to the token limit: a `PreCompact` whose context is still below
 * `PRECOMPUTE_BELOW` of the threshold the CLI confirmed it applies (a native
 * threshold it kept is unknown, and then only the trigger tells), or whose trigger is neither `manual` nor
 * `auto`, is one. The hook lets it run, the first one is logged as a warning,
 * and from then on, until the core restarts, the core makes no copy of its
 * own for a Claude thread (`DriverCapabilities.ownBackgroundCompaction`).
 */
export const PRECOMPUTE_BELOW = 0.9;

let seen = false;

/** Whether a `PreCompact` of `trigger`, with the turn's `context` estimate and the CLI's confirmed `threshold`, is a precompute. */
export function isPrecompute(trigger: string, context: number | null, threshold: number | null): boolean {
  if (trigger !== 'manual' && trigger !== 'auto') return true;
  return trigger === 'auto' && context !== null && threshold !== null && context < PRECOMPUTE_BELOW * threshold;
}

/** Records a precompute; true the first time. */
export function notePrecompute(): boolean {
  if (seen) return false;
  seen = true;
  return true;
}

/** Claude Code compacts in the background by itself: a precompute was seen since the core started. */
export function claudePrecomputes(): boolean {
  return seen;
}

/** For tests: forget the precompute seen. */
export function forgetPrecompute(): void {
  seen = false;
}
