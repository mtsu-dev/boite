import { afterEach, expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { AnnouncementsState } from '@boite/contracts';
import { test } from '../test/fake-client';
import AnnouncementsButton from './AnnouncementsButton.svelte';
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
const one = <T extends HTMLElement>(testid: string) => document.querySelector<T>(`[data-testid="${testid}"]`);
const all = (testid: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${testid}"]`)];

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

test('the dot shows what is unread, and opening the list marks what it shows read', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=seed');
  const { store, client } = await ready();
  const marked = vi.spyOn(client, 'call');
  view = mount(AnnouncementsButton, { target: document.body, props: { store } });
  // The seeds: a release and a Nightly warning unread, older news already read.
  await vi.waitFor(() => expect(one('nav-announcements-dot')).not.toBeNull());
  expect(one('nav-announcements')!.getAttribute('aria-label')).toBe('News from Boite, 2 unread');

  one<HTMLButtonElement>('nav-announcements')!.click();
  flushSync();
  await vi.waitFor(() => expect(one('nav-announcements-dot')).toBeNull());
  expect(marked).toHaveBeenCalledWith('announcements.markRead', { ids: ['seed-release', 'seed-warning'] });
  // Newest first; what was new keeps its mark while the list stays open.
  const items = all('announcement');
  expect(items.map(item => item.dataset.id)).toEqual(['seed-release', 'seed-warning', 'seed-news']);
  expect(items.map(item => item.dataset.new === 'true')).toEqual([true, true, false]);
  expect(items[0]!.querySelector('h3')!.textContent).toBe('Boite 2.1 is out');
  // The body is text, its line break kept.
  expect(items[0]!.querySelector('.body')!.textContent).toBe('Mochis can now share a desk.\nThe panel opens twice as fast on large projects.');
  expect(items[0]!.querySelector('a')!.getAttribute('href')).toBe('https://example.com/boite/release-notes');
  expect(items[1]!.querySelector('a')).toBeNull();
  expect(one('nav-announcements')!.getAttribute('aria-label')).toBe(strings.announcements.trigger);

  // The link leaves for the system browser, never this window.
  const opened = vi.spyOn(window, 'open').mockReturnValue(null);
  items[0]!.querySelector('a')!.click();
  await vi.waitFor(() => expect(opened).toHaveBeenCalledWith('https://example.com/boite/release-notes', '_blank', 'noopener,noreferrer'));
});

test('an empty list says there is nothing yet', async ({ ready }) => {
  const { store } = await ready();
  view = mount(AnnouncementsButton, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(one('nav-announcements')).not.toBeNull());
  expect(one('nav-announcements-dot')).toBeNull();
  one<HTMLButtonElement>('nav-announcements')!.click();
  flushSync();
  await vi.waitFor(() => expect(one('announcements-empty')!.textContent).toBe(strings.announcements.empty));
  expect(all('announcement')).toHaveLength(0);
});

test('markup from an announcement is shown literally, and a non-HTTPS wire link stays out', async ({ ready }) => {
  const { store, client } = await ready();
  const raw = { id: 'plain-text', at: '2026-12-04', read: true, url: 'http://example.com',
    text: { en: { title: '<mark>Title</mark>', body: '<mark>Body</mark>' } } };
  vi.spyOn(client, 'call').mockResolvedValue({ items: [raw], fetchedAt: 1, error: null, blocked: null });
  view = mount(AnnouncementsButton, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(one('nav-announcements')).not.toBeNull());
  one<HTMLButtonElement>('nav-announcements')!.click();
  flushSync();
  const rendered = all('announcement')[0]!;
  expect(rendered.querySelector('h3')!.textContent).toBe(raw.text.en.title);
  expect(rendered.querySelector('.body')!.textContent).toBe(raw.text.en.body);
  expect(rendered.querySelector('mark, a')).toBeNull();
});

test('the move to Release is the first item, and reading it marks the notice seen', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=seed');
  const moved = { at: '2026-12-04T09:00:00Z', from: '2.0.0-nightly.20261203.1', seen: false };
  appUpdater.snapshot = { phase: 'current', currentVersion: '2.0.0', currentChannel: 'stable', channel: 'stable', version: null, notes: null,
    publishedAt: null, received: 0, total: null, error: null, supported: true, movedToRelease: moved } satisfies UpdateSnapshot;
  const seen = vi.spyOn(appUpdater, 'markMovedSeen').mockImplementation(async () => {
    appUpdater.snapshot = { ...appUpdater.snapshot, movedToRelease: { ...moved, seen: true } };
  });
  const { store } = await ready();
  view = mount(AnnouncementsButton, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(one('nav-announcements')!.getAttribute('aria-label')).toBe('News from Boite, 3 unread'));

  one<HTMLButtonElement>('nav-announcements')!.click();
  flushSync();
  await vi.waitFor(() => expect(seen).toHaveBeenCalledOnce());
  const first = all('announcement')[0]!;
  expect(first.dataset.id).toBe(MOVED_ID);
  expect(first.querySelector('h3')!.textContent).toBe(strings.appUpdate.movedTitle);
  expect(first.querySelector('.body')!.textContent).toBe(strings.appUpdate.movedBody);
  await vi.waitFor(() => expect(one('nav-announcements-dot')).toBeNull());
  // Seen, it stays in the list as read.
  expect(announcements.items[0]).toMatchObject({ id: MOVED_ID, read: true });
});

test('a list the policy blocks says why, and a failed fetch keeps the last list', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=failed');
  const { store } = await ready();
  view = mount(AnnouncementsButton, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(one('nav-announcements-dot')).not.toBeNull());
  one<HTMLButtonElement>('nav-announcements')!.click();
  flushSync();
  await vi.waitFor(() => expect(one('announcements-failed')!.textContent).toBe(strings.announcements.failed));
  expect(all('announcement')).toHaveLength(3);
});

test('the admin policy that stops update checks stops the list too', async ({ ready }) => {
  history.replaceState(null, '', '/?policy=broken');
  const { store, client } = await ready();
  view = mount(AnnouncementsButton, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(one('nav-announcements')).not.toBeNull());
  expect(one('nav-announcements-dot')).toBeNull();
  one<HTMLButtonElement>('nav-announcements')!.click();
  flushSync();
  await vi.waitFor(() => expect(one('announcements-blocked')!.textContent).toBe(strings.announcements.blocked));
  expect(one('announcements-blocked')!.title).toContain('key updates.app in ');
  expect((await client.call('announcements.list', {})).items).toEqual([]);
});

test('a policy blocking refreshes still shows cached news from the fake core', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=failed&policy=broken');
  const { client } = await ready();
  const state = await client.call('announcements.list', {});
  expect(state).toMatchObject({ fetchedAt: expect.any(Number), error: expect.stringContaining('HTTP 503'), blocked: { policy: 'updates.app' } });
  expect(state.items).toHaveLength(3);
});
