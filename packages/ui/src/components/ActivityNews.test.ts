import { afterEach, expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { AnnouncementsState } from '@boite/contracts';
import { test } from '../test/fake-client';
import ActivityNews from './ActivityNews.svelte';
import ActivityNewsDot from './ActivityNewsDot.svelte';
import { reactive } from '../test/reactive.svelte';
import { announcements, MOVED_ID } from '../lib/announcements.svelte';
import { appUpdater, type UpdateSnapshot } from '../lib/app-update.svelte';
import { strings } from '../lib/strings';

let view: ReturnType<typeof mount> | undefined;
const before = appUpdater.snapshot;
afterEach(() => {
  if (view) unmount(view, { outro: false });
  view = undefined;
  appUpdater.snapshot = before;
  announcements.follow(null, false);
  history.replaceState(null, '', '/');
  document.body.innerHTML = '';
  vi.restoreAllMocks();
});
const one = <T extends HTMLElement>(testid: string, root: ParentNode = document) => root.querySelector<T>(`[data-testid="${testid}"]`);
const all = (testid: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${testid}"]`)];
const card = (id: string) => document.querySelector<HTMLElement>(`[data-testid=announcement][data-id="${id}"]`)!;
const openCard = (id: string) => { one<HTMLButtonElement>('announcement-open', card(id))!.click(); flushSync(); };
const dismiss = (id: string) => { one<HTMLButtonElement>('announcement-dismiss', card(id))!.click(); flushSync(); };

test('a list in flight cannot follow the app to a different machine', async ({ ready, createStore }) => {
  history.replaceState(null, '', '/?announcements=seed');
  const { client } = await ready();
  const snapshot = await client.call('announcements.list', {});
  let resolve!: (value: AnnouncementsState) => void;
  const pending = new Promise<AnnouncementsState>(done => { resolve = done; });
  vi.spyOn(client, 'call').mockImplementation(() => pending as never);
  announcements.follow(client, true);

  const next = createStore();
  announcements.follow(next.client, false);
  resolve(snapshot);
  await pending;
  expect(announcements.state).toBeNull();
});

test('the dots and Activity of one machine ask its core once, and again after a reconnect', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=seed');
  const { client } = await ready();
  const calls = vi.spyOn(client, 'call');
  const listed = () => calls.mock.calls.filter(([method]) => method === 'announcements.list').length;
  announcements.follow(client, true);
  announcements.follow(client, true);
  announcements.follow(client, true);
  expect(listed()).toBe(1);
  announcements.follow(client, false);
  announcements.follow(client, true);
  expect(listed()).toBe(2);
});

test('a reconnect while no reader is mounted, Settings open say, still asks the list again on the way back', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=seed');
  const { store, client } = await ready();
  const calls = vi.spyOn(client, 'call');
  const listed = () => calls.mock.calls.filter(([method]) => method === 'announcements.list').length;
  view = mount(ActivityNewsDot, { target: document.body, props: { store, id: 'news', place: 'foot' } });
  await vi.waitFor(() => expect(one('activity-news-dot')).not.toBeNull());
  expect(listed()).toBe(1);
  // Settings take the page: no Activity entry is mounted while the socket drops and comes back.
  unmount(view, { outro: false });
  view = undefined;
  client.drop();
  await client.restore();
  await vi.waitFor(() => expect(store.returns).toBe(1));
  expect(listed()).toBe(1);
  // Back on the list, the entry's dot reads the list of this connection, not the one before the drop.
  view = mount(ActivityNewsDot, { target: document.body, props: { store, id: 'news', place: 'foot' } });
  await vi.waitFor(() => expect(listed()).toBe(2));
  // A second reader of the same connection asks nothing more.
  const page = mount(ActivityNews, { target: document.body, props: { store } });
  try {
    await vi.waitFor(() => expect(all('announcement')).toHaveLength(2));
    expect(listed()).toBe(2);
  } finally { unmount(page, { outro: false }); }
});

