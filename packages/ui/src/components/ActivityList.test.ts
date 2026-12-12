import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { workspace } from '../lib/workspace.svelte';
import { announcements, MOVED_ID } from '../lib/announcements.svelte';
import { appUpdater, type UpdateSnapshot } from '../lib/app-update.svelte';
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

test('Filing finished threads leaves news, failures, permissions and questions to review', async () => {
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

  document.querySelector<HTMLButtonElement>('[data-testid=activity-mark-all-read]')!.click();
  await vi.waitFor(async () => { await settle(); expect(listed()).not.toContain(done.id); });
  expect(call.mock.calls.some(([method]) => method === 'announcements.markRead')).toBe(false);
  expect(document.querySelectorAll('[data-testid=announcement]')).toHaveLength(2);
  news.querySelector<HTMLButtonElement>('[data-testid=activity-mark-all-read]')!.click();
  await vi.waitFor(async () => { await settle(); expect(document.querySelector('[data-testid=activity-news]')).toBeNull(); });
  expect(call).toHaveBeenCalledWith('announcements.markRead', { ids: ['seed-release', 'seed-warning'] });
  // The failure also remains, and nothing else is left to clear.
  expect(new Set(listed())).toEqual(new Set([failed.id, asks.id, allow.id]));
  expect(document.querySelector('[data-testid=activity-mark-all-read]')).toBeNull();
  // The core is told, thread by thread, so every client of the machine drops the same rows.
  const marked = call.mock.calls.filter(([method]) => method === 'threads.markRead').map(([, params]) => (params as { threadId: string }).threadId);
  expect(marked).toEqual([done.id]);
});

test('with only questions waiting, Mark all as read still shows for the Boite team\'s news and dismisses every card, the move to Release included', async () => {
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

test('with nothing but the news in Activity, its heading carries Mark all as read, beside the empty state, and the press dismisses every card', async () => {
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
