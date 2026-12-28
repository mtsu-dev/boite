import { quotaWindowDuration, type QuotaWindow } from '@boite/contracts';
import { quotaResetTime } from './format';
import { fill, strings } from './strings';

/**
 * Whether an account is used faster than its window lasts. The estimate is
 * that of an even use since the window began: it knows nothing of the nights,
 * nor of what comes. The native window says the same (crates/app, limits/pace.rs).
 */

const HOUR = 3_600_000;
/** Nothing is said of a window this young, nor of a distance this small, in points. */
const YOUNG = 0.05;
const CLOSE = 5;
/** How far the clock of another machine may be from this one. */
const DRIFT = 10 * 60_000;

export type QuotaVerdict =
  | { kind: 'even' }
  /** By so many points, and when nothing is left at this speed: before it opens again. */
  | { kind: 'ahead'; by: number; endsAt: number }
  | { kind: 'spare'; by: number }
  /** Much was used at once, too early to say where that goes. */
  | { kind: 'early' }
  /** Nothing is left already. */
  | { kind: 'spent' };

export interface QuotaPace {
  /** How much of the time is left, in percent: where the line stands on the bar. */
  line: number;
  verdict: QuotaVerdict;
}

/** Null when nobody says how long the window is or when it opens again, or when that is past. */
export function quotaPace(window: QuotaWindow, now: number): QuotaPace | null {
  const length = quotaWindowDuration(window);
  if (length === null || !(length > 0) || window.resetsAt === null) return null;
  const until = window.resetsAt - now;
  if (until <= 0 || until > length + DRIFT) return null;
  const left = Math.min(until, length);
  const gone = length - left;
  const used = Math.max(0, Math.min(100, window.usedPercent));
  const ahead = used - gone / length * 100;
  const verdict: QuotaVerdict = used >= 100 ? { kind: 'spent' }
    : Math.abs(ahead) <= CLOSE ? { kind: 'even' }
      : gone / length < YOUNG ? { kind: 'early' }
        : ahead > 0 ? { kind: 'ahead', by: ahead, endsAt: now + Math.trunc(gone * (100 - used) / used) }
          : { kind: 'spare', by: -ahead };
  return { line: left / length * 100, verdict };
}

/** Whether nothing is left before the window opens again at this speed, and whether that comes within the hour. */
export function quotaEnds(pace: QuotaPace | null, now: number): 'soon' | 'early' | null {
  if (pace?.verdict.kind !== 'ahead') return null;
  return pace.verdict.endsAt - now <= HOUR ? 'soon' : 'early';
}

/** In words. The short ones leave out when it ends. */
export function paceSaid(pace: QuotaPace | null, now: number, short = false): string | null {
  switch (pace?.verdict.kind) {
    case 'even': return strings.quotas.paceEven;
    case 'spare': return fill(strings.quotas.paceSpare, { percent: String(Math.round(pace.verdict.by)) });
    case 'ahead': {
      const { by, endsAt } = pace.verdict;
      return fill(short ? strings.quotas.paceAhead : strings.quotas.paceAheadUntil, { percent: String(Math.round(by)), time: quotaResetTime(endsAt, now) });
    }
    default: return null;
  }
}

/** What the line on the bar says of itself. */
export function paceLineSaid(pace: QuotaPace): string {
  return fill(strings.quotas.paceLine, { percent: String(Math.round(pace.line)) });
}
