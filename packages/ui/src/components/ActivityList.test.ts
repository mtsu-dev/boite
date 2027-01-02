import { afterEach, expect, test, vi } from 'vitest';
import type { ThreadSummary } from '@boite/contracts';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { workspace } from '../lib/workspace.svelte';
import { announcements, MOVED_ID } from '../lib/announcements.svelte';
import { appUpdater, type UpdateSnapshot } from '../lib/app-update.svelte';
import { inbox } from '../lib/inbox.svelte';
import { activityReturn } from '../lib/activity-return.svelte';
import { strings } from '../lib/strings';
import ActivityList from './ActivityList.svelte';

let mounted: ReturnType<typeof mount> | undefined;
let client: FakeClient;
let store: Store;
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  store?.detach(); client?.close();
  workspace.machines = [];
  announcements.follow(null, false);
  history.replaceState(null, '', '/');
  document.body.innerHTML = ''; localStorage.clear();
});

test('Filing finished threads and failures leaves news, permissions and questions to review', async () => {
  history.replaceState(null, '', '/?announcements=seed');
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  // The seed's two idle threads become a failure and a thread its agent put toward Done; t-scheduler waits on a question and t-bench on a permission.
  const byId = (id: string) => store.threads.find(thread => thread.id === id)!;
  const [failed, done, asks, allow] = [byId('t-trace'), byId('t-descriptors'), byId('t-scheduler'), byId('t-bench')];
  store.threads = store.threads.map(thread =>
    thread.id === failed.id ? { ...thread, status: 'error', unread: true }
      : thread.id === done.id ? { ...thread, status: 'idle', unread: true, agentDoneAt: 1, backgroundWork: null, backgroundWait: null }
        : thread);
  const call = vi.spyOn(client, 'call');
  workspace.machines = [{ id: 'local', label: 'Local', store }];
  mounted = mount(ActivityList, { target: document.body, props: { store } });
  await settle();
  const listed = () => [...document.querySelectorAll<HTMLElement>('[data-thread-id]')].map(row => row.dataset.threadId);
  expect(listed()).toEqual(expect.arrayContaining([failed.id, done.id, asks.id, allow.id]));
  // The news comes after it all, under the updates.
  await vi.waitFor(async () => { await settle(); expect(document.querySelectorAll('[data-testid=announcement]')).toHaveLength(2); });
  const news = document.querySelector('[data-testid=activity-news]')!;
  expect(news.compareDocumentPosition(document.querySelector('[data-testid=activity-updates]')!) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
  expect(news.nextElementSibling).toBeNull();

  const file = document.querySelector<HTMLButtonElement>('[data-testid=activity-mark-finished]')!;
  expect(file.textContent).toBe('Move to Done (2)');
  expect(document.querySelectorAll('[data-testid=activity-mark-all-read]')).toHaveLength(1);
  file.click();
  await vi.waitFor(async () => { await settle(); expect(listed()).not.toContain(done.id); expect(listed()).not.toContain(failed.id); });
  expect(call.mock.calls.some(([method]) => method === 'announcements.markRead')).toBe(false);
  expect(document.querySelectorAll('[data-testid=announcement]')).toHaveLength(2);
  news.querySelector<HTMLButtonElement>('[data-testid=activity-mark-all-read]')!.click();
  await vi.waitFor(async () => { await settle(); expect(document.querySelector('[data-testid=activity-news]')).toBeNull(); });
  expect(call).toHaveBeenCalledWith('announcements.markRead', { ids: ['seed-release', 'seed-warning'] });
  // The requests remain, and nothing else is left to clear.
  expect(new Set(listed())).toEqual(new Set([asks.id, allow.id]));
  expect(document.querySelector('[data-testid=activity-mark-all-read]')).toBeNull();
  // The core is told, thread by thread, so every client of the machine drops the same rows.
  const marked = call.mock.calls.filter(([method]) => method === 'threads.markRead').map(([, params]) => (params as { threadId: string }).threadId);
  expect(marked.sort()).toEqual([failed.id, done.id].sort());
});

test('with only questions waiting, Mark news as read dismisses every news card, the move to Release included', async () => {
  history.replaceState(null, '', '/?announcements=seed');
  const moved = { at: '2026-12-04T09:00:00Z', from: '2.0.0-nightly.20261203.1', seen: false };
  const before = appUpdater.snapshot;
  appUpdater.snapshot = { phase: 'current', currentVersion: '2.0.0', currentChannel: 'stable', channel: 'stable', version: null, notes: null,
    publishedAt: null, received: 0, total: null, error: null, supported: true, movedToRelease: moved } satisfies UpdateSnapshot;
  const seen = vi.spyOn(appUpdater, 'markMovedSeen').mockImplementation(async () => {
    appUpdater.snapshot = { ...appUpdater.snapshot, movedToRelease: { ...moved, seen: true } };
  });
  try {
    client = new FakeClient({ delayMs: 0 });
    store = new Store(); store.attach(client); await store.connect();
    const call = vi.spyOn(client, 'call');
    workspace.machines = [{ id: 'local', label: 'Local', store }];
    mounted = mount(ActivityList, { target: document.body, props: { store } });
    await vi.waitFor(async () => { await settle(); expect(document.querySelectorAll('[data-testid=announcement]')).toHaveLength(3); });
    // Nothing among the threads to mark: the seed's two threads ask a question and a permission.
    expect(document.querySelector('[data-testid=activity-updates]')).toBeNull();
    document.querySelector<HTMLButtonElement>('[data-testid=activity-mark-all-read]')!.click();
    await vi.waitFor(async () => { await settle(); expect(document.querySelector('[data-testid=activity-news]')).toBeNull(); });
    expect(call).toHaveBeenCalledWith('announcements.markRead', { ids: ['seed-release', 'seed-warning'] });
    expect(seen).toHaveBeenCalledOnce();
    expect(announcements.items.find(item => item.id === MOVED_ID)).toMatchObject({ read: true });
    expect(announcements.unread).toBe(0);
    expect(call.mock.calls.some(([method]) => method === 'threads.markRead')).toBe(false);
    expect(document.querySelector('[data-testid=activity-mark-all-read]')).toBeNull();
  } finally {
    seen.mockRestore();
    appUpdater.snapshot = before;
  }
});

test('with nothing but the news in Activity, Mark news as read dismisses every card beside the empty state', async () => {
  history.replaceState(null, '', '/?announcements=seed');
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  store.threads = [];
  const call = vi.spyOn(client, 'call');
  workspace.machines = [{ id: 'local', label: 'Local', store }];
  mounted = mount(ActivityList, { target: document.body, props: { store } });
  await vi.waitFor(async () => { await settle(); expect(document.querySelectorAll('[data-testid=announcement]')).toHaveLength(2); });
  expect(document.querySelector('[data-testid=activity-empty]')).not.toBeNull();
  expect(document.querySelectorAll('[data-testid=activity-mark-all-read]')).toHaveLength(1);
  document.querySelector<HTMLButtonElement>('[data-testid=activity-news] [data-testid=activity-mark-all-read]')!.click();
  await vi.waitFor(async () => { await settle(); expect(document.querySelector('[data-testid=activity-news]')).toBeNull(); });
  expect(call).toHaveBeenCalledWith('announcements.markRead', { ids: ['seed-release', 'seed-warning'] });
});

/** The seed over the fake core: t-scheduler asks a question, t-bench a permission, t-trace failed, t-descriptors finished by its agent. */
async function seeded(): Promise<void> {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  store.threads = store.threads.map(thread =>
    thread.id === 't-trace' ? { ...thread, status: 'error', unread: true }
      : thread.id === 't-descriptors' ? { ...thread, status: 'idle', unread: true, agentDoneAt: 1, backgroundWork: null, backgroundWait: null }
        : thread);
  workspace.machines = [{ id: 'local', label: 'Local', store }];
}
const listed = () => [...document.querySelectorAll<HTMLElement>('[data-thread-id]')].map(row => row.dataset.threadId);

test('requests filter by type with their numbers; the way back from a thread keeps the filter, and a type answered gives the whole list back', async () => {
  await seeded();
  mounted = mount(ActivityList, { target: document.body, props: { store } });
  await settle();
  const filters = () => [...document.querySelectorAll<HTMLElement>('[data-testid=activity-filter]')]
    .map(button => [button.dataset.kind, button.querySelector('.ui-label')!.textContent, button.querySelector('.n')!.textContent, button.getAttribute('aria-pressed')]);
  expect(filters()).toEqual([
    ['all', strings.activity.filter.all, '3', 'true'],
    ['question', strings.activity.filter.question, '1', 'false'],
    ['permission', strings.activity.filter.permission, '1', 'false'],
    ['failed', strings.activity.filter.failed, '1', 'false']
  ]);
  const pick = (kind: string) => document.querySelector<HTMLButtonElement>(`[data-testid=activity-filter][data-kind=${kind}]`)!.click();
  pick('question');
  await settle();
  // The questions alone: no permission, no failure, no update under them.
  expect(listed()).toEqual(['t-scheduler']);
  expect(document.querySelector('[data-testid=activity-updates]')).toBeNull();
  // Out to the thread an answer opened, then back by the way back: the same filter.
  await unmount(mounted!);
  activityReturn.back = { scroll: 0, index: 0 };
  mounted = mount(ActivityList, { target: document.body, props: { store } });
  await settle();
  expect(filters().find(([kind]) => kind === 'question')?.[3]).toBe('true');
  expect(listed()).toEqual(['t-scheduler']);
  // The question answered, its type empties: every request again.
  const question = store.pendingQuestions.find(entry => entry.threadId === 't-scheduler')!;
  await store.skipQuestion('t-scheduler', question.id);
  await vi.waitFor(async () => { await settle(); expect(filters().map(([kind, , , pressed]) => [kind, pressed])).toEqual([['all', 'true'], ['permission', 'false'], ['failed', 'false']]); });
  expect(listed()).toEqual(expect.arrayContaining(['t-bench', 't-trace', 't-descriptors']));
  // A visit by hand starts on every request.
  pick('failed');
  await settle();
  await unmount(mounted!);
  activityReturn.back = null;
  mounted = mount(ActivityList, { target: document.body, props: { store } });
  await settle();
  expect([inbox.kind, filters()[0]![3]]).toEqual(['all', 'true']);
});

test("Activity's head carries the middle click as one button for the finished threads and the failures: read, not archived", async () => {
  await seeded();
  const call = vi.spyOn(client, 'call');
  mounted = mount(ActivityList, { target: document.body, props: { store } });
  await settle();
  const button = document.querySelector<HTMLButtonElement>('[data-testid=activity-mark-finished]')!;
  expect(button.closest('.feed-head')?.querySelector('[data-testid=activity-needs]')).not.toBeNull();
  expect(button.textContent).toBe('Move to Done (2)');
  expect(button.title).toBe(strings.activity.markFinishedHint);
  button.click();
  await vi.waitFor(async () => { await settle(); expect(document.querySelector('[data-testid=activity-mark-finished]')).toBeNull(); });
  const marked = call.mock.calls.filter(([method]) => method === 'threads.markRead').map(([, params]) => (params as { threadId: string }).threadId);
  expect(marked.sort()).toEqual(['t-descriptors', 't-trace']);
  // Nothing archived, and the requests stay.
  expect(call.mock.calls.some(([method]) => method === 'threads.archive' || method === 'threads.remove')).toBe(false);
  expect(listed()).toEqual(expect.arrayContaining(['t-scheduler', 't-bench']));
  expect(listed()).not.toContain('t-trace');
});

test('with only failures left, Move to Done still clears them from the head', async () => {
  await seeded();
  store.threads = store.threads.map(thread => thread.id === 't-descriptors' ? { ...thread, unread: false } : thread);
  mounted = mount(ActivityList, { target: document.body, props: { store } });
  await settle();
  expect(document.querySelector('[data-testid=activity-updates]')).toBeNull();
  const button = document.querySelector<HTMLButtonElement>('[data-testid=activity-mark-finished]')!;
  expect(button.textContent).toBe('Move to Done (1)');
  button.click();
  await vi.waitFor(async () => { await settle(); expect(listed()).not.toContain('t-trace'); });
  expect(document.querySelector('[data-testid=activity-mark-finished]')).toBeNull();
});

test('the failure filter counts the sub-agent when its parent is idle', async () => {
  await seeded();
  const parent = { ...store.threads.find(t => t.id === 't-trace')!, id: 'idle-parent', status: 'idle' as const, unread: false };
  store.threads = [...store.threads, parent, { ...parent, id: 'failed-child', status: 'error', unread: true, parentThreadId: parent.id }];
  mounted = mount(ActivityList, { target: document.body, props: { store } });
  await settle();
  const failed = document.querySelector<HTMLButtonElement>('[data-testid=activity-filter][data-kind=failed]')!;
  expect(failed.querySelector('.n')!.textContent).toBe('2');
  failed.click();
  await settle();
  expect(listed()).toEqual(expect.arrayContaining(['t-trace', parent.id, 'failed-child']));
  expect(listed()).not.toContain('t-scheduler');
});

test('requests keep their place under the mouse: one that comes goes last, and the order settles once the mouse leaves', async () => {
  await seeded();
  mounted = mount(ActivityList, { target: document.body, props: { store } });
  await settle();
  const before = listed();
  expect(before.length).toBeGreaterThan(2);
  const point = (target: Element) => target.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerType: 'mouse' }));
  const change = async (id: string, fields: Partial<ThreadSummary>) => { store.threads = store.threads.map(thread => thread.id === id ? { ...thread, ...fields } : thread); await settle(); };
  const add = async (id: string, updatedAt: number) => { store.threads = [...store.threads, { ...store.threads.find(thread => thread.id === 't-trace')!, id, updatedAt }]; await settle(); };
  point(document.querySelector('[data-testid=activity-list]')!);
  const last = Date.now() + 60_000;
  const asking = before.filter(id => id === 't-scheduler' || id === 't-bench');
  await change(asking[1]!, { updatedAt: last });
  expect(listed()).toEqual(before);
  await add('t-later', last + 1);
  await add('t-latest', last + 2);
  // Nothing above them in the whole page: neither the ones there, Updates included, nor the first newcomer move.
  expect(listed()).toEqual([...before, 't-later', 't-latest']);
  // An update that starts to ask, and a request that turns into an update, stay where they are too.
  const titles = () => [...document.querySelectorAll('[data-testid=activity-updates], [data-thread-id]')].map(node => (node as HTMLElement).dataset.threadId ?? 'updates');
  const places = titles();
  expect(places.indexOf('updates')).toBe(before.indexOf('t-descriptors'));
  await change('t-descriptors', { status: 'error', agentDoneAt: null });
  await change('t-trace', { status: 'idle', agentDoneAt: 1 });
  expect(titles()).toEqual(places);
  await change('t-descriptors', { status: 'idle', agentDoneAt: 1 });
  await change('t-trace', { status: 'error', agentDoneAt: null });
  // One that left and comes back is a newcomer.
  const gone = store.threads.find(thread => thread.id === 't-trace')!;
  store.threads = store.threads.filter(thread => thread !== gone); await settle();
  store.threads = [...store.threads, gone]; await settle();
  expect(listed()).toEqual([...before.filter(id => id !== 't-trace'), 't-later', 't-latest', 't-trace']);
  point(document.body);
  await settle();
  expect(listed().slice(0, 2)).toEqual([asking[1], asking[0]]);
  expect(titles().at(-2)).toBe('updates');
  expect(listed().indexOf('t-latest')).toBeLessThan(listed().indexOf('t-later'));
});

