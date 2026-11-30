import { expect, test, vi } from 'vitest';
import type { Store } from '../store.svelte';
import { dayEdges } from '../usage';
import { FakeClient } from '../fake-client';
import { Store as LiveStore } from '../store.svelte';
import { subagentsAtWork, subagentsWorkingIn, threadsAtWork } from '../work-counts';
import { storeWork, tokensAcross, tokensToday } from './publisher.svelte';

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

test('the presence counts what the Threads button counts, less private work and rows no core vouched for', async () => {
  const client = new FakeClient({ delayMs: 0, working: 3, delegationDemo: true });
  const store = new LiveStore();
  try {
    store.attach(client);
    await store.connect();
    await store.reload();
    const said = (): [number, number] => { const work = storeWork(store); return [work.filter(each => !each.child).length, work.filter(each => each.child).length]; };
    const [agents, subagents] = said();
    expect(agents).toBeGreaterThan(0);
    expect(subagents).toBeGreaterThan(0);
    expect([agents, subagents]).toEqual([threadsAtWork([store]), subagentsAtWork([store])]);
    // A subagent of a private conversation on another machine: the rail of this machine counts it, the presence does not.
    const child = subagentsWorkingIn(store)[0]!;
    store.threads = store.threads.map(thread => thread === child ? { ...thread, incognitoParent: true } : thread);
    expect(said()).toEqual([agents, subagents - 1]);
    // Rows an older core sent, still held after an upgrade until the new list arrives.
    store.threads = store.threads.map(({ incognitoParent: _unsaid, ...thread }) => thread);
    expect(storeWork(store)).toEqual([]);
  } finally {
    client.close();
    store.detach();
  }
});

test('the machines are read for the same day, even when midnight passes between two of them', async () => {
  const asked: unknown[] = [];
  const store = (tokens: number) => ({ connection: 'ready', client: { call: async (_method: string, params: unknown) => { asked.push(params); return { rows: [{ usage: usage(tokens, 0, 0, 0) }], incognito: usage(0, 0, 0, 0) }; } } }) as unknown as Store;
  const before = new Date(2026, 10, 29, 23, 59, 59, 999).getTime();
  const clock = vi.spyOn(Date, 'now').mockReturnValueOnce(before).mockReturnValue(before + 1);
  try {
    expect(await tokensAcross([store(10), store(5), store(0)])).toBe(15);
  } finally {
    clock.mockRestore();
  }
  expect(asked).toEqual([0, 1, 2].map(() => ({ edges: dayEdges(1, before) })));
  expect(await tokensAcross([])).toBeNull();
});
