import { afterEach, expect, test } from 'vitest';
import { flushSync } from 'svelte';
import type { ThreadSummary } from '@boite/contracts';
import { FakeClient } from '../fake-client';
import type { SearchText } from '../palette-search';
import { ThreadSearch } from '../palette-threads.svelte';
import { Store } from '../store.svelte';
import { workspace } from '../workspace.svelte';

const LONG = 400;
let client: FakeClient, store: Store;
let stop: (() => void) | undefined;
afterEach(() => { stop?.(); stop = undefined; store.detach(); client.close(); localStorage.clear(); });

async function longList(): Promise<void> {
  client = new FakeClient({ delayMs: 0 }); store = new Store(); store.attach(client); await store.connect();
  const row = $state.snapshot(store.threads.find(thread => thread.id === 't-trace')!) as ThreadSummary;
  store.threads = Array.from({ length: LONG }, (_, at) => ({ ...row, id: `t-row-${at}`, title: `Row ${at}`, pinned: false, unread: false, status: 'idle' as const, backgroundWork: null }));
}

/** How many entries of `now` are not the object `before` held there. */
const made = <T>(before: readonly T[], now: readonly T[]) => now.filter((entry, at) => entry !== before[at]).length;

test('one conversation that changes is the only one read again, and one that only works asks nothing of the lists', async () => {
  await longList();
  let drawn = 0;
  stop = $effect.root(() => { $effect(() => { void store.glances.all; drawn++; }); });
  flushSync();
  const { all, runs } = store.glances, read = runs.map(run => run.glances);
  expect(all).toHaveLength(LONG);

  store.threads[200]!.unread = true;
  flushSync();
  expect(made(all, store.glances.all)).toBe(1);
  expect(made(read, store.glances.runs.map(run => run.glances))).toBe(1);
  expect(store.glances.of('t-row-200')?.listed).toBe('done');
  expect(drawn).toBe(2);

  store.threads[200]!.updatedAt += 1000;
  flushSync();
  expect(drawn).toBe(2);
});

test('opening an unread conversation keeps every other row of the list', async () => {
  await longList();
  store.threads = [{ ...store.threads[0]!, id: 't-trace', unread: true }, ...store.threads.slice(1)];
  const rows = store.threads, before = store.glances.all;
  await store.open('t-trace');
  expect(store.threads).toBe(rows);
  expect(store.glances.of('t-trace')?.unread).toBe(false);
  expect(made(before, store.glances.all)).toBe(1);
});

test('one conversation that changes sorts the rows of its own project alone', async () => {
  await longList();
  const [here, there] = store.projects.map(project => project.id);
  store.threads.forEach((thread, at) => { thread.projectId = at % 2 ? here! : there!; });
  const read = { [here!]: 0, [there!]: 0 };
  stop = $effect.root(() => {
    for (const id of [here!, there!]) $effect(() => { void store.glancesOf(id); read[id]!++; });
  });
  flushSync();
  store.threads[201]!.unread = true;
  flushSync();
  expect(store.glancesOf(here!)).toHaveLength(LONG / 2);
  expect(read).toEqual({ [here!]: 2, [there!]: 1 });
});

test('the palette cuts a title in words once, whatever is typed, and again only for the one that changes', async () => {
  await longList();
  const search = new ThreadSearch({ ...workspace.machines[0]!, store }, { shelved: () => [], several: () => false });
  stop = $effect.root(() => { $effect(() => { void search.items; }); });
  flushSync();
  const words = () => search.items.map(item => (item.fields as SearchText[])[0]!.words);
  const cut = words();
  expect(cut).toHaveLength(LONG);
  expect(made(cut, words())).toBe(0);
  store.threads[3]!.pinned = true;
  flushSync();
  expect(made(cut.slice(64), words().slice(64))).toBe(0);
});

test('the archived conversations that come a moment after the palette opened are read ahead too', async () => {
  await longList();
  const row = store.threads[0]!;
  let shelved = $state.raw<ThreadSummary[]>([]);
  const search = new ThreadSearch({ ...workspace.machines[0]!, store }, { shelved: () => shelved, several: () => false });
  const steps: number[] = [];
  stop = $effect.root(() => { $effect(() => { steps.push(search.prepare().length); }); });
  flushSync();
  shelved = Array.from({ length: 65 }, (_, at) => ({ ...$state.snapshot(row) as ThreadSummary, id: `t-shelved-${at}` as ThreadSummary['id'], archived: true }));
  flushSync();
  expect(steps).toEqual([Math.ceil(LONG / 64), Math.ceil(LONG / 64) + 2]);
});
