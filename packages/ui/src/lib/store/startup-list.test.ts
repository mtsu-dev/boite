import { expect, test } from 'vitest';
import type { ThreadSummary } from '@boite/contracts';
import type { StartupList } from '../thread-snapshots';
import { listPayload } from './list-payload';
import { archiveWhile, pinWhile } from './optimistic';

const row = (id: string, updatedAt: number): ThreadSummary => ({ id, title: id + 'a'.repeat(300), updatedAt, pinned: false, model: null, archived: false, parentThreadId: null }) as unknown as ThreadSummary;
const rows = Array.from({ length: 200 }, (_, index) => row(`t-${index}`, index));
const since = { cursor: { run: 'journal', seq: 7 }, version: '1.0.0', whole: 1 };
const head = { principal: 'owner' as const, projects: [], collapsed: [] };
/** What a launch reads of a copy of 20 KB, and how many steps its writing took. */
function keep(open: string, agentsOf: (openKept: boolean) => unknown, history: ThreadSummary[] = [], listed = rows): { list: StartupList; bytes: number; steps: number } {
  const work = listPayload(head, listed, open, history, agentsOf, since, 20_000);
  for (let steps = 1; ; steps++) {
    const { done, value } = work.next();
    if (done) return { list: JSON.parse(new TextDecoder().decode(value.plain)) as StartupList, bytes: value.plain.byteLength, steps };
  }
}
const agents = { providers: [{ id: 'echo' }], accounts: [{ id: 'a-echo' }], models: null };

test('the open conversation and its agents come before the other rows of a full copy', () => {
  const asked: boolean[] = [];
  const { list, bytes, steps } = keep('t-0', openKept => { asked.push(openKept); return agents; }, [{ ...row('t-old', 0), title: 'b' }]);
  expect(asked).toEqual([true]);
  expect(list).toMatchObject({ ...head, open: 't-0', agents });
  // The open one, then the newest that fit, in the order of the list.
  expect(list.threads.length).toBeLessThan(rows.length);
  expect(list.threads.map(({ id }) => id)).toEqual(['t-0', ...rows.slice(1 - list.threads.length).map(({ id }) => id)]);
  expect(list.history?.map(({ id }) => id)).toEqual(['t-old']);
  expect(bytes).toBeLessThanOrEqual(20_000);
  // One row at a time, so a list of thousands never holds the page, and none of those past a full copy.
  expect(steps).toBeGreaterThan(list.threads.length);
  expect(steps).toBeLessThan(rows.length);
});

test('a conversation the rows do not hold keeps the providers and accounts its copy asks for without it', () => {
  const asked: boolean[] = [];
  const { list } = keep('t-missing', openKept => { asked.push(openKept); return agents; });
  expect(asked).toEqual([false]);
  expect(list.open).toBeNull();
  expect(list.agents).toEqual(agents);
});

test('agents too large for what the open conversation leaves go whole, and the rows stay', () => {
  const { list } = keep('t-0', () => ({ ...agents, models: { key: 'echo::a-echo', list: 'x'.repeat(30_000) } }));
  expect(list.open).toBe('t-0');
  expect(list.agents).toBeUndefined();
  expect(list.threads.length).toBeGreaterThan(1);
});

test('a copy says where the list stood only when it holds each row as the machine has it', async () => {
  const few = rows.slice(0, 5);
  expect(keep('t-0', () => undefined, [], few).list).toMatchObject({ since, threads: few });
  expect(keep('t-0', () => undefined).list.since).toBeUndefined();
  expect(keep('t-0', () => undefined, [], [...few, { ...few[0]!, id: 't-secret', incognito: true }]).list.since).toBeUndefined();
  let answer!: () => void;
  const pinning = pinWhile([few[1]], true, () => new Promise<void>(resolve => { answer = resolve; }));
  expect(keep('t-0', () => undefined, [], few).list.since).toBeUndefined();
  answer();
  await pinning;
  expect(keep('t-0', () => undefined, [], few).list.since).toEqual(since);
  // Off the list as soon as it is asked: a copy without it is not the machine's list until the core says so.
  const archiving = archiveWhile(() => few, 't-2', new Promise<void>(resolve => { answer = resolve; }));
  const { list } = keep('t-0', () => undefined, [], few);
  expect(list.threads.map(({ id }) => id)).not.toContain('t-2');
  expect(list.since).toBeUndefined();
  answer();
  await archiving;
  expect(keep('t-0', () => undefined, [], few).list.since).toEqual(since);
});
