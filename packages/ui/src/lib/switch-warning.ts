import type { ThreadSummary } from '@boite/contracts';

/** Past this many tokens a thread holds far more than a new session is handed. */
const SWITCH_WARNING_TOKENS = 200_000;

export { CACHE_LIFETIME_MS, switchResetsCache, type CacheKey } from '@boite/contracts';

/**
 * On a long conversation, a fresh session would only receive excerpts.
 * Ask the core whether the target account can resume its saved session first.
 */
export function switchDropsHistory(thread: Pick<ThreadSummary, 'accountId' | 'context'>, accountId: string): boolean {
  return accountId !== thread.accountId && (thread.context?.tokens ?? 0) > SWITCH_WARNING_TOKENS;
}