test('the filters wait for the mouse to leave the requests they would push down', async () => {
  await seeded();
  const all = store.threads;
  store.threads = all.filter(thread => thread.id === 't-scheduler');
  mounted = mount(ActivityList, { target: document.body, props: { store } });
  await settle();
  const point = (target: Element) => target.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerType: 'mouse' }));
  const filters = () => document.querySelector('[data-testid=activity-filters]');
  point(document.querySelector('[data-testid=activity-list]')!);
  store.threads = all;
  await settle();
  expect(listed()).toContain('t-bench');
  expect(filters()).toBeNull();
  point(document.body);
  await settle();
  expect(filters()).not.toBeNull();
});

test('hundreds of failures draw the rows around the screen, the head still counting them all', async () => {
  await seeded();
  const failed = store.threads.find(thread => thread.id === 't-trace')!;
  store.threads = [...store.threads, ...Array.from({ length: 300 }, (_, n) => ({ ...failed, id: `t-many-${n}` }))];
  mounted = mount(ActivityList, { target: document.body, props: { store } });
  await settle();
  expect(listed().length).toBeGreaterThan(3);
  expect(listed().length).toBeLessThan(40);
  expect(document.querySelector<HTMLElement>('[data-testid=activity-needs]')!.dataset.count).toBe('303');
});
