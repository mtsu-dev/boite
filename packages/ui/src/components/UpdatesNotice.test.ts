import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import UpdatesNotice from './UpdatesNotice.svelte';
import { appUpdater, type UpdateSnapshot } from '../lib/app-update.svelte';
import { closeTour } from '../lib/onboarding.svelte';
import { fill, strings } from '../lib/strings';

let view: ReturnType<typeof mount> | undefined;
const before = appUpdater.snapshot;
afterEach(() => {
  if (view) unmount(view, { outro: false });
  view = undefined;
  appUpdater.snapshot = before;
  document.body.innerHTML = '';
  vi.restoreAllMocks();
});
const one = <T extends HTMLElement>(testid: string) => document.querySelector<T>(`[data-testid="${testid}"]`);

const moved = { at: '2026-12-03T09:00:00Z', from: '2.0.0-nightly.20261203.1', seen: false };
const release = (phase: UpdateSnapshot['phase'], version: string | null): UpdateSnapshot => ({
  phase, currentVersion: moved.from, currentChannel: 'nightly', channel: 'stable', version, notes: null,
  publishedAt: null, received: 0, total: null, error: null, supported: true, movedToRelease: moved
});

// The shell answers with the marker read: the notice goes with it.
const markSeen = () => vi.spyOn(appUpdater, 'markMovedSeen').mockImplementation(async () => {
  appUpdater.snapshot = { ...appUpdater.snapshot, movedToRelease: { ...moved, seen: true } };
});

test('the move to Release opens the card once with its notice, and Got it marks it seen', async () => {
  closeTour();
  // The release found cannot read this nightly's data yet: the notice says the move waits for the next one.
  appUpdater.snapshot = release('blocked', '2.0.0');
  const seen = markSeen();
  view = mount(UpdatesNotice, { target: document.body });
  flushSync();

  expect(one('nav-updates-dot')).not.toBeNull();
  expect(one('nav-updates')!.getAttribute('aria-label')).toBe(strings.appUpdate.movedTitle);
  await vi.waitFor(() => expect(one('updates-moved')).not.toBeNull());
  const notice = one('updates-moved')!.textContent!;
  expect(notice).toContain(strings.appUpdate.movedTitle);
  expect(notice).toContain(strings.appUpdate.movedBody);
  expect(one('updates-moved-blocked')!.textContent).toBe(`${fill(strings.appUpdate.blocked, { version: '2.0.0' })} ${strings.appUpdate.movedBlocked}`);
  // Nothing to update: the notice is the card.
  expect(one('updates-status')).toBeNull();
  expect(seen).not.toHaveBeenCalled();

  one<HTMLButtonElement>('updates-moved-seen')!.click();
  flushSync();
  expect(seen).toHaveBeenCalledOnce();
  expect(appUpdater.movedNotice).toBeNull();
  await vi.waitFor(() => expect(one('updates-moved')).toBeNull());
  expect(one('nav-updates')).toBeNull();
});

test('closing the card that showed the move marks it seen', async () => {
  closeTour();
  // Another move: the card opens once for each.
  appUpdater.snapshot = { ...release('current', null), movedToRelease: { ...moved, at: '2026-12-04T09:00:00Z' } };
  const seen = markSeen();
  view = mount(UpdatesNotice, { target: document.body });
  flushSync();
  await vi.waitFor(() => expect(one('updates-moved')).not.toBeNull());
  expect(seen).not.toHaveBeenCalled();

  // A press elsewhere puts the card away.
  document.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
  flushSync();
  await vi.waitFor(() => expect(seen).toHaveBeenCalledOnce());
  expect(appUpdater.movedNotice).toBeNull();
  await vi.waitFor(() => expect(one('updates-moved')).toBeNull());
});
