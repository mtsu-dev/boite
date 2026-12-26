import { hasUnsentDraft } from './composer-queue';
import { machineAway } from './machine-away';
import type { mobileNavigation } from './mobile-navigation';
import type { Workspace } from './workspace.svelte';
import { SETTINGS_TABS, type SettingsTab } from './settings-tabs';
import { untrack } from 'svelte';

/**
 * What a phone's page tells the navigation around it. A page that opens a
 * conversation of its own, as Agents does, sets `detail` while it shows one:
 * the bottom bar steps aside for its composer, as it does for a thread.
 */
export const mobileChrome = $state({ detail: false });

/**
 * Where the boot stands for the phone's list. `primary`: the store shown is the one the window opened on; `booted`:
 * its boot is over; `navigated`: the user went somewhere already; `painted`: its cached list is on screen; `blank`:
 * the screen it lands on is an empty new conversation while the list holds some.
 */
export interface StartupListBoot { phone: boolean; primary: boolean; booted: boolean; painted: boolean; navigated: boolean; blank?: boolean }

/**
 * The cached list is placed only as the window opens: its first paint, on a phone, before the boot ends and before
 * the user moved. Painted wide, a later narrowing finds the screen the user has; a machine picked since is theirs too.
 * A boot that lands on nothing to read, an empty new conversation, places the list too: the conversations are there.
 */
export function startupListPlacement(boot: StartupListBoot): 'wait' | 'place' | 'skip' {
  if (!boot.primary || boot.navigated) return 'skip';
  if (boot.booted) return boot.phone && boot.blank ? 'place' : 'skip';
  if (!boot.painted) return 'wait';
  return boot.phone ? 'place' : 'skip';
}

/** Place the cached list once, leaving notification links and later navigation alone. */
export function placeStartupList(boot: () => StartupListBoot, show: () => void): () => void {
  let placed = false;
  $effect.pre(() => {
    if (placed) return;
    const decision = startupListPlacement(boot());
    if (decision !== 'wait') placed = true;
    if (decision === 'place') show();
  });
  return () => { placed = true; };
}

/** Gates the first frame and keeps recovery available when a cached machine fails to connect. */
export function startupFrame(
  workspace: Workspace,
  navigation: Pick<typeof mobileNavigation, 'current' | 'failed'>,
  inShell: boolean,
  narrow: () => boolean,
  desktopViewsSettled: () => boolean,
  waitForMobileNavigation: () => boolean,
  showList: () => void
) {
  const store = $derived(workspace.active);
  const skipList = placeStartupList(() => ({
    phone: !inShell && narrow(), primary: store === workspace.primary,
    booted: store.booted, painted: store.startupListPainted, navigated: store.userNavigation > 0,
    blank: store.page === 'chat' && !store.openThread && store.threads.length > 0 && !hasUnsentDraft(store.composerStates.draft)
  }), showList);
  const navigationReady = $derived(navigation.current !== undefined || navigation.failed);
  // A saved copy with a conversation to read stands in for the way back; an empty one leaves it on screen.
  const readable = $derived(store.offlineCopy && (store.threads.length > 0 || store.startupHistory.length > 0));
  const recovery = $derived(!inShell && (store.pairingRequired || (!store.core && store.connection !== 'ready'
    && (!store.startupListPainted || (machineAway(store) && !readable)))) && !workspace.machines.some(machine => machine.store.connection === 'ready'));
  // A fresh phone draws its pairing controls before it fetches mobile navigation. Once on screen they stay until the
  // pairing ends: the navigation a `?core=` link fetched alongside would otherwise land mid-scan and draw its own
  // pairing controls in their place, the camera view opened from the first ones gone with them.
  const pairing = $derived(narrow() && recovery && store.pairingRequired && store.page === 'chat');
  let pairingDrawn = $state(false);
  const earlyPairing = $derived(pairing && (pairingDrawn || !navigation.current));
  const wideRecovery = $derived(!narrow() && recovery && store.pairingRequired && store.page !== 'settings');
  // The machine the window opened on may still give way to one that answers.
  const booted = $derived(store.booted && desktopViewsSettled() && !(workspace.waiting && store === workspace.primary)
    && (!waitForMobileNavigation() || !narrow() || earlyPairing || navigationReady));
  const ready = $derived(booted || (store.startupListPainted && desktopViewsSettled() && (!narrow() || inShell || navigationReady)));
  // Held only once a frame drew them: a navigation loaded while the window still waited draws the first one itself.
  $effect.pre(() => { pairingDrawn = ready && earlyPairing; });
  return {
    skipList,
    get recovery() { return recovery; },
    get earlyPairing() { return earlyPairing; },
    get wideRecovery() { return wideRecovery; },
    get booted() { return booted; },
    get ready() { return ready; }
  };
}

const PLACE_KEY = 'boite.phonePlace';
/** The conversation or the Settings page a phone's tab shows, on the machine that answered it. */
type PhonePlace = { core: string; thread: string } | { core: string; settings: SettingsTab };

function readPlace(): PhonePlace | null {
  try {
    const place = JSON.parse(sessionStorage.getItem(PLACE_KEY) ?? 'null') as Record<string, unknown> | null;
    if (typeof place?.core !== 'string') return null;
    if (typeof place.thread === 'string') return { core: place.core, thread: place.thread };
    return SETTINGS_TABS.includes(place.settings as SettingsTab) ? { core: place.core, settings: place.settings as SettingsTab } : null;
  } catch {
    return null;
  }
}

function writePlace(place: PhonePlace | null): void {
  try {
    if (place) sessionStorage.setItem(PLACE_KEY, JSON.stringify(place));
    else sessionStorage.removeItem(PLACE_KEY);
  } catch { /* a browser that refuses storage reloads on the list */ }
}

/**
 * A phone's tab notes the conversation or the Settings page on screen, for that tab alone (`sessionStorage`), and a
 * reload of the tab, the user's or the phone reclaiming it, reopens it once the same machine answered, unless the
 * user went somewhere first. A conversation gone since leaves the list there. A notification's address
 * (`takeNotificationTarget`) names where the tab goes: an iPhone opens it in the tab that was there, place and all.
 */
export function keepPhonePlace(
  workspace: Pick<Workspace, 'active'>,
  phone: () => boolean,
  screen: () => 'chat' | 'threads' | 'activity',
  showChat: () => void
): void {
  let left = /[?&](thread|limits)=/.test(window.location.search) ? null : readPlace();
  $effect.pre(() => {
    const store = workspace.active;
    if (!phone()) return;
    // Read before any return: the effect follows them once the place is restored.
    const core = store.core?.coreId, booted = store.booted;
    const page = store.page, tab = store.settingsTab, open = store.openThread, on = screen();
    if (left) {
      if (!booted) return;
      const place = left;
      left = null;
      if (core !== place.core || store.userNavigation > 0) return;
      untrack(() => {
        if ('settings' in place) { store.automatic(() => store.showSettings(place.settings)); return; }
        if (store.rowOf(place.thread) === undefined) return;
        void store.automatic(() => store.open(place.thread)).then(() => { if (store.openThread?.id === place.thread && store.userNavigation === 0) showChat(); });
      });
      return;
    }
    // A machine still answering keeps the last place: the reload it may come back from needs it.
    if (!core || !booted) return;
    writePlace(page === 'settings' ? { core, settings: tab } : page === 'chat' && on === 'chat' && open ? { core, thread: open.id } : null);
  });
}
