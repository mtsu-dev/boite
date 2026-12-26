import { writeChoicesBeforeEnd } from './choices-file';
import { threadActive } from '@boite/contracts';
import { confirm } from './confirm.svelte';
import type { Store } from './store.svelte';
import { fill, strings } from './strings';
import { count as formatCount } from './format';
import { QuitHold } from './quit-hold';
import { isThisPC, type Machine } from './workspace.svelte';

export const QUIT_CHECK_TIMEOUT_MS = 1500;
/** How often an open close question counts the working agents again. */
export const QUIT_RECOUNT_MS = 1000;

/** A cancelled or failed close request permits another keyboard attempt. */
export function confirmedQuitHold(request: () => Promise<void>, options: {
  onHolding: (holding: boolean) => void;
  hasQuit: () => boolean;
  failed: (error: unknown) => void;
}): QuitHold {
  const hold = new QuitHold({
    onHolding: options.onHolding,
    onQuit: () => { void request().catch(options.failed).finally(() => { if (!options.hasQuit()) hold.reset(); }); },
  });
  return hold;
}

const working = (store: Store): number => store.threads.filter(t => threadActive(t.status)).length;

/** How many conversations are at work, as the core has it: it answers with the turns alone, where a list has everything. */
async function quitState(store: Store) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    if (!store.client || store.connection !== 'ready') throw new Error('offline');
    const unavailable = new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new Error('quit state timed out')), QUIT_CHECK_TIMEOUT_MS);
    });
    const { running, queued } = await Promise.race([store.client.call('scheduler.get', {}), unavailable]);
    return { working: new Set([...running, ...queued].map(turn => turn.threadId)).size, unknown: false };
  } catch {
    return { working: working(store), unknown: true };
  } finally { clearTimeout(timer); }
}

/**
 * The machines whose work the close question counts: this PC's own core. An
 * agent on another machine keeps working after the window closes, so its
 * threads, or that machine being unreachable, never hold the app open.
 * Until the boot lists the machines (`workspace-boot.ts`), a frame drawn from
 * the saved copy can already take a close: the machine the window opens on
 * stands for this PC then, and `null` says this PC is not known yet.
 */
export function closingStores(machines: Machine[], opening: Store): Store[] | null {
  if (machines.length > 0) return machines.filter(isThisPC).map((machine) => machine.store);
  return isThisPC({ id: opening.endpointUrl ?? '', label: '', store: opening }) ? [opening] : null;
}

export function desktopQuit(stores: () => Store[] | null, closed: () => void): (options?: { reveal?: boolean }) => Promise<void> {
  return shellQuit(stores, async () => {
    await writeChoicesBeforeEnd();
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('quit_shell');
    closed();
  }, async () => {
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('show_window');
  });
}

/** Listen before enabling the shell guard, so early startup can still close. */
export function installQuitGuard(request: () => Promise<void>, failed: (error: unknown) => void): () => void {
  let disposed = false;
  let stop: (() => void) | undefined;
  void Promise.all([import('@tauri-apps/api/event'), import('@tauri-apps/api/core')]).then(async ([{ listen }, { invoke }]) => {
    if (disposed) return;
    stop = await listen<number>('boite:quit-requested', ({ payload }) => {
      if (disposed) return;
      void invoke<boolean>('quit_guard', { received: payload }).then((accepted) => {
        if (accepted && !disposed) return request();
      }).catch(failed);
    });
    if (disposed) { stop(); return; }
    await invoke('quit_guard');
  }).catch(failed);
  return () => { disposed = true; stop?.(); };
}

/** All exit gestures share one pending check and confirmation. `null` stores ask as an unreachable core does. */
export function shellQuit(
  stores: () => Store[] | null,
  quit: () => Promise<void>,
  reveal?: () => Promise<void>,
): (options?: { reveal?: boolean }) => Promise<void> {
  let pending: Promise<void> | null = null;
  let asking = false;
  let shouldReveal = false;
  async function request() {
    const listed = stores();
    const owners = [...new Set(listed ?? [])];
    const snapshots = await Promise.all(owners.map(quitState));
    let count = snapshots.reduce((n, s) => n + s.working, 0);
    const unknown = listed === null || snapshots.some(s => s.unknown);
    if (count || unknown) {
      asking = true;
      if (shouldReveal) void reveal?.().catch(() => {});
      const words = strings.titlebar;
      const body = () => [count ? count === 1 ? words.quitWorkingOne : fill(words.quitWorkingMany, { count: formatCount(count) }) : '', unknown ? words.quitUnknownBody : '', words.quitResidentBody].filter(Boolean).join('\n\n');
      const answer = confirm.ask({ title: words.quitTitle, body: body(), confirmLabel: words.quitConfirm, cancelLabel: words.quitCancel, danger: true });
      // The agents go on while the question waits: it counts them again from the list their events keep, never up.
      const shown = confirm.current;
      const recount = setInterval(() => {
        const now = Math.min(count, owners.reduce((n, owner) => n + working(owner), 0));
        if (now === count || !shown || confirm.current !== shown) return;
        count = now;
        shown.body = body();
      }, QUIT_RECOUNT_MS);
      try { if (!await answer) return; }
      finally { clearInterval(recount); }
    }
    await quit();
  }
  return (options) => {
    const want = options?.reveal ?? true;
    if (want) shouldReveal = true;
    if (pending) {
      if (asking && want) void reveal?.().catch(() => {});
      return pending;
    }
    return pending = request().finally(() => { pending = null; asking = false; shouldReveal = false; });
  };
}
