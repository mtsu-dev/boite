import { actionNotice } from './action-notice.svelte';
import { claimUpdate } from './notify';
import { fill, strings } from './strings';
import { androidApp, appUpdater } from './app-update.svelte';
import type { Store } from './store.svelte';
import { freshenUpdates } from './update-freshness';

/** How long the updater waits for a first frame. A window that starts in the tray draws none. */
const FRAME_MS = 2_000;

/**
 * This window's update checks: the app's updater once the first frame is
 * drawn, so the check never delays it, and every stale reading checked again
 * each time the window is shown or focused, from the tray included.
 * Returns the way to stop.
 */
export function watchUpdates(stores: () => readonly Store[]): () => void {
  let stopAppUpdater: () => void = () => undefined;
  const start = () => { stopAppUpdater = appUpdater.start(); };
  let delay = window.setTimeout(start, FRAME_MS);
  const frame = requestAnimationFrame(() => {
    clearTimeout(delay);
    delay = window.setTimeout(start, 0);
  });
  const freshen = () => { if (!document.hidden) freshenUpdates(stores(), appUpdater); };
  document.addEventListener('visibilitychange', freshen);
  window.addEventListener('focus', freshen);
  return () => {
    cancelAnimationFrame(frame);
    clearTimeout(delay);
    stopAppUpdater();
    document.removeEventListener('visibilitychange', freshen);
    window.removeEventListener('focus', freshen);
  };
}

/** A silent, once-per-version notice for the phone that can install this update. */
export function showUpdateNotice(store: Store): void {
  const update = appUpdater.snapshot;
  if (!androidApp() || !store.notifications || !claimUpdate(update, store.notificationKinds)) return;
  actionNotice.show({
    title: strings.appUpdate.heading,
    detail: fill(strings.appUpdate.available, { version: update.version! }),
    action: strings.appUpdate.updates,
    run: () => store.showSettings('machines', 'updates'),
  });
}
