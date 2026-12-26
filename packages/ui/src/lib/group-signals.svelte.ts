/** What makes the group links look again: the window coming back, the network, a drop heard from another window, each machine's state (`group-links.svelte.ts`). And the window goes where its machine answers. */
import { untrack } from 'svelte';
import { DROPPED_STORAGE_KEY, keepDropped } from './endpoint';
import { onLinkRecovered, onNetworkChange } from './network-change';
import { watchShellFocus } from './attention';
import { followMachine } from './machine-routes';
import { desktopShell } from './shell-platform';
import type { Workspace } from './workspace.svelte';

/** Network signals come in bursts (every core, the browser): one retry at once, at most one more when the burst ends. */
const NETWORK_SETTLE_MS = 1000;

/** The group links of one window, as these signals drive them. */
export interface GroupSignalTarget {
  workspace: Workspace;
  now(): number;
  reconcile(): void;
  /** Whatever was out of reach is tried now, without the wait. */
  retry(): void;
  /** The window came back: the members it wakes, `woken` holding those this return already woke. */
  wakeAll(woken: Set<string>): void;
  /** A desktop window got the focus back without having been hidden: only the members being looked for are woken. */
  wakeLooking(woken: Set<string>): void;
}

/**
 * Runs for the whole window: every roster change and every reconnect is looked at again. The minute's
 * pass sleeps while the page is hidden; showing it again, or the network changing, retries at once.
 */
export function watchGroupSignals(target: GroupSignalTarget, every: number): () => void {
  let timer: ReturnType<typeof setInterval> | null = null;
  const startTimer = (): void => {
    if (timer === null && !document.hidden) {
      timer = setInterval(() => { if (document.hidden) { stopTimer(); return; } target.reconcile(); }, every);
    }
  };
  const stopTimer = (): void => { if (timer !== null) { clearInterval(timer); timer = null; } };
  startTimer();
  // Restoring a window can report both focus and visibility: one return, whose members are woken once.
  let shownAt = -Infinity, woken = new Set<string>(), away = false;
  const returning = (): Set<string> => {
    const now = target.now();
    if (now - shownAt >= NETWORK_SETTLE_MS) { shownAt = now; woken = new Set(); }
    return woken;
  };
  const left = (): void => { away = true; shownAt = -Infinity; };
  const shown = (): void => {
    if (document.hidden) { stopTimer(); left(); return; }
    startTimer();
    away = false;
    target.wakeAll(returning());
    target.reconcile();
  };
  // A desktop window can regain focus without ever becoming hidden. Only members being looked for are woken.
  const focused = (): void => {
    if (!away || document.hidden) return;
    away = false;
    const now = returning();
    target.wakeLooking(now);
    target.reconcile();
  };
  // The page's window also blurs when the focus moves into one of its iframes: the document keeps it then.
  let blurring: ReturnType<typeof setTimeout> | undefined;
  const blurred = (): void => {
    clearTimeout(blurring);
    blurring = setTimeout(() => { if (!document.hasFocus()) left(); }, 0);
  };
  const nativeFocus = desktopShell();
  const stopFocus = nativeFocus ? watchShellFocus((active) => { if (active) focused(); else left(); }) : undefined;
  // The network changed: whatever was out of reach is tried now, without the wait. `resume`: every machine of this window not connected tries again
  // too. The browser's own 'online' already does that in App.svelte, so that one only retries the group.
  let settling: ReturnType<typeof setTimeout> | null = null;
  let queued: boolean | null = null;
  const changed = (resume: boolean): void => {
    if (settling !== null) {
      queued = (queued ?? false) || resume;
      return;
    }
    if (resume) target.workspace.resumeMachines();
    target.retry();
    settling = setTimeout(() => {
      settling = null;
      const again = queued;
      queued = null;
      if (again !== null) changed(again);
    }, NETWORK_SETTLE_MS);
  };
  const online = (): void => changed(false);
  const moved = (): void => changed(true);
  const connection = (navigator as Navigator & { connection?: EventTarget }).connection;
  const stopNetwork = onNetworkChange(moved);
  // A machine back by itself at its first hello: the others are nudged as for a return (below), and nothing's wait is reset.
  const stopRecovered = onLinkRecovered(() => target.workspace.resumeMachines());
  // Each machine's count of returns as last seen. One ready again after it lost its link says the link
  // is back: every other machine waiting out its backoff tries now (`WsClient.wake`), not at its next turn.
  const seen = new WeakMap<object, number>();
  const stop = $effect.root(() => {
    $effect(() => {
      let back = false;
      // Read so the effect follows them: the list, each connection, each roster, a machine's word that it has none.
      for (const machine of target.workspace.machines) {
        void machine.store.connection;
        const returns = machine.store.returns;
        const last = seen.get(machine.store);
        if (last !== undefined && returns > last) back = true;
        seen.set(machine.store, returns);
        void machine.store.group;
        void machine.store.groupKnown;
        void machine.store.ungrouped;
      }
      void target.workspace.settled;
      untrack(() => {
        if (back) target.workspace.resumeMachines();
        target.reconcile();
      });
    });
    $effect(() => followMachine(target.workspace));
  });
  // Another window dropped a machine: this one lets it go too, without waiting for its own machines to say so.
  // And what this window knew was dropped stays so, should that write have started from an older record.
  const heard = (event: StorageEvent): void => {
    if (event.key !== DROPPED_STORAGE_KEY) return;
    keepDropped();
    target.reconcile();
  };
  keepDropped();
  window.addEventListener('storage', heard);
  window.addEventListener('online', online);
  if (!nativeFocus) {
    window.addEventListener('focus', focused);
    window.addEventListener('blur', blurred);
  }
  connection?.addEventListener('change', moved);
  document.addEventListener('visibilitychange', shown);
  return () => {
    stopTimer();
    if (settling !== null) clearTimeout(settling);
    window.removeEventListener('storage', heard);
    window.removeEventListener('online', online);
    window.removeEventListener('focus', focused);
    window.removeEventListener('blur', blurred);
    clearTimeout(blurring);
    stopFocus?.();
    connection?.removeEventListener('change', moved);
    document.removeEventListener('visibilitychange', shown);
    stopNetwork();
    stopRecovered();
    stop();
  };
}
