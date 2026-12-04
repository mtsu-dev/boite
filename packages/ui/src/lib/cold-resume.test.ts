import { describe, expect, it } from 'vitest';
import type { PromptCache, Thread } from '@boite/contracts';
import { COLD_RESUME_TOKENS, coldPrefix } from './cold-resume';
import { CACHE_LIFETIME_MS } from './switch-warning';
import { keepsModel } from './composer-choice';
import type { Choice, Store } from './store.svelte';

const now = 1_800_000_000_000;
const cache = (age: number, more: Partial<PromptCache> = {}): PromptCache =>
  ({ at: now - age, ttlSeconds: 300, source: 'reported', readTokens: 1, model: 'm', accountId: 'a', ...more });
const thread = (tokens: number, promptCache: PromptCache | null, more: { pending?: true; at?: number; cached?: number } = {}) => ({
  model: 'm', accountId: 'a', promptCache,
  context: { tokens, window: 1_000_000, at: more.at ?? now - 10 * 60_000, ...(more.pending ? { pending: true as const } : {}),
    ...(more.cached !== undefined ? { breakdown: { input: tokens - more.cached, cache: more.cached, output: 0 } } : {}) }
});

describe('coldPrefix', () => {
  it('names the tokens a send would process uncached once the timed cache has expired', () => {
    expect(coldPrefix(thread(150_000, cache(301_000)), now)).toBe(150_000);
    expect(coldPrefix(thread(COLD_RESUME_TOKENS, cache(301_000)), now)).toBe(COLD_RESUME_TOKENS);
  });

  it('stays quiet while the cache is warm or kept on a best effort basis, and under the threshold', () => {
    expect(coldPrefix(thread(150_000, cache(299_000)), now)).toBeNull();
    expect(coldPrefix(thread(150_000, cache(1_900_000, { ttlSeconds: 1800, maxSeconds: 3600 })), now)).toBeNull();
    expect(coldPrefix(thread(COLD_RESUME_TOKENS - 1, cache(301_000)), now)).toBeNull();
  });

  it('leaves a cache of another model or account to the switch warnings', () => {
    expect(coldPrefix(thread(150_000, cache(301_000, { model: 'other' })), now)).toBeNull();
    expect(coldPrefix(thread(150_000, cache(301_000, { accountId: 'other' })), now)).toBeNull();
  });

  it('measures nothing right after a compaction', () => {
    expect(coldPrefix(thread(150_000, cache(301_000), { pending: true }), now)).toBeNull();
    expect(coldPrefix({ ...thread(0, null), context: null }, now)).toBeNull();
  });

  it('without a timer, counts an hour since the last reading of an agent that reported cache use', () => {
    expect(coldPrefix(thread(150_000, null, { cached: 140_000, at: now - CACHE_LIFETIME_MS }), now)).toBe(150_000);
    expect(coldPrefix(thread(150_000, null, { cached: 140_000, at: now - CACHE_LIFETIME_MS + 1 }), now)).toBeNull();
    // An agent that reports no cache reads every request whole: a pause changes nothing for it.
    expect(coldPrefix(thread(150_000, null, { cached: 0, at: now - 2 * CACHE_LIFETIME_MS }), now)).toBeNull();
    expect(coldPrefix(thread(150_000, null, { at: now - 2 * CACHE_LIFETIME_MS }), now)).toBeNull();
  });
});

describe('keepsModel', () => {
  // A thread stored on the `default` alias, which the agent resolves to `agent-pick`, while the configured default the chips show is `preset`.
  const store = (configured: string) => ({
    composerChoice: (choice: Choice) => choice.model === 'default' ? { ...choice, model: configured } : choice,
    resolvedChoice: (choice: Choice) => choice.model === 'default' ? { ...choice, model: 'agent-pick' } : choice,
  }) as unknown as Store;
  const stored = { providerId: 'claude', accountId: 'a', permissionMode: 'default', model: 'default', effort: null, speed: null } as unknown as Thread;
  const chips = (model: string): Choice => ({ providerId: 'claude', accountId: 'a', permissionMode: 'default', model, effort: null, speed: null }) as Choice;

  it('is false when a send would first move the thread to another model than the one it runs', () => {
    expect(keepsModel(store('preset'), stored, chips('preset'))).toBe(false);
  });

  it('is true when the chips show what the thread already runs, or for a mochi, which a send never moves', () => {
    expect(keepsModel(store('agent-pick'), stored, chips('agent-pick'))).toBe(true);
    expect(keepsModel(store('preset'), { ...stored, agentSessionId: 'mochi' } as Thread, chips('preset'))).toBe(true);
    expect(keepsModel(store('agent-pick'), stored, chips('other'))).toBe(false);
  });
});
