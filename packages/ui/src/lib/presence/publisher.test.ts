import { expect, test } from 'vitest';
import type { Store } from '../store.svelte';
import { dayEdges } from '../usage';
import { tokensToday } from './publisher.svelte';

const usage = (input: number, output: number, cacheRead: number, cacheWrite: number) => ({ inputTokens: input, outputTokens: output, cacheReadTokens: cacheRead, cacheWriteTokens: cacheWrite, costUsdEquivalent: null });

test('the tokens of the day are every token since local midnight, cache included, and nothing from a machine that cannot say', async () => {
  const now = new Date(2026, 10, 29, 15, 30).getTime();
  const asked: unknown[] = [];
  const store = (answer: () => Promise<unknown>, connection = 'ready') => ({ connection, client: { call: async (method: string, params: unknown) => { asked.push([method, params]); return answer(); } } }) as unknown as Store;
  const rows = [{ usage: usage(1_000, 200, 3_000_000, 50_000) }, { usage: usage(10, 5, 0, 0) }];
  expect(await tokensToday(store(async () => ({ rows })), now)).toBe(3_051_215);
  expect(asked).toEqual([['usage.history', { edges: dayEdges(1, now) }]]);
  expect(dayEdges(1, now)).toEqual([new Date(2026, 10, 29).getTime(), new Date(2026, 10, 30).getTime()]);
  expect(await tokensToday(store(async () => { throw new Error('older core'); }), now)).toBeNull();
  expect(await tokensToday(store(async () => ({ rows }), 'connecting'), now)).toBeNull();
});
