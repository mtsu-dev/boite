import { codexSpark } from '@boite/contracts';
import type { CodexTurnError } from './protocol.ts';
import type { CodexTurn } from './turn.ts';
import type { TurnRefusal } from '../types.ts';
import { errorCodeOf, httpStatusOf } from '../driver-log.ts';
import { isGatewayUsageLimitText, parseUsageLimitReset } from '../usage-limit.ts';

/*
 * What Codex says about availability: a model at capacity, a spent usage
 * window and when it resets. The core retries or resumes on it
 * (`threads/turn-attempts.ts`, `threads/limit-resume.ts`).
 */

/** An `error` notification: a line in the log and the diagnostics, and the code a failure that follows may lack. */
export function turnError(turn: CodexTurn, params: Record<string, unknown>): void {
  const error = params['error'] as CodexTurnError | undefined;
  const willRetry = params['willRetry'] === true;
  const text = error?.message ?? 'the codex agent reported an error';
  const info = error?.codexErrorInfo;
  const code = errorCodeOf(info);
  const status = httpStatusOf(info);
  turn.ctx.diagnostic?.('warn', `Codex reported ${code ?? 'an error'}${status === null ? '' : ` (HTTP ${status})`}${willRetry ? ', it retries' : ', no retry'}: ${text}`, {
    event: willRetry ? 'driver.api.retry' : 'driver.api.error', data: { code, status, willRetry },
  });
  turn.ctx.log('warn', `codex agent: ${text}${willRetry ? ' (retrying)' : ''}`);
  if (willRetry) turn.ctx.reportProgress?.('retrying', text);
  else if (info !== undefined && info !== null) turn.lastErrorInfo = info;
}

/** Spend caps (0.179), of an API key, its project or its organization, or a gateway's. Codex never retries them and names no reset. */
const SPEND_LIMITS = new Set(['apiKeySpendLimitExceeded', 'projectSpendLimitExceeded', 'organizationSpendLimitExceeded', 'gatewaySpendLimitExceeded']);

/**
 * What a failed Codex turn says about availability. The code is the source;
 * the sentences are the ones the agent writes for those codes, for a failure
 * that reached the turn without its code.
 */
export function codexRefusal(info: unknown, message: string | undefined, resetsAt: number | null, model: string | null = null): TurnRefusal | undefined {
  const code = errorCodeOf(info);
  if (code === 'serverOverloaded' || /\bSelected model is at capacity\b/i.test(message ?? '')) return { kind: 'capacity' };
  // No time is read from a spend cap's `message`: a gateway's is its administrator's own words, and for the others Codex writes a fixed sentence.
  const spendLimit = code !== null && SPEND_LIMITS.has(code);
  const isLimit = spendLimit
    || code === 'usageLimitExceeded'
    || code === 'usage_limit_exceeded'
    || /\bYou(?:'ve|\u2019ve|\s+have)\s+hit\s+your\s+usage\s+limit\b/i.test(message ?? '')
    || isGatewayUsageLimitText(message, httpStatusOf(info));
  if (isLimit) return { kind: 'usage-limit', resetsAt: resetsAt ?? (spendLimit ? null : parseUsageLimitReset(message)), ...(model === null ? {} : { model }) };
  return undefined;
}

/**
 * The reset of the latest window a rate limit snapshot reports as spent, in
 * milliseconds, or null when no window is at 100 %. Codex sends `resetsAt` in
 * seconds; the later of two spent windows is the one that blocks.
 */
export function spentWindowReset(snapshot: unknown): number | null {
  if (snapshot === null || typeof snapshot !== 'object') return null;
  let latest: number | null = null;
  for (const key of ['primary', 'secondary']) {
    const window = (snapshot as Record<string, unknown>)[key];
    if (window === null || typeof window !== 'object') continue;
    const { usedPercent, resetsAt } = window as Record<string, unknown>;
    if (typeof usedPercent !== 'number' || usedPercent < 100 || typeof resetsAt !== 'number' || !Number.isFinite(resetsAt)) continue;
    const at = resetsAt * (resetsAt < 1e12 ? 1000 : 1);
    if (latest === null || at > latest) latest = at;
  }
  return latest;
}

/**
 * The account's spent windows across limits, from sparse
 * `account/rateLimits/updated` snapshots: a snapshot names its limit, and one
 * that carries no window changes nothing. Spark's limit, by its id or its
 * name, is a bucket apart from the general one (`codexSpark`).
 */
export class SpentWindows {
  private readonly byLimit = new Map<string, { at: number | null; spark: boolean }>();

  /** True when the snapshot changed what is known. */
  note(snapshot: unknown): boolean {
    if (snapshot === null || typeof snapshot !== 'object') return false;
    const record = snapshot as Record<string, unknown>;
    if (record['primary'] == null && record['secondary'] == null) return false;
    const id = typeof record['limitId'] === 'string' ? record['limitId'] : 'codex';
    const name = typeof record['limitName'] === 'string' ? record['limitName'] : null;
    this.byLimit.set(id, { at: spentWindowReset(snapshot), spark: codexSpark(id) || codexSpark(name) });
    return true;
  }

  /**
   * The latest future reset among spent windows: the one that blocks. Null when
   * none is currently spent. `model`, the one the turn runs, keeps the windows
   * of its bucket; without it, every bucket's count.
   */
  latest(now = Date.now(), model?: string | null): number | null {
    const spark = model == null ? null : codexSpark(model);
    let latest: number | null = null;
    for (const { at, spark: limit } of this.byLimit.values()) {
      if (spark !== null && limit !== spark) continue;
      if (at !== null && at > now && (latest === null || at > latest)) latest = at;
    }
    return latest;
  }
}
