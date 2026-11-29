import { expect, test } from 'vitest';
import type { Store } from '../store.svelte';
import { dayEdges } from '../usage';
import { storeWork, tokensToday } from './publisher.svelte';

const usage = (input: number, output: number, cacheRead: number, cacheWrite: number) => ({ inputTokens: input, outputTokens: output, cacheReadTokens: cacheRead, cacheWriteTokens: cacheWrite, costUsdEquivalent: null });

test('the tokens of the day are every token since local midnight, cache included, private conversations left out, and nothing from a machine that cannot say', async () => {
  const now = new Date(2026, 10, 29, 15, 30).getTime();
  const asked: [string, unknown][] = [];
  const store = (answer: () => Promise<unknown>, connection = 'ready') => ({ connection, threads: [], client: { call: async (method: string, params: unknown) => { asked.push([method, params]); return answer(); } } }) as unknown as Store;
  const rows = [{ usage: usage(1_000, 200, 3_000_000, 50_000) }, { usage: usage(10, 5, 0, 0) }];
  const none = usage(0, 0, 0, 0);
  expect(await tokensToday(store(async () => ({ rows, incognito: none })), now)).toBe(3_051_215);
  expect(asked).toEqual([['usage.history', { edges: dayEdges(1, now) }]]);
  expect(dayEdges(1, now)).toEqual([new Date(2026, 10, 29).getTime(), new Date(2026, 10, 30).getTime()]);
  // The private turns the core still counts, archived subagents included, are taken back out.
  expect(await tokensToday(store(async () => ({ rows, incognito: usage(1_000, 200, 0, 0) })), now)).toBe(3_051_215 - 1_200);
  // An older core does not say what is private: its machine says nothing rather than its raw total.
  expect(await tokensToday(store(async () => ({ rows })), now)).toBeNull();
  expect(await tokensToday(store(async () => { throw new Error('offline'); }), now)).toBeNull();
  expect(await tokensToday(store(async () => ({ rows, incognito: none }), 'connecting'), now)).toBeNull();
});

test('a subagent started from another machine counts as a sub agent on the machine that runs it', () => {
  const at = { runningSince: 1, requestSince: null, updatedAt: 1, projectId: null, incognito: false, archived: false, status: 'running' };
  const store = { core: { features: { privateLineage: true } }, projects: [], threads: [{ ...at, id: 'own' }, { ...at, id: 'local-child', parentThreadId: 'own' }, { ...at, id: 'for-the-desk', remoteParent: true }] } as unknown as Store;
  expect(storeWork(store).map(each => each.child)).toEqual([false, true, true]);
  // A private conversation and the threads the core marks below it are not counted.
  const secret = { ...store, threads: [...store.threads, { ...at, id: 'secret', incognito: true }, { ...at, id: 'its-child', parentThreadId: 'secret', incognitoParent: true }, { ...at, id: 'its-remote-child', remoteParent: true, incognitoParent: true }] } as unknown as Store;
  expect(storeWork(secret).map(each => each.child)).toEqual([false, true, true]);
  // A core that cannot mark them shows nothing, rather than a private subagent as public work.
  expect(storeWork({ ...secret, core: { features: {} } } as unknown as Store)).toEqual([]);
});
