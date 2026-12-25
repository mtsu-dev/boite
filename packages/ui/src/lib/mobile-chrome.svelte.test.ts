import { afterEach, expect, test } from 'vitest';
import { flushSync } from 'svelte';
import { keepPhonePlace, placeStartupList, startupFrame } from './mobile-chrome.svelte';
import type { Workspace } from './workspace.svelte';
import { threadList } from '../test/thread-list';

type Boot = { phone: boolean; primary: boolean; booted: boolean; painted: boolean; navigated: boolean; blank?: boolean };

/** The phone's list placement as App drives it: how many times it showed the list, after `steps` changed the boot. */
function placements(steps: ((boot: Boot) => void)[], skip = false): number {
  const boot = $state<Boot>({ phone: true, primary: true, booted: false, painted: false, navigated: false });
  let shown = 0;
  const stop = $effect.root(() => {
    const skipped = placeStartupList(() => boot, () => { shown++; });
    if (skip) skipped();
  });
  flushSync();
  for (const step of steps) { step(boot); flushSync(); }
  stop();
  return shown;
}

test('the cached list is placed once on the phone the window opened on, while it boots, and never over a later move', () => {
  // The primary paints its copy on a phone while it boots: the list shows, once.
  expect(placements([b => { b.painted = true; }, b => { b.painted = false; }, b => { b.painted = true; }])).toBe(1);
  // A notification tapped first keeps its thread.
  expect(placements([b => { b.painted = true; }], true)).toBe(0);
  // A copy that paints only once the boot is over, or once the user went somewhere, leaves the screen alone.
  expect(placements([b => { b.booted = true; }, b => { b.painted = true; }])).toBe(0);
  expect(placements([b => { b.navigated = true; }, b => { b.painted = true; }])).toBe(0);
  // A secondary machine picked from its copy is not the window's boot.
  expect(placements([b => { b.primary = false; b.painted = true; }])).toBe(0);
  // Painted while the window was wide, then narrowed: the list was placed by no one, and is not now.
  expect(placements([b => { b.phone = false; b.painted = true; }, b => { b.phone = true; }])).toBe(0);
});

test('a phone whose boot lands on an empty new conversation shows its list of conversations instead', () => {
  expect(placements([b => { b.booted = true; b.blank = true; }])).toBe(1);
  // A conversation or words to send on screen stay; so does a screen the user chose, or a wide window's.
  expect(placements([b => { b.booted = true; b.blank = false; }])).toBe(0);
  expect(placements([b => { b.navigated = true; }, b => { b.booted = true; b.blank = true; }])).toBe(0);
  expect(placements([b => { b.phone = false; b.booted = true; b.blank = true; }])).toBe(0);
});

test('a phone that drew its pairing screen keeps it when the navigation lands, so a camera opened there stays open', () => {
  const store = $state({ pairingRequired: true, page: 'chat', core: null, connection: 'closed', booted: true, startupListPainted: false, offlineCopy: false, threads: [], startupHistory: [], userNavigation: 0 });
  const workspace = { active: store, primary: store, machines: [], waiting: false } as unknown as Workspace;
  const navigation = $state<{ current: unknown; failed: boolean }>({ current: undefined, failed: false });
  let frame!: ReturnType<typeof startupFrame>;
  const stop = $effect.root(() => {
    frame = startupFrame(workspace, navigation as never, false, () => true, () => true, () => true, () => {});
  });
  flushSync();
  expect(frame.earlyPairing).toBe(true);
  // The navigation fetched alongside a `?core=` link lands while the phone scans the code.
  navigation.current = {};
  flushSync();
  expect(frame.earlyPairing).toBe(true);
  // Paired: the navigation takes over, and a later pairing draws it, not the early screen.
  store.pairingRequired = false;
  flushSync();
  expect(frame.earlyPairing).toBe(false);
  store.pairingRequired = true;
  flushSync();
  expect(frame.earlyPairing).toBe(false);
  stop();
});

