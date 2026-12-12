import { afterEach, expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { test } from '../test/fake-client';
import ActivityNews from './ActivityNews.svelte';
import { reactive } from '../test/reactive.svelte';
import { announcements, MOVED_ID } from '../lib/announcements.svelte';
import { appUpdater, type UpdateSnapshot } from '../lib/app-update.svelte';
import { setLocaleSetting } from '../lib/i18n.svelte';
import { strings } from '../lib/strings';
import { UNDO_MS } from '../lib/undo.svelte';

const NIGHTLY = '2.1.0-nightly.20261211.1';
const NOTE_ID = `version:${NIGHTLY}`;

let view: ReturnType<typeof mount> | undefined;
const before = appUpdater.snapshot;
afterEach(async () => {
  if (view) unmount(view, { outro: false });
  view = undefined;
  appUpdater.snapshot = before;
  announcements.follow(null, false);
  await setLocaleSetting('en');
  history.replaceState(null, '', '/');
  document.body.innerHTML = '';
  vi.useRealTimers();
  vi.restoreAllMocks();
});
const one = <T extends HTMLElement>(testid: string, root: ParentNode = document) => root.querySelector<T>(`[data-testid="${testid}"]`);
const all = (testid: string, root: ParentNode = document) => [...root.querySelectorAll<HTMLElement>(`[data-testid="${testid}"]`)];
const press = (testid: string, root: ParentNode = document) => { one<HTMLButtonElement>(testid, root)!.click(); flushSync(); };
const texts = (testid: string, root: ParentNode = document) => all(testid, root).map(item => item.textContent);
const marks = (calls: { mock: { calls: unknown[][] } }) => calls.mock.calls.filter(([method]) => method === 'announcements.markRead').map(([, params]) => params);

test('the running version unread is the first card: its title, its number, two changes, then the rest on demand', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=versions');
  const { store, client } = await ready();
  const calls = vi.spyOn(client, 'call');
  view = mount(ActivityNews, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(all('version-note')).toHaveLength(1));
  const card = one('version-note')!;
  expect(card.dataset.version).toBe(NIGHTLY);
  expect(one('version-translate')).toBeNull();
  expect(one('version-title', card)!.textContent).toBe('December 11 Nightly');
  expect(one('version-line', card)!.textContent).toBe(`Boite ${NIGHTLY}`);
  expect(texts('version-heading', card)).toEqual(['Activity']);
  expect(all('version-change', card)).toHaveLength(2);
  const more = one<HTMLButtonElement>('version-more', card)!;
  expect(more.textContent!.trim()).toBe('Show 3 more changes');
  expect(more.getAttribute('aria-expanded')).toBe('false');
  // The X shows at rest, not only on hover, and names what it does.
  expect(one('version-hide', card)!.getAttribute('aria-label')).toBe(strings.announcements.versions.hide);
  // Only the current note is a card: the past release stays in the history.
  expect(announcements.unread).toBe(1);

  press('version-more', card);
  expect(texts('version-heading', card)).toEqual(['Activity', 'Mochis', 'Startup']);
  expect(all('version-change', card)).toHaveLength(5);
  expect(more.textContent!.trim()).toBe(strings.announcements.versions.less);
  press('version-more', card);
  expect(all('version-change', card)).toHaveLength(2);
  // Reading the card marks nothing.
  expect(marks(calls)).toEqual([]);
});

test('the X hides the note on the core and offers Undo, which marks it unread on the same client', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=versions');
  const { store, client } = await ready();
  const calls = vi.spyOn(client, 'call');
  view = mount(ActivityNews, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(one('version-note')).not.toBeNull());

  press('version-hide');
  expect(one('version-note')).toBeNull();
  expect(one('version-hidden')!.querySelector('[role=status]')!.textContent).toBe(strings.announcements.versions.hidden);
  await vi.waitFor(() => expect(document.activeElement).toBe(one('version-undo')));
  expect(marks(calls)).toEqual([{ ids: [NOTE_ID] }]);
  await vi.waitFor(() => expect(announcements.state?.versions?.[0]?.read).toBe(true));
  expect(announcements.unread).toBe(0);

  press('version-undo');
  expect(one('version-hidden')).toBeNull();
  expect(marks(calls)).toEqual([{ ids: [NOTE_ID] }, { ids: [NOTE_ID], undo: true }]);
  await vi.waitFor(() => expect(one('version-note')).not.toBeNull());
  await vi.waitFor(() => expect(document.activeElement).toBe(one('version-hide')));
  expect(announcements.unread).toBe(1);
});