test('the cards opened and dismissed belong to the core shown: another machine listing the same ids shows them closed and listed', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=seed');
  const first = await ready();
  const second = await ready();
  const props = reactive({ store: first.store });
  view = mount(ActivityNews, { target: document.body, props });
  await vi.waitFor(() => expect(all('announcement')).toHaveLength(2));
  openCard('seed-warning');
  dismiss('seed-release');
  await vi.waitFor(() => expect(all('announcement').map(item => item.dataset.id)).toEqual(['seed-warning']));

  // The other machine's core lists the same seeds, none of them dismissed or opened there.
  props.store = second.store;
  flushSync();
  await vi.waitFor(() => expect(all('announcement').map(item => item.dataset.id)).toEqual(['seed-release', 'seed-warning']));
  expect(one<HTMLButtonElement>('announcement-open', card('seed-warning'))!.getAttribute('aria-expanded')).toBe('false');
  expect(announcements.unread).toBe(2);

  // Back on the first one, the dismissal is its core's.
  props.store = first.store;
  flushSync();
  await vi.waitFor(() => expect(all('announcement').map(item => item.dataset.id)).toEqual(['seed-warning']));
  expect(announcements.unread).toBe(1);
});

test('the cards not dismissed show; opening one shows its whole text and asks the core nothing, Dismiss takes it out of Activity', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=seed');
  const { store, client } = await ready();
  const calls = vi.spyOn(client, 'call');
  view = mount(ActivityNews, { target: document.body, props: { store } });
  // The seeds: a release and a Nightly warning to read; the older news, already read, stays out.
  await vi.waitFor(() => expect(all('announcement').map(item => item.dataset.id)).toEqual(['seed-release', 'seed-warning']));
  expect(one('activity-news')!.querySelector('h2')!.textContent).toBe(strings.announcements.heading);
  const title = one<HTMLButtonElement>('announcement-open', card('seed-release'))!;
  expect(title.textContent).toBe('Boite 2.1 is out');
  expect(title.getAttribute('aria-expanded')).toBe('false');
  // Closed, a card shows its text's first line and no link.
  expect(one('announcement-link')).toBeNull();

  openCard('seed-release');
  expect(title.getAttribute('aria-expanded')).toBe('true');
  // The body is text, its line break kept, and its link leaves for the system browser, never this window.
  expect(one('announcement-body', card('seed-release'))!.textContent).toBe('Mochis can now share a desk.\nThe panel opens twice as fast on large projects.');
  const link = one<HTMLAnchorElement>('announcement-link', card('seed-release'))!;
  expect(link.getAttribute('href')).toBe('https://example.com/boite/release-notes');
  const opened = vi.spyOn(window, 'open').mockReturnValue(null);
  link.click();
  await vi.waitFor(() => expect(opened).toHaveBeenCalledWith('https://example.com/boite/release-notes', '_blank', 'noopener,noreferrer'));
  // Opening the card again folds it; reading it dismisses nothing.
  openCard('seed-release');
  expect(title.getAttribute('aria-expanded')).toBe('false');
  expect(calls.mock.calls.some(([method]) => method === 'announcements.markRead')).toBe(false);
  expect(announcements.unread).toBe(2);

  // Dismiss names its card for a screen reader and clears that one only.
  const button = one<HTMLButtonElement>('announcement-dismiss', card('seed-release'))!;
  expect(button.getAttribute('aria-label')).toBe(`${strings.announcements.dismiss}: Boite 2.1 is out`);
  dismiss('seed-release');
  expect(calls).toHaveBeenCalledWith('announcements.markRead', { ids: ['seed-release'] });
  await vi.waitFor(() => expect(all('announcement').map(item => item.dataset.id)).toEqual(['seed-warning']));
  expect(announcements.unread).toBe(1);

  // The last one dismissed, the section goes.
  dismiss('seed-warning');
  await vi.waitFor(() => expect(one('activity-news')).toBeNull());
  expect(announcements.unread).toBe(0);
});

test('no news, no section: an empty list adds nothing to Activity', async ({ ready }) => {
  const { store, client } = await ready();
  const calls = vi.spyOn(client, 'call');
  view = mount(ActivityNews, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(calls).toHaveBeenCalledWith('announcements.list', {}));
  await vi.waitFor(() => expect(announcements.state).not.toBeNull());
  flushSync();
  expect(one('activity-news')).toBeNull();
});

