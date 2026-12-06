import { expect, test } from 'vitest';
import type { ThreadSummary } from '@boite/contracts';
import { fitList } from './startup-list.svelte';

const row = (id: string, updatedAt: number): ThreadSummary => ({ id, title: 'a'.repeat(300), updatedAt, pinned: false, archived: false, parentThreadId: null }) as unknown as ThreadSummary;
const rows = Array.from({ length: 200 }, (_, index) => row(`t-${index}`, index));
const agents = { providers: [{ id: 'echo' }], accounts: [{ id: 'a-echo' }], models: null };

test('the open conversation and its agents come before the other rows of a full copy', () => {
  const asked: boolean[] = [];
  const fit = fitList(rows, 't-0', 20_000, openKept => { asked.push(openKept); return agents; });
  expect(asked).toEqual([true]);
  expect(fit.open).toBe('t-0');
  expect(fit.agents).toEqual(agents);
  expect(fit.threads.length).toBeLessThan(rows.length);
  expect(fit.left).toBeGreaterThanOrEqual(0);
});

test('a conversation the rows do not hold keeps the providers and accounts its copy asks for without it', () => {
  const asked: boolean[] = [];
  const fit = fitList(rows, 't-missing', 20_000, openKept => { asked.push(openKept); return agents; });
  expect(asked).toEqual([false]);
  expect(fit.open).toBeNull();
  expect(fit.agents).toEqual(agents);
});

test('agents too large for what the open conversation leaves go whole, and the rows stay', () => {
  const fit = fitList(rows, 't-0', 20_000, () => ({ ...agents, models: { key: 'echo::a-echo', list: 'x'.repeat(30_000) } }));
  expect(fit.open).toBe('t-0');
  expect(fit.agents).toBeUndefined();
  expect(fit.threads.length).toBeGreaterThan(1);
});