test('Undo is offered for a few seconds only', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=versions');
  const { store } = await ready();
  view = mount(ActivityNews, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(one('version-note')).not.toBeNull());
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  press('version-hide');
  await vi.advanceTimersByTimeAsync(UNDO_MS - 1);
  flushSync();
  expect(one('version-undo')).not.toBeNull();
  await vi.advanceTimersByTimeAsync(1);
  flushSync();
  expect(one('version-hidden')).toBeNull();
  expect(one('version-note')).toBeNull();
  // The history still holds it.
  expect(one('version-history')).not.toBeNull();
});

test('another connection shows no Undo for a note hidden on the first', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=versions');
  const first = await ready();
  const second = await ready();
  const calls = vi.spyOn(first.client, 'call');
  const props = reactive({ store: first.store });
  view = mount(ActivityNews, { target: document.body, props });
  await vi.waitFor(() => expect(one('version-note')).not.toBeNull());
  press('version-hide');
  expect(one('version-undo')).not.toBeNull();

  props.store = second.store;
  flushSync();
  await vi.waitFor(() => expect(one('version-note')).not.toBeNull());
  expect(one('version-hidden')).toBeNull();

  // Back on the first, the offer is gone with the switch: nothing to undo there any more.
  props.store = first.store;
  flushSync();
  await vi.waitFor(() => expect(announcements.state?.versions?.[0]?.read).toBe(true));
  flushSync();
  expect(one('version-hidden')).toBeNull();
  expect(one('version-note')).toBeNull();
  expect(marks(calls).filter(params => (params as { undo?: boolean }).undo)).toEqual([]);

  // A reconnect of the same client drops it too.
  props.store = second.store;
  flushSync();
  await vi.waitFor(() => expect(one('version-note')).not.toBeNull());
  press('version-hide');
  expect(one('version-undo')).not.toBeNull();
  second.client.drop();
  await second.client.restore();
  await vi.waitFor(() => expect(second.store.returns).toBe(1));
  flushSync();
  expect(one('version-hidden')).toBeNull();
});

test('the history stays after the note is hidden; opening a note there marks nothing, and Back returns step by step', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=versions');
  const { store, client } = await ready();
  await client.call('announcements.markRead', { ids: [NOTE_ID] });
  const calls = vi.spyOn(client, 'call');
  view = mount(ActivityNews, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(one('version-history')).not.toBeNull());
  const section = one('activity-news')!;
  expect(one('version-note')).toBeNull();
  expect(announcements.unread).toBe(0);
  expect(section.querySelector('h2')!.textContent).toBe(strings.announcements.heading);

  press('version-history');
  expect(section.querySelector('h2')!.textContent).toBe(strings.announcements.versions.historyHeading);
  expect(all('version-row').map(row => row.querySelector('.row-title')!.textContent)).toEqual(['December 11 Nightly', 'Release 2.0.0']);
  expect(all('version-row')[0]!.querySelector('small')!.textContent).toBe('Activity · Mochis · Startup');
  await vi.waitFor(() => expect(document.activeElement).toBe(all('version-row')[0]));

  // A release of two changes shows them all, with no button to unfold and no X.
  all('version-row')[1]!.click();
  flushSync();
  expect(section.querySelector('h2')!.textContent).toBe(strings.announcements.versions.noteHeading);
  const note = one('version-note')!;
  expect(note.dataset.version).toBe('2.0.0');
  expect(one('version-title', note)!.textContent).toBe('Release 2.0.0');
  expect(one('version-line', note)!.textContent).toBe('Boite · December 4, 2026');
  expect(all('version-change', note)).toHaveLength(2);
  expect(one('version-more', note)).toBeNull();
  expect(one('version-hide', note)).toBeNull();

  press('version-back');
  await vi.waitFor(() => expect(document.activeElement).toBe(all('version-row')[1]));
  // The read nightly opens whole, and folds on demand.
  all('version-row')[0]!.click();
  flushSync();
  expect(all('version-change')).toHaveLength(5);
  expect(one('version-more')!.getAttribute('aria-expanded')).toBe('true');
  press('version-more');
  expect(all('version-change')).toHaveLength(2);

  press('version-back');
  press('version-back');
  expect(section.querySelector('h2')!.textContent).toBe(strings.announcements.heading);
  await vi.waitFor(() => expect(document.activeElement).toBe(one('version-history')));
  expect(marks(calls)).toEqual([]);
});