test('a pairing screen never drawn gives way to a navigation that loaded before the first frame', () => {
  // The key is refused, but another remembered machine keeps the window waiting: no frame yet.
  const store = $state({ pairingRequired: true, page: 'chat', core: null, connection: 'closed', booted: true, startupListPainted: false, offlineCopy: false, threads: [], startupHistory: [], userNavigation: 0 });
  const workspace = $state({ active: store, primary: store, machines: [], waiting: true });
  const navigation = $state<{ current: unknown; failed: boolean }>({ current: undefined, failed: false });
  let frame!: ReturnType<typeof startupFrame>;
  const stop = $effect.root(() => {
    frame = startupFrame(workspace as unknown as Workspace, navigation as never, false, () => true, () => true, () => true, () => {});
  });
  flushSync();
  expect(frame.ready).toBe(false);
  navigation.current = {};
  flushSync();
  // The wait ends: the first frame draws the navigation that is already there.
  workspace.waiting = false;
  flushSync();
  expect(frame.ready).toBe(true);
  expect(frame.earlyPairing).toBe(false);
  stop();
});

afterEach(() => { sessionStorage.clear(); });

/** A phone's machine as `keepPhonePlace` reads it, and the screen App binds. */
function phoneTab(coreId = 'core-a') {
  const store = $state({
    booted: false, core: { coreId } as { coreId: string } | null, page: 'chat', settingsTab: 'general',
    openThread: null as { id: string } | null, ...threadList([{ id: 't-1' as never }, { id: 't-2' as never }]), userNavigation: 0,
    automatic<T>(move: () => T): T { return move(); },
    async open(id: string) { store.openThread = { id }; },
    showSettings(tab: string) { store.page = 'settings'; store.settingsTab = tab; }
  });
  const ui = $state({ screen: 'chat' as 'chat' | 'threads' | 'activity', phone: true });
  const workspace = { active: store } as unknown as Workspace;
  const stop = $effect.root(() => { keepPhonePlace(workspace, () => ui.phone, () => ui.screen, () => { ui.screen = 'chat'; }); });
  flushSync();
  return { store, ui, stop };
}

const settle = async () => { for (let i = 0; i < 5; i++) { await Promise.resolve(); flushSync(); } };

test('a reloaded phone tab reopens the conversation or the Settings page it showed, on that machine only', async () => {
  // Reading a conversation: the tab notes it, and the next load of that tab opens it again once the machine answers.
  let tab = phoneTab();
  tab.store.booted = true; flushSync();
  tab.store.openThread = { id: 't-2' }; flushSync();
  tab.stop();
  tab = phoneTab();
  tab.ui.screen = 'threads'; flushSync();
  expect(tab.store.openThread).toBeNull();
  tab.store.booted = true; await settle();
  expect([tab.store.openThread?.id, tab.ui.screen]).toEqual(['t-2', 'chat']);
  // A Settings page comes back the same way.
  tab.store.showSettings('appearance'); flushSync();
  tab.stop();
  tab = phoneTab();
  tab.store.booted = true; await settle();
  expect([tab.store.page, tab.store.settingsTab]).toEqual(['settings', 'appearance']);
  tab.stop();
  // Another machine answering, a conversation gone, or the list on screen: the load opens nothing.
  tab = phoneTab('core-b');
  tab.store.booted = true; await settle();
  expect(tab.store.page).toBe('chat');
  tab.stop();
  sessionStorage.setItem('boite.phonePlace', JSON.stringify({ core: 'core-a', thread: 't-gone' }));
  tab = phoneTab();
  tab.store.booted = true; await settle();
  expect(tab.store.openThread).toBeNull();
  tab.store.openThread = { id: 't-1' }; tab.ui.screen = 'threads'; flushSync();
  tab.stop();
  tab = phoneTab();
  tab.store.booted = true; await settle();
  expect(tab.store.openThread).toBeNull();
  tab.stop();
});

test('a notification opened in a phone tab that kept a place goes to its own conversation', async () => {
  for (const [link, kept] of [['/?thread=t-1', null], ['/?limits=1', null], ['/', 't-2']] as const) {
    sessionStorage.setItem('boite.phonePlace', JSON.stringify({ core: 'core-a', thread: 't-2' }));
    window.history.replaceState(null, '', link);
    const tab = phoneTab();
    window.history.replaceState(null, '', '/');
    tab.store.booted = true; await settle();
    expect(tab.store.openThread?.id ?? null, link).toBe(kept);
    tab.stop();
  }
});