test('markup from an announcement is shown literally, and a non-HTTPS wire link stays out', async ({ ready }) => {
  const { store, client } = await ready();
  const raw = { id: 'plain-text', at: '2026-12-04', read: false, url: 'http://example.com',
    text: { en: { title: '<mark>Title</mark>', body: '<mark>Body</mark>' } } };
  vi.spyOn(client, 'call').mockResolvedValue({ items: [raw], fetchedAt: 1, error: null, blocked: null });
  view = mount(ActivityNews, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(all('announcement')).toHaveLength(1));
  openCard('plain-text');
  const rendered = card('plain-text');
  expect(one('announcement-open', rendered)!.textContent).toBe(raw.text.en.title);
  expect(one('announcement-body', rendered)!.textContent).toBe(raw.text.en.body);
  expect(rendered.querySelector('mark, a')).toBeNull();
});

test('the move to Release is the first card, and dismissing it marks the notice seen', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=seed');
  const moved = { at: '2026-12-04T09:00:00Z', from: '2.0.0-nightly.20261203.1', seen: false };
  appUpdater.snapshot = { phase: 'current', currentVersion: '2.0.0', currentChannel: 'stable', channel: 'stable', version: null, notes: null,
    publishedAt: null, received: 0, total: null, error: null, supported: true, movedToRelease: moved } satisfies UpdateSnapshot;
  const seen = vi.spyOn(appUpdater, 'markMovedSeen').mockImplementation(async () => {
    appUpdater.snapshot = { ...appUpdater.snapshot, movedToRelease: { ...moved, seen: true } };
  });
  const { store } = await ready();
  view = mount(ActivityNews, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(all('announcement')).toHaveLength(3));
  const first = all('announcement')[0]!;
  expect(first.dataset.id).toBe(MOVED_ID);
  expect(one('announcement-open', first)!.textContent).toBe(strings.appUpdate.movedTitle);
  openCard(MOVED_ID);
  expect(one('announcement-body', first)!.textContent).toBe(strings.appUpdate.movedBody);
  expect(seen).not.toHaveBeenCalled();
  dismiss(MOVED_ID);
  await vi.waitFor(() => expect(seen).toHaveBeenCalledOnce());
  // Seen, it leaves Activity; the core's own cards stay.
  await vi.waitFor(() => expect(all('announcement').map(item => item.dataset.id)).toEqual(['seed-release', 'seed-warning']));
  expect(announcements.items[0]).toMatchObject({ id: MOVED_ID, read: true });
  expect(announcements.unread).toBe(2);
});

test('a failed fetch keeps the last list and says so', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=failed');
  const { store } = await ready();
  view = mount(ActivityNews, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(one('announcements-failed')!.textContent).toBe(strings.announcements.failed));
  expect(all('announcement')).toHaveLength(2);
});

test('the admin policy that stops update checks says why, over the cached news or alone when none was ever received', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=failed&policy=broken');
  const cached = await ready();
  view = mount(ActivityNews, { target: document.body, props: { store: cached.store } });
  await vi.waitFor(() => expect(one('announcements-blocked')!.textContent).toBe(strings.announcements.blocked));
  expect(one('announcements-blocked')!.title).toContain('key updates.app in ');
  expect(all('announcement')).toHaveLength(2);
  unmount(view, { outro: false });
  view = undefined;
  announcements.follow(null, false);

  history.replaceState(null, '', '/?policy=broken');
  const { store, client } = await ready();
  view = mount(ActivityNews, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(announcements.state?.blocked).toMatchObject({ policy: 'updates.app' }));
  flushSync();
  // Nothing cached: the section still stands, with only the sentence, so the reader knows why it stays empty.
  expect(one('activity-news')!.querySelector('h2')!.textContent).toBe(strings.announcements.heading);
  expect(one('announcements-blocked')!.textContent).toBe(strings.announcements.blocked);
  expect(all('announcement')).toHaveLength(0);
  expect(one('announcements-fold')).toBeNull();
  expect(one('activity-news')!.dataset.unread).toBe('0');
  expect((await client.call('announcements.list', {})).items).toEqual([]);
});