test('the move to Release stays first, then the note, then the news; Mark news as read clears the note with them', async ({ ready }) => {
  history.replaceState(null, '', '/?announcements=versions');
  const moved = { at: '2026-12-04T09:00:00Z', from: '2.0.0-nightly.20261203.1', seen: false };
  appUpdater.snapshot = { phase: 'current', currentVersion: '2.0.0', currentChannel: 'stable', channel: 'stable', version: null, notes: null,
    publishedAt: null, received: 0, total: null, error: null, supported: true, movedToRelease: moved } satisfies UpdateSnapshot;
  vi.spyOn(appUpdater, 'markMovedSeen').mockImplementation(async () => {
    appUpdater.snapshot = { ...appUpdater.snapshot, movedToRelease: { ...moved, seen: true } };
  });
  const { store, client } = await ready();
  const listed = await client.call('announcements.list', {});
  const news = { id: 'team-news', at: '2026-12-10', read: false, text: { en: { title: 'Team news', body: 'Hello.' } } };
  const calls = vi.spyOn(client, 'call').mockImplementation(async (method) => {
    if (method === 'announcements.list') return { ...listed, items: [news] } as never;
    return { ...listed, versions: listed.versions!.map(note => ({ ...note, read: true })), items: [{ ...news, read: true }] } as never;
  });
  view = mount(ActivityNews, { target: document.body, props: { store, markAll: true } });
  await vi.waitFor(() => expect(one('version-note')).not.toBeNull());
  const order = [...one('activity-news')!.querySelectorAll<HTMLElement>('[data-testid=announcement], [data-testid=version-note]')]
    .map(item => item.dataset.id ?? item.dataset.version);
  expect(order).toEqual([MOVED_ID, NIGHTLY, 'team-news']);
  expect(announcements.unread).toBe(3);

  press('activity-mark-all-read');
  await vi.waitFor(() => expect(calls).toHaveBeenCalledWith('announcements.markRead', { ids: ['team-news', NOTE_ID] }));
  await vi.waitFor(() => expect(announcements.unread).toBe(0));
  flushSync();
  expect(one('version-note')).toBeNull();
  // Nothing left to read, the history stays reachable.
  expect(one('version-history')).not.toBeNull();
});

test('a French interface starts in English and translates only the selected note on request', async ({ ready }) => {
  await setLocaleSetting('fr');
  history.replaceState(null, '', '/?announcements=versions');
  const { store } = await ready();
  view = mount(ActivityNews, { target: document.body, props: { store } });
  await vi.waitFor(() => expect(one('version-note')).not.toBeNull());
  expect(one('version-title')!.textContent).toBe('Nightly du 11 décembre');
  expect(texts('version-heading')).toEqual(['Activity']);
  expect(one('version-translate')!.textContent!.trim()).toBe('Traduire');
  press('version-translate');
  await vi.waitFor(() => expect(texts('version-heading')).toEqual(['Activité']));
  expect(one('version-translate')!.textContent!.trim()).toBe('Original');
  press('version-more');
  expect(texts('version-heading')).toEqual(['Activité', 'Mochis', 'Démarrage']);
  press('version-translate');
  expect(texts('version-heading')).toEqual(['Activity', 'Mochis', 'Startup']);
  press('version-more');
  expect(one('version-more')!.textContent!.trim()).toBe('Voir les 3 autres changements');
  press('version-history');
  expect(all('version-row')[1]!.querySelector('.row-title')!.textContent).toBe('Release 2.0.0');
  all('version-row')[1]!.click();
  flushSync();
  expect(one('version-line')!.textContent).toBe('Boite · 4 décembre 2026');
  expect(texts('version-change')[0]).toContain('Switch agents');
  press('version-translate');
  await vi.waitFor(() => expect(texts('version-change')[0]).toContain('Vous pouvez'));
  await setLocaleSetting('en');
  flushSync();
  expect(one('version-translate')).toBeNull();
  expect(texts('version-change')[0]).toContain('Switch agents');
});
