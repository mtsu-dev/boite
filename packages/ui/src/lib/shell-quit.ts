import { threadActive } from '@boite/contracts';
import { confirm } from './confirm.svelte';
import type { Store } from './store.svelte';
import { fill, strings } from './strings';
import { count as formatCount } from './format';
import { QuitHold } from './quit-hold';
import { isThisPC, type Machine } from './workspace.svelte';

export const QUIT_CHECK_TIMEOUT_MS = 1500;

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

async function quitState(store: Store) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    if (!store.client || store.connection !== 'ready') throw new Error('offline');
    const unavailable = new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new Error('quit state timed out')), QUIT_CHECK_TIMEOUT_MS);
    });
    const threads = await Promise.race([store.client.call('threads.list', { includeArchived: true }), unavailable]);
    return { threads, unknown: false, ready: true };
  } catch {
    return { threads: store.threads, unknown: true, ready: store.connection === 'ready' };
  } finally { clearTimeout(timer); }
}

/**
 * What the close decision counted, for the shell's `shell.quit` record:
 * counters and a flag, never a thread's ID or title. Machines asked
 * (`owners`), those connected (`ready`), threads their fresh reads returned
 * (`listed`), the active ones counted and whether any read failed.
 */
export interface QuitDecision { owners: number; ready: number; listed: number; active: number; unknown: boolean }

/**
 * The machines whose work the close question counts: this PC's own core. An
 * agent on another machine keeps working after the window closes, so its
 * threads, or that machine being unreachable, never hold the app open.
 */
export function closingStores(machines: Machine[]): Store[] {
  return machines.filter(isThisPC).map((machine) => machine.store);
}

export function desktopQuit(stores: () => Store[], closed: () => void): (options?: { reveal?: boolean }) => Promise<void> {
  return shellQuit(stores, async (decision) => {
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('quit_shell', { decision });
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

/** All exit gestures share one pending check and confirmation. */
export function shellQuit(
  stores: () => Store[],
  quit: (decision: QuitDecision) => Promise<void>,
  reveal?: () => Promise<void>,
): (options?: { reveal?: boolean }) => Promise<void> {
  let pending: Promise<void> | null = null;
  let asking = false;
  let shouldReveal = false;
  async function request() {
    const owners = [...new Set(stores())];
    const snapshots = await Promise.all(owners.map(quitState));
    const count = snapshots.reduce((n, s) => n + s.threads.filter(t => threadActive(t.status)).length, 0);
    const unknown = snapshots.some(s => s.unknown);
    const decision: QuitDecision = {
      owners: owners.length,
      ready: snapshots.filter(s => s.ready).length,
      listed: snapshots.reduce((n, s) => n + (s.unknown ? 0 : s.threads.length), 0),
      active: count,
      unknown,
    };
    if (count || unknown) {
      asking = true;
      if (shouldReveal) void reveal?.().catch(() => {});
      const words = strings.titlebar;
      const body = [count ? count === 1 ? words.quitWorkingOne : fill(words.quitWorkingMany, { count: formatCount(count) }) : '', unknown ? words.quitUnknownBody : '', words.quitResidentBody].filter(Boolean).join('\n\n');
      if (!await confirm.ask({ title: words.quitTitle, body, confirmLabel: words.quitConfirm, cancelLabel: words.quitCancel, danger: true })) return;
    }
    await quit(decision);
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
